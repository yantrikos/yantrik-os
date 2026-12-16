//! Reproduce #1763 in the production Lens with a software window.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use slint_interpreter::Compiler;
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
fn notices_scroll_without_moving_the_reply_box_or_losing_the_readers_place() {
    let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Platform(w.clone()))).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let kit = root.join("crates/yantrik-ui-kit/slint");
    let tokens = root.join("crates/yantrik-design-tokens/slint");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![ui.clone(), tokens.clone(), kit.clone()]);
    compiler.set_library_paths(
        [
            ("yantrik-kit".into(), kit),
            ("yantrik-design".into(), tokens),
        ]
        .into(),
    );
    let cards = (1..=8).map(|i| format!(r#"{{id: "{i}", title: "Meeting {i}", body: "Ready for review.",
        sender: "Calendar", why: "You asked me to prepare for this meeting.", action-label: "Open"}}"#))
        .collect::<Vec<_>>().join(",");
    let src = format!(
        r#"
        import {{ IntentLens }} from "components/intent_lens.slint";
        import {{ InboxState, NoticeCardData }} from "components/for_you.slint";
        export {{ InboxState }}
        export component Probe inherits Window {{
            out property <[NoticeCardData]> initial: [{cards}];
            out property <[NoticeCardData]> updated: [{{id: "9", title: "New notice"}}, {cards}];
            IntentLens {{
                width: 100%; height: 100%; is-open: true; chat-mode: true;
                messages: [{{role: "user", content: "What is on today?"}}];
            }}
        }}"#
    );
    let mut fut = Box::pin(compiler.build_from_source(src, ui.join("inbox-probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            break r;
        }
    };
    assert!(
        !result.has_errors(),
        "{:?}",
        result.diagnostics().collect::<Vec<_>>()
    );
    let probe = result.component("Probe").unwrap().create().unwrap();
    let replace = |prop| {
        probe
            .set_global_property("InboxState", "cards", probe.get_property(prop).unwrap())
            .unwrap()
    };
    replace("initial");
    probe.show().unwrap();
    w.set_size(slint::PhysicalSize::new(1280, 800));
    let frame = || {
        let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1280, 800);
        for _ in 0..4 {
            slint::platform::update_timers_and_animations();
            w.request_redraw();
            w.draw_if_needed(|r| {
                r.render(p.make_mut_slice(), 1280);
            });
        }
        // Leave out the moving scrollbar, count, pointer and blinking caret.
        let region = |x, rows: std::ops::Range<usize>| {
            rows.flat_map(|y| {
                let i = y * 1280 + x;
                p.as_slice()[i..i + 350].iter().copied()
            })
            .collect::<Vec<_>>()
        };
        (region(850usize, 160..370), region(875usize, 650..710))
    };
    let wheel = |delta_y| {
        w.dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(1200., 185.),
            delta_x: 0.,
            delta_y,
        })
    };
    frame();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (_, compose) = frame();
    probe
        .set_global_property("InboxState", "expanded", true.into())
        .unwrap();
    let (first, expanded) = frame();
    assert!(expanded == compose, "expanding notices moved the composer");
    wheel(-395.);
    let (reading, scrolled) = frame();
    assert!(
        reading != first && scrolled == compose,
        "only the notices should scroll"
    );
    replace("updated");
    let (after, inserted) = frame();
    assert!(
        after == reading && inserted == compose,
        "a new card shifted the visible rows"
    );
    wheel(-5000.);
    let (last, bottom) = frame();
    assert!(
        last != reading && bottom == compose,
        "the last card must be reachable"
    );
    wheel(5000.);
    assert!(
        frame().0 != first,
        "the new first card should be above the old first card"
    );
}
