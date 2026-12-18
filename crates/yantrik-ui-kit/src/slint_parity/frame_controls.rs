//! Full-size targets and compact visual feedback in both header layouts.
use super::{
    click, flag, instance, num, press_key, ComponentHandle, ComponentInstance, Key,
    LogicalPosition, Platform, Value, WindowEvent,
};

fn frame_probe() -> ComponentInstance {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { AppHeader } from "app_header.slint";
import { Icons } from "icon.slint";
import { MotionPrefs, ThemeMode } from "theme.slint";
export { MotionPrefs, ThemeMode }
export component Probe inherits Window {
    in property <bool> contract: true;
    in property <bool> terminal: false;
    in property <bool> three: true;
    in-out property <int> action-id: 0;
    in-out property <bool> restored: true;
    bar := AppHeader {
        width: root.width;
        y: 0px;
        bar-contract: root.contract;
        terminal: root.terminal;
        icon: Icons.notes;
        app-id: "notes";
        title: "An unusually long document title in a narrow window";
        show-search: true;
        show-window-controls: true;
        can-minimize: root.three;
        maximized: !root.restored;
        minimize => { root.action-id = 1; }
        toggle-maximize => { root.action-id = 2; root.restored = !root.restored; }
        close-window => { root.action-id = 3; }
    }
}"#,
        "Probe",
    );
    t.set_global_property("MotionPrefs", "reduced", Value::Bool(true))
        .unwrap();
    t.show().unwrap();
    t.window().set_size(slint::PhysicalSize::new(360, 80));
    t
}

#[test]
fn narrow_headers_keep_the_full_control_strip_clickable() {
    let t = frame_probe();
    for (contract, terminal, height) in [(false, false, 48), (true, false, 52), (true, true, 44)] {
        t.set_property("contract", Value::Bool(contract)).unwrap();
        t.set_property("terminal", Value::Bool(terminal)).unwrap();
        for three in [true, false] {
            t.set_property("three", Value::Bool(three)).unwrap();
            let check = |x, y, action| {
                t.set_property("action-id", Value::Number(0.0)).unwrap();
                click(&t, x, y);
                assert_eq!(
                    num(&t, "action-id"),
                    action,
                    "height {height}, three {three}, {x},{y}"
                );
            };
            check(223.0, 1.0, if three { 1.0 } else { 0.0 });
            check(269.0, (height - 1) as f32, 2.0);
            assert!(!flag(&t, "restored"));
            press_key(&t, Key::Return);
            assert!(flag(&t, "restored"));
            check(359.0, 1.0, 3.0);
        }
    }
}

#[test]
fn close_feedback_is_inset_and_legible_without_motion() {
    let t = frame_probe();
    for dark in [true, false] {
        t.set_global_property("ThemeMode", "dark", Value::Bool(dark))
            .unwrap();
        let hover = |x| {
            t.window().dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(x, 2.0),
            });
            slint::platform::update_timers_and_animations();
            t.window().take_snapshot().unwrap()
        };
        let idle = hover(150.0);
        let lit = hover(358.0);
        let (before, after) = (idle.as_slice(), lit.as_slice());
        // The corner still activates Close, but only the rounded inset is painted.
        for (x, y) in [(358, 2), (321, 10), (358, 26)] {
            assert_eq!(before[y * 360 + x], after[y * 360 + x]);
        }
        let fill = after[26 * 360 + 325];
        assert!(fill.r > 160 && fill.g < 90 && fill.b < 110, "{fill:?}");
        let cross = after[26 * 360 + 337];
        assert!(cross.r > 230 && cross.g > 230 && cross.b > 230, "{cross:?}");

        let position = LogicalPosition::new(358.0, 2.0);
        let button = slint::platform::PointerEventButton::Left;
        t.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        let pressed = t.window().take_snapshot().unwrap();
        assert!(pressed.as_slice()[26 * 360 + 325].r < fill.r);
        t.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        click(&t, 291.0, 26.0); // Move keyboard focus off Close before changing theme.
    }
}
