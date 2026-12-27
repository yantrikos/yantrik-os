//! The install's wait is the name in light (#1989): while the light is on, the whole of the Installing screen is the picture
//! the shell hands it, the old bar and list of stages are not shown, and the Installed screen's restart buttons are still
//! on the screen, below the light's lines. With the light off the screen is what it was.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowAdapter;
use slint::ComponentHandle;
use slint_interpreter::{Compiler, ComponentInstance, Value};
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

/// The `Probe` of `src`, which imports the installer's own files.
fn compiled(src: &str, name: &str) -> ComponentInstance {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![ui.clone(), root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join(name)));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
            break result;
        }
    };
    assert!(!result.has_errors(), "{:?}", result.diagnostics().collect::<Vec<_>>());
    result.component("Probe").unwrap().create().unwrap()
}

#[test]
fn the_light_is_the_whole_screen_and_the_old_progress_is_gone() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).unwrap();
    let src = r#"
        import { InstallerScreen, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step: 4;
            in-out property <int> progress: 38;
            InstallerScreen {
                width: parent.width; height: parent.height;
                step: root.step;
                install-progress: root.progress;
            }
        }"#;
    let probe = compiled(src, "installer-light-probe.slint");
    probe.show().unwrap();
    arranged_by_rust(&probe);
    // The shell's picture: a flat orange, so that where it shows is plain.
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(64, 40);
    pixels.make_mut_slice().fill(slint::Rgba8Pixel { r: 255, g: 128, b: 0, a: 255 });
    let picture = slint::Image::from_rgba8(pixels);
    let draw = |step: i32, on: bool| -> slint::SharedPixelBuffer<slint::Rgb8Pixel> {
        probe.set_property("step", Value::Number(step as f64)).unwrap();
        probe.set_global_property("InstallLightState", "on", Value::Bool(on)).unwrap();
        probe.set_global_property("InstallLightState", "picture", Value::Image(picture.clone())).unwrap();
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
    // The Installed screen with the light on: the picture is behind, and the controls are on top of it near the bottom. Its words
    // wait for the title to pass.
    draw(5, true);
    std::thread::sleep(std::time::Duration::from_millis(500));
    draw(5, true);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let done = draw(5, true);
    assert!(share_orange(&done) > 0.5, "the light is behind the Installed screen");
    let bottom_not_light = (H * 3 / 4..H).any(|y| (0..W).any(|x| !orange(&done, x, y)));
    assert!(bottom_not_light, "the restart controls are drawn over the light, in its lower part");
    let top_all_light = (0..H / 2).all(|y| (W / 4..W * 3 / 4).all(|x| orange(&done, x, y)));
    assert!(top_all_light, "nothing of the Installed screen stands over the name");
}

/// Each percent changes the words, and the words' height is in the arrangement: the glide began again with every one, from a place
/// to the same place, and while an animation runs the window is drawn without a pause: half a core while copying (#2010).
#[test]
fn nothing_glides_while_only_the_percentage_changes() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallerScreen, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step: 4;
            in-out property <int> progress: 38;
            InstallerScreen { width: parent.width; height: parent.height; step: root.step; install-progress: root.progress; }
        }"#;
    let probe = compiled(src, "installer-glide-probe.slint");
    probe.show().unwrap();
    arranged_by_rust(&probe);
    window.set_size(slint::PhysicalSize::new(W, H));
    let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(W, H);
    let mut pass = |seconds: f32| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds);
        loop {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), W as usize);
            });
            if std::time::Instant::now() >= end {
                return window.window().has_active_animations();
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    };
    probe.set_global_property("InstallLightState", "on", Value::Bool(true)).unwrap();
    assert!(!pass(0.9), "the light is there and stands");
    for percent in 39..60 {
        probe.set_property("progress", Value::Number(percent as f64)).unwrap();
        probe.set_global_property("InstallLightState", "tail", Value::String(format!("copying the system, {percent}").into())).unwrap();
        assert!(!pass(0.05), "nothing moves at {percent} %");
    }
    // The Installed screen's words come up from below: now it does glide, and then it stands again.
    probe.set_property("step", Value::Number(5.0)).unwrap();
    assert!(pass(0.1), "the light glides out of the way of the words");
    assert!(!pass(1.2), "and stands");
}

