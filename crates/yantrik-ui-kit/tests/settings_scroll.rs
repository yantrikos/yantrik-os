//! Exercise the real Settings pages and controls in a software window (#1770).
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, PointerEventButton, WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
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
fn settings_reaches_the_lower_minds_and_skills() {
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
    let minds = ["Companion", "DeepSeek", "Hermes", "Pi", "Yantrik Mind", "OpenClaw"]
        .iter().map(|name| format!(r#"{{id:"{name}", name:"{name}", state:"ready to start", need:"Start this mind to use it here.", can-start:true}}"#))
        .collect::<Vec<_>>().join(",");
    let skills = (0..20)
        .map(|i| format!(r#"{{id:"s{i}", name:"Skill {i}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let src = format!(
        r#"
        import {{ SettingsScreen }} from "settings.slint";
        export component Probe inherits Window {{
            in-out property <int> page: 8;
            out property <string> chosen;
            SettingsScreen {{
                width: 100%; height: 100%;
                active-category <=> root.page;
                harness-rows: [{minds}];
                skills: [{skills}];
                start-harness(id) => {{ root.chosen = id; }}
            }}
        }}"#
    );
    let mut fut = Box::pin(compiler.build_from_source(src, ui.join("settings-probe.slint")));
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
    probe.show().unwrap();
    let key = |key: Key| {
        w.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        w.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    };
    let button = PointerEventButton::Left;
    for (width, height) in [(1280, 800), (1024, 640)] {
        w.set_size(slint::PhysicalSize::new(width, height));
        probe.set_property("page", Value::Number(8.)).unwrap();
        let frame = || {
            let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                w.request_redraw();
                w.draw_if_needed(|r| {
                    r.render(pixels.make_mut_slice(), width as usize);
                });
            }
            // Compare the content, excluding the sidebar, pointer and scrollbar.
            pixels
                .as_slice()
                .chunks_exact(width as usize)
                .flat_map(|row| row[300..690].iter().copied())
                .collect::<Vec<_>>()
        };
        let first = frame();
        w.dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(600., 370.),
            delta_x: 0.,
            delta_y: -360.,
        });
        assert!(frame() != first, "wheel did not move Minds");
        if width == 1280 {
            // The button below Hermes that was unreachable at 1280 × 800.
            let position = slint::LogicalPosition::new(1208., 438.);
            w.dispatch_event(WindowEvent::PointerPressed { position, button });
            w.dispatch_event(WindowEvent::PointerReleased { position, button });
            assert_eq!(
                probe.get_property("chosen").unwrap(),
                Value::String("Yantrik Mind".into())
            );
            // Wheel the focused button out of sight. Page keys must still work.
            w.dispatch_event(WindowEvent::PointerScrolled {
                position: slint::LogicalPosition::new(600., 370.),
                delta_x: 0.,
                delta_y: 10000.,
            });
            assert!(frame() == first);
            key(Key::PageDown);
            assert!(frame() != first);
        }
        key(Key::Home);
        assert!(frame() == first, "Home did not return to the start");
        key(Key::PageDown);
        let middle = frame();
        assert!(middle != first, "Page Down did not move Minds");
        key(Key::End);
        let end = frame();
        assert!(end != middle);
        key(Key::PageUp);
        assert!(frame() != end);
        key(Key::Home);
        assert!(frame() == first);
        key(Key::PageDown);
        assert!(frame() == middle);
        key(Key::PageDown);
        assert!(frame() != middle, "a repeated Page Down was lost");
        key(Key::Home);
        assert!(frame() == first);
        let position = slint::LogicalPosition::new(width as f32 - 6., 110.);
        w.dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = slint::LogicalPosition::new(position.x, height as f32 - 55.);
        w.dispatch_event(WindowEvent::PointerMoved { position });
        w.dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(
            frame() == end,
            "dragging to the bottom must reach the same place as End"
        );
        probe.set_property("page", Value::Number(7.)).unwrap();
        let skills = frame();
        key(Key::End);
        assert!(
            frame() != skills,
            "Skills needs its own scrollable viewport"
        );
        key(Key::Home);
        assert!(frame() == skills);
    }
}
