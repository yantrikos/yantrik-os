//! Real pointer events against the shared approval card, with a deterministic clock.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

struct Platform(Rc<MinimalSoftwareWindow>, Rc<Cell<u64>>);
impl slint::platform::Platform for Platform {
    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.1.get())
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn session_consent_and_scroll_gates_follow_the_request() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(1));
    slint::platform::set_platform(Box::new(Platform(window.clone(), time.clone()))).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        ui.clone(),
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let src = r#"
        import { ApprovalCard } from "components/intent_lens.slint";
        export { ApprovalPolicy } from "components/session_allow_row.slint";
        export component Probe inherits Window {
            in property <string> request: "first";
            in property <bool> conversation;
            in property <bool> is-command: true;
            in property <string> command: "git status";
            in property <string> warning;
            in property <string> question;
            in property <length> limit: 484px;
            out property <length> bottom: card.height;
            out property <int> grants;
            out property <int> once;
            out property <int> declines;
            card := ApprovalCard {
                x: 0px; y: 0px; width: 404px; height-limit: root.limit;
                data: {id:root.request, app:"terminal#2", action:"run", window-label:"Mind Terminal window #2",
                    agent:"test:c-1", grade:"sensitive", identity:"Caller process confirmed by PID",
                    claim:"Claimed name: example", summary:"Run a command", open-ended:root.is-command,
                    question:root.question, compact-source:root.question != "",
                    question-context:root.question == "" ? "" : "Yantrik Mind asks. The words go to your SearXNG.",
                    can-session:root.question == "", conversation:root.conversation, command:root.command,
                    session-covers:"Only this agent until restart", warning:root.warning};
                allow-session => { root.grants += 1; }
                allow => { root.once += 1; }
                deny => { root.declines += 1; }
            }
        }"#;
    let mut future =
        Box::pin(compiler.build_from_source(src.into(), ui.join("approval-test.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = future.as_mut().poll(&mut cx) {
            break r;
        }
    };
    assert!(
        !result.has_errors(),
        "{:?}",
        result.diagnostics().collect::<Vec<_>>()
    );
    let probe = result.component("Probe").unwrap().create().unwrap();
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(404, 600));
    let edges = Cell::new([0u32; 2]);
    let draw = |ms| {
        time.set(time.get() + ms);
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(404, 600);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(pixels.make_mut_slice(), 404);
            });
        }
        // A focus ring surrounds each pointer-only button without pressing it.
        // Compare its top edge at the centre of each button on the 240px card.
        edges.set([100, 300].map(|x| {
            let p = pixels.as_slice()[194 * 404 + x];
            u32::from(p.r) + u32::from(p.g) + u32::from(p.b)
        }));
    };
    let number = |key| match probe.get_property(key).unwrap() {
        Value::Number(n) => n as f32,
        _ => panic!("{key}"),
    };
    let button = PointerEventButton::Left;
    let pos = slint::LogicalPosition::new;
    let press = |position| window.dispatch_event(WindowEvent::PointerPressed { position, button });
    let release =
        |position| window.dispatch_event(WindowEvent::PointerReleased { position, button });
    let click = |position| {
        press(position);
        release(position);
    };
    let change = |key, value| {
        probe.set_property(key, value).unwrap();
        draw(1);
    };
    draw(1);
    let session = pos(150., number("bottom") - 84.);
    click(session);
    assert_eq!(number("grants"), 1., "the default remains a click");
    probe
        .set_global_property("ApprovalPolicy", "hold-for-session", Value::Bool(true))
        .unwrap();
    draw(1);
    let hold = |ms| {
        press(session);
        draw(0);
        draw(ms);
    };
    hold(449);
    release(session);
    draw(1);
    assert_eq!(number("grants"), 1., "an early release grants nothing");
    hold(451);
    assert_eq!(number("grants"), 1., "crossing the threshold cannot grant");
    release(session);
    assert_eq!(number("grants"), 2., "grant once on release");

    hold(460);
    window.dispatch_event(WindowEvent::PointerMoved {
        position: pos(1., 1.),
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: session });
    release(session);
    assert_eq!(
        number("grants"),
        2.,
        "moving away cancels even after arming"
    );
    hold(460);
    release(pos(1., 1.));
    draw(1);
    click(session);
    assert_eq!(
        number("grants"),
        2.,
        "an outside release cannot carry over to a tap"
    );
    hold(460);
    change("request", Value::String("second".into()));
    release(session);
    assert_eq!(number("grants"), 2., "a replacement needs its own press");
    click(pos(300., number("bottom") - 26.));
    assert_eq!(number("once"), 1., "Allow once remains a click");
    change("conversation", Value::Bool(true));
    click(pos(150., number("bottom") - 104.));
    assert_eq!(number("grants"), 3., "Bypass retains its own gesture");

    change("conversation", Value::Bool(false));
    change("is-command", Value::Bool(false));
    let lower = pos(140., number("bottom") - 44.);
    click(lower);
    assert_eq!(
        number("grants"),
        3.,
        "non-command sessions also require a hold"
    );
    press(lower);
    draw(0);
    draw(451);
    release(lower);
    assert_eq!(number("grants"), 4.);
    change("is-command", Value::Bool(true));

    // The smallest Lens budget, with independent command and facts scrolls.
    change("request", Value::String("long".into()));
    change("command", Value::String("long command ".repeat(80).into()));
    change("warning", Value::String("Full warning. ".repeat(30).into()));
    change("limit", Value::Number(240.));
    let bottom = number("bottom");
    assert!((239.0..=240.5).contains(&bottom), "bottom {bottom}");
    let once = pos(300., bottom - 26.);
    let blocked = pos(150., bottom - 84.);
    press(blocked);
    draw(0);
    draw(460);
    release(blocked);
    assert_eq!(
        number("grants"),
        4.,
        "an unread card cannot grant a session"
    );
    click(pos(100., bottom - 26.));
    assert_eq!(number("declines"), 1., "Decline stays reachable");
    click(once);
    assert_eq!(number("once"), 1.);
    let scroll = |y| {
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: pos(120., y),
            delta_x: 0.,
            delta_y: -5000.,
        });
        draw(500);
    };
    scroll(48.);
    click(once);
    assert_eq!(number("once"), 1., "the facts must also be seen");
    scroll(102.);
    click(once);
    assert_eq!(number("once"), 2., "both ends reached");
    change("request", Value::String("replacement".into()));
    click(once);
    assert_eq!(number("once"), 2., "the replacement starts unread");

    // Tab visits the command and both decision stops. Navigation must be
    // possible with no pointer scrolling, but neither key can give consent.
    let key = |k: slint::platform::Key| {
        window.dispatch_event(WindowEvent::KeyPressed { text: k.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: k.into() });
        draw(20);
    };
    use slint::platform::Key;
    let mut focused = vec![];
    for _ in 0..3 {
        key(Key::Tab);
        focused.push(edges.get());
        key(Key::DownArrow);
        key(Key::UpArrow);
        for _ in 0..80 {
            key(Key::PageDown);
        }
        key(Key::Return);
        window.dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: " ".into() });
        draw(20);
    }
    assert_ne!(focused[0][0], focused[1][0], "Tab reached Decline: {focused:?}");
    assert_ne!(focused[1][1], focused[2][1], "Tab reached Allow: {focused:?}");
    assert_eq!(number("once"), 2., "focus is not consent");
    assert_eq!(number("declines"), 1., "a key must not decline either");
    assert_eq!(number("grants"), 4.);
    click(once);
    assert_eq!(number("once"), 3., "keys scroll both boxes to the end");

    change("is-command", Value::Bool(false));
    change("warning", Value::String("".into()));
    change("question", Value::String("Search the web for “Debian”?".into()));
    change("request", Value::String("short".into()));
    assert!(number("bottom") < 240., "a simple search fits with no scroll");
    click(pos(300., number("bottom") - 26.));
    assert_eq!(number("once"), 4., "the full question is already visible");
    change("question", Value::String(format!("Search the web for “{}”?", "example ".repeat(27)).into()));
    change("request", Value::String("long-search".into()));
    click(once);
    assert_eq!(number("once"), 4., "the last words are below the fold");
    scroll(90.);
    click(once);
    assert_eq!(number("once"), 5., "the long question has now been shown");
}