/// The Installed screen waits for the writing (#1989): with the light on, 100 % does not bring the Installed screen, and its
/// countdown of 10 s, until the name is whole; with the light off it is as it was; and the light never holds it past 8 s.
#[test]
fn the_installed_screen_waits_for_the_name_and_never_for_more_than_eight_seconds() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    // One platform per process: the other test in this file sets it first when it runs first.
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallerScreen, InstallClock, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step <=> screen.step;
            in-out property <int> progress <=> screen.install-progress;
            screen := InstallerScreen { width: parent.width; height: parent.height; }
            InstallClock {
                step <=> screen.step;
                install-progress: screen.install-progress;
                install-note: screen.install-note;
                restart-in <=> screen.restart-in;
                restart-held <=> screen.restart-held;
                settle-s <=> screen.settle-s;
                elapsed-s <=> screen.elapsed-s;
            }
        }"#;
    let probe = compiled(src, "installer-wait-probe.slint");
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(W, H));
    let step = || match probe.get_property("step").unwrap() {
        Value::Number(n) => n as i32,
        v => panic!("{v:?}"),
    };
    let wait = |seconds: f32| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds);
        while std::time::Instant::now() < end {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    // Light on, the install says 100 %: the name is still being written.
    probe.set_global_property("InstallLightState", "on", Value::Bool(true)).unwrap();
    probe.set_global_property("InstallLightState", "whole", Value::Bool(false)).unwrap();
    probe.set_property("step", Value::Number(4.0)).unwrap();
    probe.set_property("progress", Value::Number(100.0)).unwrap();
    wait(3.3);
    assert_eq!(step(), 4, "the Installed screen waits while the name is written");
    // The name is whole: the Installed screen comes, within a second.
    probe.set_global_property("InstallLightState", "whole", Value::Bool(true)).unwrap();
    wait(1.3);
    assert_eq!(step(), 5);
    // Light off: as it was, the Installed screen comes at once.
    probe.set_global_property("InstallLightState", "on", Value::Bool(false)).unwrap();
    probe.set_property("step", Value::Number(4.0)).unwrap();
    wait(1.3);
    assert_eq!(step(), 5, "no light, no waiting");
    // Light on and never whole (a thread that died): not held for more than 8 s of it.
    probe.set_global_property("InstallLightState", "on", Value::Bool(true)).unwrap();
    probe.set_global_property("InstallLightState", "whole", Value::Bool(false)).unwrap();
    probe.set_property("step", Value::Number(4.0)).unwrap();
    wait(9.0);
    assert_eq!(step(), 5, "held at most 8 s");
}

/// What the shell wires (wire/installer_light.rs): the light's arrangement is `yantrik_install_light::arrange`.
fn arranged_by_rust(probe: &slint_interpreter::ComponentInstance) {
    probe
        .set_global_callback("InstallLightState", "arrange", |a| {
            let n = |i: usize| match &a[i] {
                Value::Number(n) => *n as f32,
                v => panic!("{v:?}"),
            };
            let at = yantrik_install_light::arrange::arrange(n(0), n(1), n(2));
            Value::Struct(slint_interpreter::Struct::from_iter([
                ("title-y".to_string(), Value::Number(at.title_y as f64)),
                ("shift".to_string(), Value::Number(at.shift as f64)),
            ]))
        })
        .unwrap();
}

