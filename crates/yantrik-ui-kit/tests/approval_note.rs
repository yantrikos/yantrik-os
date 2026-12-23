//! The "N more waiting" note is the approval card's own last line (#1906): inside the card's
//! rectangle, under the buttons, whatever is behind the card and however large the text.
//!
//! It was drawn under the card in the top-right stack with no ground of its own, so with a card
//! from another mind in the corner over an open Lens it lay bare on the Lens's chat text and
//! neither could be read. The note's own rectangle and the card's are asked of the element tree
//! (`ElementHandle`), and this holds the first inside the second, for one, three and many more
//! waiting, at the room the corner gives and the smallest the Lens does, and at text sizes up to
//! twice the largest the settings offer (1.25).
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowAdapter;
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
use i_slint_backend_testing::ElementHandle;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

struct Platform(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for Platform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn the_note_is_inside_the_card() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Platform(window.clone()))).unwrap();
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
        export { TextScale } from "theme.slint";
        export component Probe inherits Window {
            in property <int> more: 0;
            in property <bool> is-command: true;
            in property <length> limit: 484px;
            out property <length> card-height: card.height;
            card := ApprovalCard {
                x: 0px; y: 0px; width: 404px; height-limit: root.limit; more-waiting: root.more;
                data: {id:"first", app:"terminal#2", action:"run", window-label:"Mind Terminal window #2",
                    agent:"test:c-1", grade:"sensitive", identity:"Caller process confirmed by PID",
                    claim:"Claimed name: example", summary:"Run a command", open-ended:root.is-command,
                    can-session:true, command:"git status", session-covers:"Only this agent until restart"};
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("approval-note-test.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = future.as_mut().poll(&mut cx) {
            break r;
        }
    };
    assert!(!result.has_errors(), "{:?}", result.diagnostics().collect::<Vec<_>>());
    let probe = result.component("Probe").unwrap().create().unwrap();
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(404, 900));
    let draw = || {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(404, 900);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(pixels.make_mut_slice(), 404);
            });
        }
    };
    let number = |key: &str| match probe.get_property(key).unwrap() {
        Value::Number(n) => n as f32,
        _ => panic!("{key}"),
    };
    let set = |key: &str, value: Value| {
        probe.set_property(key, value).unwrap();
        draw();
    };
    draw();
    // The card's rectangle and the note's, in the window, or None while there is no note.
    let rects = |more: i32| {
        let rect = |e: ElementHandle| {
            let (p, size) = (e.absolute_position(), e.size());
            (p.y, p.y + size.height, p.x, p.x + size.width)
        };
        // The card is the component itself; the note is the text that says how many are waiting.
        let card = ElementHandle::find_by_element_type_name(&probe, "ApprovalCard").next().map(rect).expect("the card");
        let label = format!("{more} more waiting \u{2014} this one first");
        let note = ElementHandle::find_by_accessible_label(&probe, &label).next().map(rect);
        (card, note)
    };
    assert!(rects(0).1.is_none(), "no note with nobody behind it");
    let alone = number("card-height");

    for scale in [1.0f32, 1.25, 2.5] {
        probe.set_global_property("TextScale", "factor", Value::Number(scale as f64)).unwrap();
        for limit in [10000.0f64, 484., 240.] {
            set("limit", Value::Number(limit));
            set("more", Value::Number(0.));
            let without = number("card-height");
            for more in [1.0f64, 3., 12.] {
                set("more", Value::Number(more));
                let (card, note) = rects(more as i32);
                let note = note.expect("the note is drawn");
                let height = number("card-height");
                let at = format!("{more} more waiting, room {limit}, text x{scale}: note {note:?} in card {card:?}");
                assert!(note.1 > note.0 && note.3 > note.2, "the note has a size: {at}");
                assert!(note.0 >= card.0 && note.1 <= card.1 + 0.5, "the note is inside the card, top and bottom: {at}");
                assert!(note.2 >= card.2 && note.3 <= card.3 + 0.5, "and left and right: {at}");
                // A card already at its room does not grow: the middle gives the line its room.
                assert!(height > without || without >= limit as f32 - 0.5, "the card grew by the note's line: {at}");
                // The last line: nothing of the card is under it but its own padding.
                assert!(card.1 - note.1 < 24., "and it is the card's last line: {at}");
                // The room the host gives still holds: the note does not push the card past it.
                assert!(height <= limit as f32 + 0.5 || without > limit as f32, "the card stays inside its room: {at}");
            }
        }
    }
    probe.set_global_property("TextScale", "factor", Value::Number(1.0)).unwrap();
    set("limit", Value::Number(484.));
    set("more", Value::Number(0.));
    assert_eq!(number("card-height"), alone, "with nobody behind it the card is exactly what it was");
}
