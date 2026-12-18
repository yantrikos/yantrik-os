//! The real lock view, day scale and post-authentication transition, with a controlled clock.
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
fn the_lock_is_still_and_only_the_public_clock_leaves() {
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
        import { YLockView } from "lock_view.slint";
        import { LockDay } from "lock_clock.slint";
        import { LockDeparture } from "components/lock_departure.slint";
        export { MotionPrefs } from "theme.slint";

        export component Probe inherits Window {
            in property <int> minute: 522;
            in property <bool> desktop;
            out property <bool> eye;
            out property <int> attempts;
            out property <int> shutdowns;
            out property <length> sun: day.marker-x;
            out property <float> travel: departure.travel;
            public function lift() { departure.lift(); }

            day := LockDay { width: 480px; minute: root.minute; visible: false; }
            if !root.desktop : YLockView {
                width: 100%; height: 100%;
                minute: root.minute;
                clock-text: "08:42";
                date-text: "Sunday, 13 December";
                user-name: "Alex";
                initial: "A";
                prompt-text: "Enter your password to unlock";
                notification-count: 3;
                network-text: "Wired";
                digits: 5;
                revealed <=> root.eye;
                submit => { root.attempts += 1; }
                shutdown => { root.shutdowns += 1; }
            }
            departure := LockDeparture {
                width: 100%; height: 100%;
                desktop: root.desktop;
                clock-text: "08:42";
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("lock-test.slint")));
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
    let number = |key| match probe.get_property(key).unwrap() {
        Value::Number(n) => n as f32,
        _ => panic!("{key}"),
    };
    let tick = |ms| {
        time.set(time.get() + ms);
        slint::platform::update_timers_and_animations();
    };
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        tick(200);
    };
    // Midnight is left, noon the apex, the final minute just shy of the right edge.
    for (minute, x) in [
        (0, 0.),
        (360, 120.),
        (720, 240.),
        (1080, 360.),
        (1439, 479.667),
    ] {
        probe
            .set_property("minute", Value::Number(minute as f64))
            .unwrap();
        assert!((number("sun") - x).abs() < 0.01);
    }

    for (i, (width, height, field)) in [(1280, 800, 560.), (800, 600, 412.), (640, 480, 347.)]
        .into_iter()
        .enumerate()
    {
        window.set_size(slint::PhysicalSize::new(width, height));
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        let mut draw = || {
            window.draw_if_needed(|r| {
                r.render(pixels.make_mut_slice(), width as usize);
            })
        };
        tick(300);
        draw();
        tick(300);
        draw();
        tick(1200);
        assert!(!draw(), "a lock at rest must not ask for another frame");
        let mid = width as f32 / 2.;
        click(mid + 114., field);
        assert_eq!(probe.get_property("eye").unwrap(), Value::Bool(true));
        click(mid + 114., field);
        assert_eq!(probe.get_property("eye").unwrap(), Value::Bool(false));
        click(mid + 174., field);
        assert_eq!(number("attempts"), (i + 1) as f32);
        assert_eq!(number("travel"), 0., "submit is not authentication");
        click(width as f32 - 62., height as f32 - 52.);
        assert_eq!(number("shutdowns"), i as f32, "first press only arms");
        draw();
        click(width as f32 - 62., height as f32 - 52.);
        assert_eq!(number("shutdowns"), (i + 1) as f32);
    }

    for (tier, reduced, moves) in [
        ("small", false, false),
        ("full", true, false),
        ("full", false, true),
    ] {
        probe
            .set_global_property("MotionPrefs", "tier", Value::String(tier.into()))
            .unwrap();
        probe
            .set_global_property("MotionPrefs", "reduced", Value::Bool(reduced))
            .unwrap();
        probe.set_property("desktop", Value::Bool(true)).unwrap();
        tick(1);
        assert_eq!(number("travel"), 0., "a screen change alone does nothing");
        probe.invoke("lift", &[]).unwrap();
        tick(1);
        let _ = number("travel");
        tick(55);
        let halfway = number("travel");
        if moves {
            assert!(halfway > 0. && halfway < 1., "mid-flight {halfway}");
        } else {
            assert_eq!(halfway, 0.);
        }
        tick(300);
        assert_eq!(number("travel"), if moves { 1. } else { 0. });
        if moves {
            // Changing motion preferences later cannot replay a completed unlock.
            for reduced in [true, false] {
                probe
                    .set_global_property("MotionPrefs", "reduced", Value::Bool(reduced))
                    .unwrap();
                tick(1);
                tick(300);
                assert_eq!(number("travel"), 0.);
            }
        }
        probe.set_property("desktop", Value::Bool(false)).unwrap();
        tick(1);
        assert_eq!(number("travel"), 0.);
    }
}