/// The Installed screen (#1989, round 4): the words under the light (the advice about the medium, the note, the countdown) have
/// a place of their own and the light's two lines never touch them: at 800 px and 768 px high, with a note, and with large text.
/// Where there is room the lines stand at 0.80 of the height, under the end of the reflection (round 5).
#[test]
fn the_installed_screens_words_never_touch_the_lines_under_the_name() {
    use i_slint_backend_testing::ElementHandle;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallerScreen, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export { TextScale } from "theme.slint";
        export component Probe inherits Window {
            in-out property <int> step <=> screen.step;
            in-out property <string> note <=> screen.install-note;
            screen := InstallerScreen { width: parent.width; height: parent.height; }
        }"#;
    let probe = compiled(src, "installer-words-probe.slint");
    probe.show().unwrap();
    arranged_by_rust(&probe);
    // Where the lines stand when they have settled: no glide (#2010) to find them half way (the glide's own time is in the crate).
    probe.set_global_property("InstallLightState", "glide-ms", Value::Number(0.0)).unwrap();
    probe.set_global_property("InstallLightState", "on", Value::Bool(true)).unwrap();
    probe.set_property("step", Value::Number(5.0)).unwrap();
    let note = "The disk's firmware could not be told to start Yantrik first. Choose Yantrik OS in the boot menu (F12, Esc or Option) after the restart.";
    for (width, height) in [(1280u32, 800u32), (1366, 768), (1024, 768), (800, 600)] {
        window.set_size(slint::PhysicalSize::new(width, height));
        for scale in [1.0f64, 1.25] {
            probe.set_global_property("TextScale", "factor", Value::Number(scale)).unwrap();
            for note in ["", note] {
                probe.set_property("note", Value::String(note.into())).unwrap();
                let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
                for _ in 0..4 {
                    slint::platform::update_timers_and_animations();
                    window.request_redraw();
                    window.draw_if_needed(|r| {
                        r.render(frame.make_mut_slice(), width as usize);
                    });
                }
                let rect = |id: &str| {
                    let e = ElementHandle::find_by_element_id(&probe, id).next().unwrap_or_else(|| panic!("{id}"));
                    (e.absolute_position().y, e.absolute_position().y + e.size().height)
                };
                let (title, words) = (rect("InstallLight::titles"), rect("InstallerScreen::words"));
                let at = format!("{width}x{height}, text x{scale}, note {}: title {title:?} words {words:?}", !note.is_empty());
                assert!(title.1 + 1.0 <= words.0, "the title and its line end above the words: {at}");
                // Nothing written is above 0.80 of the height, except when the words come up and the light goes up with them.
                let room = words.0 >= title.0 + (title.1 - title.0) + 12.0 + 0.6 && title.0 >= height as f32 * 0.80 - 0.6;
                if scale == 1.0 && note.is_empty() && height >= 800 && words.0 >= height as f32 * 0.80 + (title.1 - title.0) + 12.0 {
                    assert!((title.0 - height as f32 * 0.80).abs() < 0.6, "where there is room it stands at 0.80: {at}");
                }
                if !room {
                    assert!(title.0 < height as f32 * 0.80 + 0.6 && title.1 + 1.0 <= words.0, "the light goes up, never the words down onto it: {at}");
                }
                if scale > 1.0 || !note.is_empty() {
                    assert!(title.0 >= 0.0, "{at}");
                }
            }
        }
    }
}

