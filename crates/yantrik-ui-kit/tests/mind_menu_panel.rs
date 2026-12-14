//! The mode menu's confirmation ("Turn on Bypass?") must sit inside its panel (#1712, round 3).
//! On the 541 walk the panel ended below the "1 hour" button and the last two buttons were drawn
//! over the wallpaper. Built through the interpreter in a software window, as `menu_cap.rs` does.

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

fn num(v: Value) -> f64 {
    match v {
        Value::Number(n) => n,
        other => panic!("not a number: {other:?}"),
    }
}

#[test]
fn the_confirmation_is_inside_the_panel() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).expect("one platform for this test binary");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    // The last case is a screen too short for the confirmation: the panel stops at the room and scrolls.
    for (w, h, room_override) in [(1280u32, 800u32, None), (1920, 1080, None), (800, 600, None), (800, 600, Some(300))] {
        let room = room_override.unwrap_or(h - 36 - 12);
        let src = format!(
            r#"import {{ MindModeMenu }} from "components/mind_mode_menu.slint";
export component Probe inherits Window {{
    width: {w}px; height: {h}px;
    out property <length> panel-height: m.height;
    out property <length> last-bottom: m.last-row-bottom;
            out property <length> screen-room: root.height - m.y;
    m := MindModeMenu {{ x: root.width - 352px; y: 36px; confirming-bypass: true; room-max: {room}px; }}
}}"#
        );
        let mut compiler = Compiler::default();
        compiler.set_include_paths(vec![ui.clone(), root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
        let mut fut = Box::pin(compiler.build_from_source(src, ui.join("probe.slint")));
        let mut cx = Context::from_waker(Waker::noop());
        let result = loop {
            if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
                break r;
            }
        };
        let errs: Vec<String> = result.diagnostics().map(|d| d.to_string()).collect();
        let probe = result.component("Probe").unwrap_or_else(|| panic!("probe does not compile: {errs:?}")).create().unwrap();
        probe.window().set_size(slint::PhysicalSize::new(w, h));
        probe.show().unwrap();
        slint::platform::update_timers_and_animations();
        let panel = num(probe.get_property("panel-height").unwrap());
        let last = num(probe.get_property("last-bottom").unwrap());
        let room = num(probe.get_property("screen-room").unwrap());
        eprintln!("{w}x{h}: panel {panel}, last button bottom {last}, room {room}");
        let scrolls = room_override.is_some();
        if !scrolls {
            assert!(panel >= last, "{w}x{h}: panel {panel}px ends above the last button's bottom {last}px");
        } else {
            assert!(panel <= room as f64, "capped panel {panel}px exceeds the room {room}px");
        }
        assert!(panel <= room, "{w}x{h}: panel {panel}px runs off the screen ({room}px of room)");
    }
}
