//! Exercise the actual app client, including a full-bleed child under the rim.
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor as Pixel, RepaintBufferType,
};
use slint::platform::WindowAdapter;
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
fn floating_clip_rim_and_resize_strip_follow_the_configure() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Platform(window.clone()))).unwrap();
    let kit = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        kit.join("slint"),
        kit.join("../yantrik-ui-slint/ui/components"),
        kit.join("../yantrik-design-tokens/slint"),
    ]);
    let src = r#"
        import { AppWindow, WindowChrome } from "app_window.slint";
        import { Theme } from "theme.slint";
        import { WindowFrame } from "window_frame.slint";
        export { WindowChrome }
        export component Embedded inherits Window {
            background: Theme.focus-rim;
            in property <bool> flush: false;
            WindowFrame {
                x: 40px; y: 20px; width: 720px; height: 440px;
                title: "Settings";
                is-maximized: root.flush;
                content-has-controls: true;
                Rectangle { background: Theme.bg-deep; }
            }
        }
        export component Probe inherits AppWindow {
            title: "Notes";
            app-id: "notes";
            header-contract: true;
            out property <length> grip: root.resize-border-width;
            out property <length> radius: root.frame-radius;
            public function focus-shortcuts() { keys.focus(); }
            out property <bool> shortcut-pressed: false;
            keys := FocusScope {
                key-pressed(event) => {
                    if event.text == "q" { root.shortcut-pressed = true; return accept; }
                    return reject;
                }
            }
            Rectangle { background: Theme.surface-work; }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), kit.join("frame-test.slint")));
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
    let app = result.component("Probe").unwrap().create().unwrap();
    app.show().unwrap();
    // Notes focuses its shortcuts before the compositor supplies the first size.
    app.invoke("focus-shortcuts", &[]).unwrap();
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "q".into() });
    assert_eq!(
        app.get_property("shortcut-pressed").unwrap(),
        Value::Bool(true)
    );
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: "q".into() });
    let (w, h) = (800usize, 480usize);
    window.set_size(slint::PhysicalSize::new(w as u32, h as u32));
    let state = |name, value| {
        app.set_global_property("WindowChrome", name, Value::Bool(value))
            .unwrap()
    };
    const FLOATING_RADIUS: i32 = 12;
    let check = |radius: i32, grip: i32| {
        assert_eq!(
            app.get_property("radius").unwrap(),
            Value::Number(radius.into())
        );
        assert_eq!(
            app.get_property("grip").unwrap(),
            Value::Number(grip.into())
        );
        // Poison the buffer to catch a clip that skips the corner without clearing it.
        let mut pixels = vec![
            Pixel {
                alpha: 255,
                ..Default::default()
            };
            w * h
        ];
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        assert!(window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, w);
        }));
        for y in 0..=FLOATING_RADIUS {
            for x in 0..=FLOATING_RADIUS {
                let dx = 2 * (radius - x) - 1;
                let dy = 2 * (radius - y) - 1;
                let outside = radius > 0 && dx * dx + dy * dy > 4 * radius * radius;
                for row in [y as usize, h - 1 - y as usize] {
                    for col in [x as usize, w - 1 - x as usize] {
                        let p = pixels[row * w + col];
                        assert_eq!(
                            p.alpha == 0,
                            outside,
                            "at {col},{row} radius {radius}: {p:?}"
                        );
                        if outside {
                            assert_eq!(p.red | p.green | p.blue, 0);
                        }
                    }
                }
            }
        }
        assert_eq!(pixels[(h / 2) * w].alpha, 255);
        assert_eq!(pixels[(h - 1) * w + w / 2].alpha, 255);
    };
    check(FLOATING_RADIUS, 5);
    for mode in ["maximized", "tiled", "fullscreen"] {
        state(mode, true);
        check(0, if mode == "maximized" { 0 } else { 5 });
        state(mode, false);
        check(FLOATING_RADIUS, 5);
    }
    state("active", false);
    check(FLOATING_RADIUS, 5);
    app.hide().unwrap();
    drop(app);

    // Files and Settings are framed within the desktop. Its pixels must
    // survive outside each arc, including on a partial repaint.
    let embedded = result.component("Embedded").unwrap().create().unwrap();
    embedded.show().unwrap();
    window.set_size(slint::PhysicalSize::new(w as u32, h as u32));

    let mut pixels = vec![Pixel::default(); w * h];
    for flush in [false, true, false] {
        embedded.set_property("flush", Value::Bool(flush)).unwrap();
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        assert!(window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            renderer.render(&mut pixels, w);
        }));
        let color = |x: usize, y: usize| {
            let p = pixels[y * w + x];
            [p.red, p.green, p.blue, p.alpha]
        };
        let desk = color(0, 0);
        assert_eq!(desk[3], 255);
        assert_ne!(color(80, 80), desk);
        for x in [40, 759] {
            for y in [20, 459] {
                assert_eq!(color(x, y) == desk, !flush, "{x},{y} flush={flush}");
            }
        }
    }
}