/// The Installed screen's words stand in their place at once, and the title needs its glide to get out of it: until it has passed
/// them they are not seen, at no moment of the glide (#2010: for a quarter of a second two lines stood on each other).
#[test]
fn nothing_is_written_across_the_title_while_it_glides() {
    use i_slint_backend_testing::ElementHandle;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallerScreen, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export { TextScale } from "theme.slint";
        export component Probe inherits Window {
            in-out property <int> step <=> screen.step;
            in-out property <string> note <=> screen.install-note;
            screen := InstallerScreen { width: parent.width; height: parent.height; }
        }"#;
    let probe = compiled(src, "installer-across-probe.slint");
    probe.show().unwrap();
    arranged_by_rust(&probe);
    probe.set_global_property("InstallLightState", "on", Value::Bool(true)).unwrap();
    let long = "The disk's firmware could not be told to start Yantrik first. Choose Yantrik OS in the boot menu (F12, Esc or Option) after the restart.";
    // From small to large: in a window that shrinks the title is outside of it for a moment, and is not found.
    for (width, height, scale, note) in [(800u32, 600u32, 1.0f64, long), (1366, 768, 1.0, ""), (1280, 800, 1.0, ""), (1280, 800, 1.25, long), (1920, 1080, 1.0, long)] {
        window.set_size(slint::PhysicalSize::new(width, height));
        probe.set_global_property("TextScale", "factor", Value::Number(scale)).unwrap();
        probe.set_property("note", Value::String(note.into())).unwrap();
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        // One frame, then each text of the Installed screen: its name, how much of it is seen, and how deep the title is in it.
        let mut seen = |step: f64| -> Vec<(&str, f32, f32)> {
            probe.set_property("step", Value::Number(step)).unwrap();
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), width as usize);
            });
            let find = |id: &str| ElementHandle::find_by_element_id(&probe, id).next();
            let title = find("InstallLight::titles").expect("the title");
            // The first of its two lines: the second is empty when the install is done.
            let end = title.absolute_position().y + title.size().height / 2.0;
            ["advice", "note", "count"]
                .into_iter()
                .filter_map(|id| find(&format!("InstallerScreen::{id}")).map(|e| (id, e.computed_opacity(), end - e.absolute_position().y)))
                .collect()
        };
        for _ in 0..50 {
            seen(4.0);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        let began = std::time::Instant::now();
        let mut last = Vec::new();
        while began.elapsed() < std::time::Duration::from_millis(1300) {
            last = seen(5.0);
            for (id, opacity, deep) in &last {
                assert!(*deep <= 0.0 || *opacity < 0.05, "{width}x{height} x{scale}: {id} is seen ({opacity}) with the title {deep} px in it, after {:?}", began.elapsed());
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert!(last.len() >= 2 && last.iter().all(|(_, opacity, _)| *opacity > 0.99), "all of it is there in the end: {last:?}");
    }
    // With Reduce motion there is no glide, and nothing to wait for.
    probe.set_global_property("InstallLightState", "glide-ms", Value::Number(0.0)).unwrap();
    probe.set_property("step", Value::Number(4.0)).unwrap();
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|_| {});
    probe.set_property("step", Value::Number(5.0)).unwrap();
    slint::platform::update_timers_and_animations();
    let advice = ElementHandle::find_by_element_id(&probe, "InstallerScreen::advice").next().expect("the advice");
    assert!(advice.computed_opacity() > 0.99);
}

/// The clock that moves "installing" to "installed" and counts down to the restart does not live in the installer's screen (#2022):
/// that exists only while screen 2 is shown, and after Super+D a good install stayed at "installed, about to restart" for good.
/// Here there is no screen at all, and the clock does all of it.
#[test]
fn the_clock_runs_when_the_installers_screen_is_not_there() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallClock, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step: 4;
            in-out property <int> progress: 100;
            in-out property <string> note;
            in-out property <bool> held;
            in-out property <int> restart-in: 10;
            in-out property <int> reboots: 0;
            InstallClock {
                on-screen: true;
                step <=> root.step;
                install-progress <=> root.progress;
                install-note <=> root.note;
                restart-held <=> root.held;
                restart-in <=> root.restart-in;
                reboot => { root.reboots += 1; }
            }
        }"#;
    let probe = compiled(src, "installer-clock-probe.slint");
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(W, H));
    let number = |name: &str| match probe.get_property(name).unwrap() {
        Value::Number(n) => n as i32,
        v => panic!("{v:?}"),
    };
    let wait = |seconds: f32| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds);
        while std::time::Instant::now() < end {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    probe.set_global_property("InstallLightState", "on", Value::Bool(false)).unwrap();
    // 100 %: the Installed screen comes, and its countdown begins at 10.
    wait(1.3);
    assert_eq!(number("step"), 5, "installing becomes installed with no screen to count");
    assert_eq!(number("restart-in"), 10, "the countdown begins when the step is installed");
    // Counting down; Wait holds it, and so does a note.
    wait(1.2);
    assert!(number("restart-in") < 10, "the countdown runs");
    probe.set_property("held", Value::Bool(true)).unwrap();
    let held_at = number("restart-in");
    wait(1.3);
    assert_eq!(number("restart-in"), held_at, "Wait holds the restart");
    assert_eq!(number("reboots"), 0);
    probe.set_property("held", Value::Bool(false)).unwrap();
    probe.set_property("note", Value::String("Choose Yantrik OS in the boot menu.".into())).unwrap();
    wait(1.3);
    assert_eq!(number("restart-in"), held_at, "a note holds the restart");
    probe.set_property("note", Value::String("".into())).unwrap();
    // At the end of it the restart is asked for, once.
    probe.set_property("restart-in", Value::Number(1.0)).unwrap();
    wait(1.4);
    assert_eq!(number("reboots"), 1, "the restart is asked for when the count ends");
    wait(1.3);
    assert_eq!(number("reboots"), 1, "and only once");
}

