//! A password goes into the card that asks for it and never into the chat's box, which shows it (#2065). The real chat and the real
//! card, with the wiring of `app.slint` (`held_question_tests` in the shell holds those lines), typed into as a person does.
//!
//! Each order here once put a password, or the end of one, on the screen or into a message.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use slint_interpreter::{Compiler, ComponentInstance, Struct, Value};
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const PROBE: &str = r#"
    import { IntentLens, LensResult, VaultUnlockCard, VaultUnlockRequest } from "components/intent_lens.slint";
    export component Probe inherits Window {
        in-out property <VaultUnlockRequest> vault-unlock;
        in-out property <bool> lens-open;
        in-out property <bool> chat-mode: true;
        in-out property <string> words;
        in-out property <int> chat-cursor-asked;
        in-out property <string> tried;
        in-out property <string> sent;
        in-out property <[LensResult]> results;
        property <int> vault-cursor-wanted;
        property <bool> vault-cursor-here: false;
        property <bool> vault-card-up: root.vault-unlock.reason != "";
        changed vault-card-up => { if (!root.vault-card-up) { root.vault-cursor-here = false; } }

        // Another place that had the cursor, as the desktop's own keys do.
        elsewhere := FocusScope { }
        public function cursor-elsewhere() { elsewhere.focus(); }

        IntentLens {
            width: 440px; height: 700px;
            is-open: root.lens-open;
            chat-mode: root.chat-mode;
            input-text <=> root.words;
            results: root.results;
            result-selected(id) => { root.sent += "row:" + id + "|"; }
            password-asked: root.vault-unlock.reason != "" && root.vault-unlock.person-asked;
            password-typing: root.vault-card-up && root.vault-cursor-here;
            password-wanted => { root.vault-cursor-wanted += 1; }
            cursor-asked: root.chat-cursor-asked;
            typed-message(text) => { root.sent += text + "|"; }
            send-message(text) => { root.sent += "code:" + text + "|"; }
        }
        if root.vault-card-up : VaultUnlockCard {
            x: 500px; y: 0px; width: 404px;
            data: root.vault-unlock;
            wanted-back: root.vault-cursor-wanted;
            cursor-moved(here) => { root.vault-cursor-here = here; }
            submit(pass) => { root.tried += pass + "|"; }
        }
    }"#;

struct Desk {
    window: Rc<MinimalSoftwareWindow>,
    probe: ComponentInstance,
    cards: std::cell::Cell<f64>,
}

impl Desk {
    fn new() -> Desk {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(P(window.clone()))).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ui = root.join("crates/yantrik-ui-slint/ui");
        let mut compiler = Compiler::default();
        compiler.set_include_paths(vec![ui.clone(), root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
        let mut future = Box::pin(compiler.build_from_source(PROBE.into(), ui.join("password-probe.slint")));
        let mut cx = Context::from_waker(Waker::noop());
        let result = loop {
            if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
                break result;
            }
        };
        assert!(!result.has_errors(), "{:?}", result.diagnostics().collect::<Vec<_>>());
        let probe = result.component("Probe").unwrap().create().unwrap();
        probe.show().unwrap();
        window.set_size(slint::PhysicalSize::new(1000, 720));
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        Desk { window, probe, cards: 0.0.into() }
    }

    /// Long enough for the 30 and 40 ms after which a new field takes the cursor.
    fn settle(&self) {
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1000, 720);
        for _ in 0..8 {
            slint::platform::update_timers_and_animations();
            self.window.request_redraw();
            self.window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), 1000);
            });
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn set(&self, name: &str, value: Value) {
        self.probe.set_property(name, value).unwrap();
        self.settle();
    }

    fn text(&self, name: &str) -> String {
        match self.probe.get_property(name).unwrap() {
            Value::String(s) => s.to_string(),
            other => panic!("{name}: {other:?}"),
        }
    }

    fn card(&self, reason: &str, person_asked: bool) {
        self.cards.set(self.cards.get() + 1.0);
        let request = Struct::from_iter([
            ("reason".to_string(), Value::String(reason.into())),
            ("error".to_string(), Value::String("".into())),
            ("first-time".to_string(), Value::Bool(false)),
            ("person-asked".to_string(), Value::Bool(person_asked)),
            ("raise".to_string(), Value::Number(self.cards.get())),
            ("busy".to_string(), Value::Bool(false)),
        ]);
        self.set("vault-unlock", Value::Struct(request));
    }

    fn typed(&self, keys: &str) {
        for key in keys.chars() {
            let text: slint::SharedString = key.to_string().into();
            self.window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            self.window.dispatch_event(WindowEvent::KeyReleased { text });
        }
        self.settle();
    }

    fn click(&self, x: f32, y: f32) {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        self.window.dispatch_event(WindowEvent::PointerMoved { position });
        self.window.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.settle();
    }

    /// From a closed chat and no card.
    fn fresh(&self) {
        self.card("", false);
        self.set("lens-open", Value::Bool(false));
        for name in ["words", "tried", "sent"] {
            self.set(name, Value::String("".into()));
        }
    }

    /// Nothing of a password is readable or was sent; `tried` is what reached the card's Enter.
    fn holds(&self, tried: &str, order: &str) {
        assert_eq!((self.text("words").as_str(), self.text("sent").as_str()), ("", ""), "{order}: readable, or sent to a mind");
        assert_eq!(self.text("tried"), tried, "{order}");
    }
}

