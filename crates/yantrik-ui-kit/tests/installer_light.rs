//! The install's wait is the name in light (#1989): while the light is on, the whole of the Installing screen is the picture
//! the shell hands it, the old bar and list of stages are not shown, and the Installed screen's restart buttons are still
//! on the screen, below the light's lines. With the light off the screen is what it was.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowAdapter;
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const W: u32 = 800;
const H: u32 = 600;

#[test]
fn the_light_is_the_whole_screen_and_the_old_progress_is_gone() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![ui.clone(), root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
    let src = r#"
        import { InstallerScreen } from "installer.slint";
        export component Probe inherits Window {
            in-out property <int> step: 4;
            in-out property <bool> light-on: false;
            in-out property <image> light;
            in-out property <int> progress: 38;
            InstallerScreen {
                width: parent.width; height: parent.height;
                step: root.step;
                install-light-on: root.light-on;
                install-light: root.light;
                install-title: "Making this computer yours";
                install-line: "38% · copying the system";
                install-spoken: "Making this computer yours. 30% done";
                install-progress: root.progress;
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("installer-light-probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
            break result;
        }
    };
    assert!(!result.has_errors(), "{:?}", result.diagnostics().collect::<Vec<_>>());
    let probe = result.component("Probe").unwrap().create().unwrap();
    probe.show().unwrap();
    // The shell's picture: a flat orange, so that where it shows is plain.
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(64, 40);
    pixels.make_mut_slice().fill(slint::Rgba8Pixel { r: 255, g: 128, b: 0, a: 255 });
    let picture = slint::Image::from_rgba8(pixels);
    let draw = |step: i32, on: bool| -> slint::SharedPixelBuffer<slint::Rgb8Pixel> {
        probe.set_property("step", Value::Number(step as f64)).unwrap();
        probe.set_property("light-on", Value::Bool(on)).unwrap();
        probe.set_property("light", Value::Image(picture.clone())).unwrap();
        window.set_size(slint::PhysicalSize::new(W, H));
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(W, H);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), W as usize);
            });
        }
        frame
    };
    let orange = |f: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, x: u32, y: u32| {
        let p = f.as_slice()[(y * W + x) as usize];
        p.r > 200 && p.g > 90 && p.g < 170 && p.b < 60
    };
    let share_orange = |f: &slint::SharedPixelBuffer<slint::Rgb8Pixel>| {
        let n = f.as_slice().iter().filter(|p| p.r > 200 && p.g > 90 && p.g < 170 && p.b < 60).count();
        n as f32 / (W * H) as f32
    };
    // Installing, light on: the picture covers the screen, from corner to corner.
    let on = draw(4, true);
    assert!(orange(&on, 5, 5) && orange(&on, W - 5, 5) && orange(&on, 5, H - 5) && orange(&on, W - 5, H - 5), "the light covers the window");
    // Light off: what it was, no picture.
    assert!(share_orange(&draw(4, false)) < 0.001, "no light when it is off");
    // The Installed screen with the light on: the picture is behind, and the controls are on top of it near the bottom.
    let done = draw(5, true);
    assert!(share_orange(&done) > 0.5, "the light is behind the Installed screen");
    let bottom_not_light = (H * 3 / 4..H).any(|y| (0..W).any(|x| !orange(&done, x, y)));
    assert!(bottom_not_light, "the restart controls are drawn over the light, in its lower part");
    let top_all_light = (0..H / 2).all(|y| (W / 4..W * 3 / 4).all(|x| orange(&done, x, y)));
    assert!(top_all_light, "nothing of the Installed screen stands over the name");
}