/// The countdown runs only while the installer's screen is shown (#2022, end 2): a person who left it to write or browse is not
/// restarted under their hands. "Installed" is still reached on any screen; the count stands still elsewhere, and back on the
/// screen it begins at the full 10, and Wait still holds it.
#[test]
fn the_countdown_runs_only_while_the_installers_screen_is_shown() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallClock, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step: 4;
            in-out property <bool> on-screen: false;
            in-out property <bool> held;
            in-out property <int> restart-in: 10;
            in-out property <int> reboots: 0;
            InstallClock {
                on-screen <=> root.on-screen;
                step <=> root.step;
                install-progress: 100;
                restart-held <=> root.held;
                restart-in <=> root.restart-in;
                reboot => { root.reboots += 1; }
            }
        }"#;
    let probe = compiled(src, "installer-elsewhere-probe.slint");
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(W, H));
    let number = |name: &str| match probe.get_property(name).unwrap() {
        Value::Number(n) => n as i32,
        v => panic!("{v:?}"),
    };
    let wait = |seconds: f32| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds);
        while std::time::Instant::now() < end {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    probe.set_global_property("InstallLightState", "on", Value::Bool(false)).unwrap();
    // On the desktop: installed is reached, and then the count stands still, and no restart is asked for. (Two minutes in the
    // spec; the clock is one timer, so a stretch of seconds says the same and does not hold the suite for two minutes.)
    wait(1.3);
    assert_eq!(number("step"), 5, "installed is reached on any screen");
    wait(6.0);
    assert_eq!(number("restart-in"), 10, "the count stands still elsewhere");
    assert_eq!(number("reboots"), 0, "and no restart is asked for");
    // Back on the installer's screen: it starts at the full 10.
    probe.set_property("on-screen", Value::Bool(true)).unwrap();
    wait(2.3);
    let counting = number("restart-in");
    assert!((6..10).contains(&counting), "it counts on the screen, from 10: {counting}");
    // Leaving stops it, and coming back begins again at 10, not where it was.
    probe.set_property("on-screen", Value::Bool(false)).unwrap();
    wait(2.3);
    assert_eq!(number("restart-in"), 10, "leaving puts the count back to the full 10");
    probe.set_property("on-screen", Value::Bool(true)).unwrap();
    wait(0.3);
    assert_eq!(number("restart-in"), 10, "and it begins there");
    // Wait still holds it.
    wait(1.3);
    probe.set_property("held", Value::Bool(true)).unwrap();
    let held_at = number("restart-in");
    wait(2.3);
    assert_eq!(number("restart-in"), held_at, "Wait holds the restart");
    assert_eq!(number("reboots"), 0);
}