/// The field of the card, and the box of the chat.
const FIELD: (f32, f32) = (700.0, 117.0);
const BOX: (f32, f32) = (450.0, 540.0);
/// "Plan something", which an empty chat offers.
const STARTER: (f32, f32) = (400.0, 316.0);

#[test]
fn a_password_never_lands_in_the_box_that_shows_it() {
    let desk = Desk::new();

    desk.set("lens-open", Value::Bool(true));
    desk.typed("hello");
    assert_eq!(desk.text("words"), "hello", "the probe itself: the opened chat has the cursor");

    desk.fresh();
    desk.set("lens-open", Value::Bool(true));
    desk.card("locked", true);
    desk.typed("secret\n");
    desk.holds("secret|", "the person's own question");

    desk.fresh();
    desk.set("lens-open", Value::Bool(true));
    desk.card("locked", true);
    desk.probe.invoke("cursor-elsewhere", &[]).unwrap();
    desk.click(BOX.0, BOX.1);
    desk.typed("secret\n");
    desk.holds("secret|", "a press on the closed box");

    desk.fresh();
    desk.set("lens-open", Value::Bool(true));
    desk.card("locked", true);
    desk.click(STARTER.0, STARTER.1);
    assert_ne!(desk.text("words"), "", "the starter was pressed");
    desk.typed("secret\n");
    assert!(!desk.text("words").contains("secret"));
    assert_eq!((desk.text("sent"), desk.text("tried")), (String::new(), "secret|".into()), "a starter pressed while the card is up");

    desk.fresh();
    desk.card("locked", true);
    desk.set("lens-open", Value::Bool(true));
    desk.typed("secret\n");
    desk.holds("secret|", "the chat opened while the card is up");

    desk.fresh();
    desk.set("lens-open", Value::Bool(true));
    desk.card("locked", true);
    desk.typed("secret\nsec");
    desk.card("", false);
    desk.typed("ret\n");
    desk.holds("secret|", "typed a second time while the first is tried, which was right");

    desk.fresh();
    desk.card("a mind wants the vault", false);
    desk.click(FIELD.0, FIELD.1);
    desk.typed("sec");
    desk.set("lens-open", Value::Bool(true));
    desk.typed("ret\n");
    desk.holds("secret|", "the chat opened in the middle of a password for a mind's card");

    desk.fresh();
    desk.set("chat-mode", Value::Bool(false));
    desk.set("lens-open", Value::Bool(true));
    desk.card("a mind wants the vault", false);
    desk.click(FIELD.0, FIELD.1);
    desk.typed("sec");
    desk.set("chat-mode", Value::Bool(true));
    desk.set("words", Value::String("put in by code".into()));
    desk.set("words", Value::String("".into()));
    desk.typed("ret\n");
    desk.holds("secret|", "the chat made, and words put into it, in the middle of one");

    desk.fresh();
    desk.set("lens-open", Value::Bool(true));
    desk.card("locked", true);
    desk.card("", false);
    desk.set("chat-cursor-asked", Value::Number(1.0));
    desk.typed("next");
    assert_eq!(desk.text("words"), "next", "Not now: the next words are for the chat");

    the_first_question(&desk);
}

/// The field before there is a chat: Enter asks, and says whether the person typed the words. Words a mind put there
/// (`open_lens`) are sent as any tapped words are, never as the person's own.
fn the_first_question(desk: &Desk) {
    let open = || {
        desk.fresh();
        desk.set("chat-mode", Value::Bool(false));
        desk.set("lens-open", Value::Bool(true));
    };
    open();
    desk.typed("which files are new\n");
    assert_eq!((desk.text("sent"), desk.text("words")), ("which files are new|".into(), String::new()), "typed");

    open();
    desk.set("words", Value::String("mute".into()));
    desk.typed("\n");
    assert_eq!(desk.text("sent"), "code:mute|", "put there by code");

    // The same words as the last ones typed are not typed because of that.
    open();
    desk.typed("mute\n");
    assert_eq!(desk.text("sent"), "mute|");
    desk.set("sent", Value::String("".into()));
    desk.set("words", Value::String("mute".into()));
    desk.typed("\n");
    assert_eq!(desk.text("sent"), "code:mute|", "put there by code after the person had typed the same");

    open();
    desk.set("words", Value::String("mut".into()));
    desk.typed("e\n");
    assert!(desk.text("sent") == "mute|" || desk.text("sent") == "emut|", "changed by the person: {}", desk.text("sent"));

    // The row "Ask: …" is the same question; any other row is that row.
    let row = |id: &str| {
        let words = ["result-type", "title", "subtitle", "icon-char", "inline-value"].map(|f| (f.to_string(), Value::String("do".into())));
        let rest = [("action-id", Value::String(id.into())), ("score", Value::Number(1.0)), ("is-loading", Value::Bool(false))];
        Value::Struct(Struct::from_iter(words.into_iter().chain(rest.map(|(f, v)| (f.to_string(), v)))))
    };
    for (id, sent) in [("ask:dim", "dim|"), ("launch:notes", "row:launch:notes|")] {
        open();
        desk.typed("dim");
        desk.set("results", Value::Model(slint::ModelRc::new(slint::VecModel::from(vec![row(id)]))));
        desk.typed("\n");
        assert_eq!(desk.text("sent"), sent);
        desk.set("results", Value::Model(slint::ModelRc::new(slint::VecModel::from(Vec::<Value>::new()))));
    }
}