/// The installer's screen draws the clock's numbers and does not move them: alone, 100 % leaves it on "installing".
#[test]
fn the_installers_screen_alone_moves_nothing() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let src = r#"
        import { InstallerScreen, InstallLightState } from "installer.slint";
        export { InstallLightState }
        export component Probe inherits Window {
            in-out property <int> step <=> screen.step;
            in-out property <int> progress <=> screen.install-progress;
            screen := InstallerScreen { width: parent.width; height: parent.height; }
        }"#;
    let probe = compiled(src, "installer-alone-probe.slint");
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(W, H));
    probe.set_global_property("InstallLightState", "on", Value::Bool(false)).unwrap();
    probe.set_property("step", Value::Number(4.0)).unwrap();
    probe.set_property("progress", Value::Number(100.0)).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(2300);
    while std::time::Instant::now() < end {
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(probe.get_property("step").unwrap(), Value::Number(4.0), "the clock is not in the screen");
}

const RETURN_PROBE: &str = r#"
    import { InstallReturn, InstallReturnRule } from "installer.slint";
    export component Probe inherits Window {
        in-out property <bool> installer-mode: true;
        in-out property <bool> installing: true;
        in-out property <int> step: 4;
        in-out property <int> screen: 1;
        in-out property <int> progress: 38;
        in-out property <bool> failed: false;
        in-out property <int> opened: 0;
        // As app.slint has it: there at all only while it is shown.
        out property <bool> shown: InstallReturnRule.shown(root.installer-mode, root.installing, root.step, root.failed, root.screen);
        if root.shown : r := InstallReturn {
            installing: root.installing; step: root.step; screen: root.screen; install-progress: root.progress;
            failed: root.failed; installer-mode: root.installer-mode;
            open => { root.opened += 1; }
        }
    }"#;

fn flag(p: &ComponentInstance, name: &str) -> bool {
    p.get_property(name).unwrap() == Value::Bool(true)
}

/// A person who left the installer's screen during an install gets back to it (#2022): a pill over the other screens, only while
/// there is an install to get back to, and never over the lock, the login, the boot or the installer itself.
#[test]
fn a_way_back_to_the_installer_is_there_while_it_installs_and_only_then() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let probe = compiled(RETURN_PROBE, "installer-return-probe.slint");
    let shown = |p: &ComponentInstance| flag(p, "shown");
    assert!(shown(&probe), "installing, on the desktop");
    probe.set_property("installing", Value::Bool(false)).unwrap();
    assert!(shown(&probe), "installed (step 4 or 5), not yet restarted");
    probe.set_property("step", Value::Number(5.0)).unwrap();
    assert!(shown(&probe));
    for screen in [2, 3, 32, 0] {
        probe.set_property("screen", Value::Number(screen as f64)).unwrap();
        assert!(!shown(&probe), "not over screen {screen}");
    }
    probe.set_property("screen", Value::Number(7.0)).unwrap();
    assert!(shown(&probe), "over Settings as well");
    // Nothing to get back to: the form, or no installer at all. (A failed install is the next test.)
    probe.set_property("step", Value::Number(3.0)).unwrap();
    assert!(!shown(&probe), "the form is no install");
    probe.set_property("step", Value::Number(5.0)).unwrap();
    probe.set_property("installer-mode", Value::Bool(false)).unwrap();
    assert!(!shown(&probe), "an installed machine has no installer to return to");
}

/// The pill is not there to be pressed from behind the lock (#2022, end 2): over the boot, the login and the lock it does not exist,
/// so no accessible action can reach it; and where it does exist, pressing it from those screens does nothing either.
#[test]
fn the_way_back_cannot_be_used_from_behind_the_lock() {
    use i_slint_backend_testing::ElementHandle;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let probe = compiled(RETURN_PROBE, "installer-lock-probe.slint");
    probe.show().unwrap();
    let pill = |p: &ComponentInstance| ElementHandle::find_by_element_id(p, "Probe::r").next();
    assert!(pill(&probe).is_some(), "on the desktop it is there");
    for screen in [0, 3, 32] {
        probe.set_property("screen", Value::Number(screen as f64)).unwrap();
        assert!(pill(&probe).is_none(), "no pill behind screen {screen}: nothing to call");
    }
    // Un-gated, as a probe of the control alone: its own action checks the screen once more.
    let alone = r#"
        import { InstallReturn } from "installer.slint";
        export component Probe inherits Window {
            in-out property <int> screen: 1;
            in-out property <int> opened: 0;
            r := InstallReturn {
                installer-mode: true; installing: true; step: 4; screen: root.screen; install-progress: 10; failed: false;
                open => { root.opened += 1; }
            }
        }"#;
    let alone = compiled(alone, "installer-lock-alone-probe.slint");
    alone.show().unwrap();
    let press = |p: &ComponentInstance| ElementHandle::find_by_element_id(p, "Probe::r").next().expect("the control").invoke_accessible_default_action();
    for screen in [0, 3, 32, 2] {
        alone.set_property("screen", Value::Number(screen as f64)).unwrap();
        press(&alone);
        assert_eq!(alone.get_property("opened").unwrap(), Value::Number(0.0), "pressed on screen {screen}: nothing opens");
    }
    alone.set_property("screen", Value::Number(1.0)).unwrap();
    press(&alone);
    assert_eq!(alone.get_property("opened").unwrap(), Value::Number(1.0), "on the desktop it opens");
}

/// What the pill says (#2022, end 2): installed and waiting for the person, or a failure they have not yet been back to see.
#[test]
fn the_way_back_says_what_there_is_to_come_back_to() {
    use i_slint_backend_testing::ElementHandle;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let probe = compiled(RETURN_PROBE, "installer-words-probe.slint");
    probe.show().unwrap();
    let words = |p: &ComponentInstance| ElementHandle::find_by_element_id(p, "Probe::r").next().map(|e| e.accessible_label().unwrap_or_default().to_string());
    assert_eq!(words(&probe).as_deref(), Some("Installing Yantrik OS, 38% · back to the installer"));
    probe.set_property("installing", Value::Bool(false)).unwrap();
    probe.set_property("step", Value::Number(5.0)).unwrap();
    assert_eq!(words(&probe).as_deref(), Some("Installed · restart when you are ready"));
    // The install failed while the person was elsewhere: the review is back, and the pill says so until they have been back.
    probe.set_property("step", Value::Number(3.0)).unwrap();
    assert_eq!(words(&probe), None, "a form with no failure has no pill");
    probe.set_property("failed", Value::Bool(true)).unwrap();
    assert_eq!(words(&probe).as_deref(), Some("The install did not finish · back to the installer"));
    probe.set_property("failed", Value::Bool(false)).unwrap();
    assert_eq!(words(&probe), None, "once they have been back it is gone");
}

/// The pill is reached and pressed with the keyboard, and shows the kit's focus ring (#2022, end 2).
#[test]
fn the_way_back_is_a_keyboard_control() {
    use i_slint_backend_testing::ElementHandle;
    use slint::platform::{Key, WindowEvent};
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _ = slint::platform::set_platform(Box::new(P(window.clone())));
    let probe = compiled(RETURN_PROBE, "installer-keys-probe.slint");
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(W, H));
    let ring = || ElementHandle::find_by_element_id(&probe, "InstallReturn::ring").next().map(|e| e.computed_opacity());
    assert!(ring().map_or(true, |o| o < 0.01), "no ring before the keyboard is on it");
    // Tab from nothing reaches it: it is the one thing in the window that takes focus.
    window.dispatch_event(WindowEvent::KeyPressed { text: Key::Tab.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: Key::Tab.into() });
    slint::platform::update_timers_and_animations();
    assert!(ring().is_some_and(|o| o > 0.99), "Tab reaches it and the ring is drawn");
    for key in ["\n", " "] {
        window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
    assert_eq!(probe.get_property("opened").unwrap(), Value::Number(2.0), "Enter and Space press it");
}
