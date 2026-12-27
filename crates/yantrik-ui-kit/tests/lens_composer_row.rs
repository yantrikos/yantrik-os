//! The Lens box's button row fits its box (#1902): while a mind works and there is text, the row
//! holds the attach button, the mind picker, the model picker, Stop and Queue. Queue ran past the
//! box's edge ("Queu"). The pickers give way first (marks only); Stop and Queue never clip, at the
//! Lens's width, at the largest text, and with a long model name.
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
fn no_button_of_the_row_ends_past_the_box() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        ui.clone(),
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let src = r#"
        import { ChatComposer } from "components/chat_composer.slint";
        import { PickerState } from "components/picker_state.slint";
        import { TextScale } from "theme.slint";
        export { PickerState, TextScale }
        export component Probe inherits Window {
            in property <string> turn: "running";
            in property <string> mode: "queue";
            out property <length> box-right: c.box-right;
            out property <length> buttons-left: c.buttons-left;
            out property <length> buttons-right: c.buttons-right;
            out property <length> pickers-right: c.pickers-right;
            out property <length> pickers-uncut-right: c.pickers-uncut-right;
            public function type-words() { c.fill("a second message"); }
            c := ChatComposer {
                x: 0px; y: 0px; width: parent.width; height: self.bar-height;
                mind-name: "Hermes";
                run-active: true;
                turn: root.turn;
                mode: root.mode;
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("row-probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
            break result;
        }
    };
    assert!(!result.has_errors(), "{:?}", result.diagnostics().collect::<Vec<_>>());
    let probe = result.component("Probe").unwrap().create().unwrap();
    probe.show().unwrap();
    let settle = |width: u32| {
        window.set_size(slint::PhysicalSize::new(width, 400));
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, 400);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), width as usize);
            });
        }
    };
    probe.invoke("type-words", &[]).unwrap();
    let long = "an-extremely-long-model-name-from-a-provider-v4.1-preview-2026";
    probe.set_global_property("PickerState", "mind-label", Value::String("Hermes".into())).unwrap();
    probe.set_global_property("PickerState", "model-label", Value::String(long.into())).unwrap();
    // 1.5 is the largest the text-size choice offers (onboarding_first_run.slint).
    for scale in [1.0, 1.25, 1.5] {
        probe.set_global_property("TextScale", "factor", Value::Number(scale)).unwrap();
        for turn in ["running", "stopping", ""] {
            for mode in ["queue", "answer", "retry", ""] {
                for width in [360u32, 380, 400, 480] {
                    probe.set_property("turn", Value::String(turn.into())).unwrap();
                    probe.set_property("mode", Value::String(mode.into())).unwrap();
                    settle(width);
                    let get = |p: &str| num(probe.get_property(p).unwrap());
                    let ctx = format!("scale {scale}, turn {turn:?}, mode {mode:?}, width {width}");
                    assert!(get("buttons-right") <= get("box-right") + 0.5, "buttons run past the box: {ctx}");
                    assert!(get("pickers-right") <= get("buttons-left") + 0.5, "pickers cover the buttons: {ctx}");
                }
            }
        }
    }

    // A problem's one press stands beside the pickers and is never cut off ("Unloc", VM 543, 27 December), in the Lens as it is.
    probe.set_global_property("TextScale", "factor", Value::Number(1.0)).unwrap();
    probe.set_property("turn", Value::String("".into())).unwrap();
    probe.set_property("mode", Value::String("".into())).unwrap();
    probe.set_global_property("PickerState", "status-words", Value::String("your keys are locked".into())).unwrap();
    for mind in ["Hermes", "Yantrik Companion"] {
        probe.set_global_property("PickerState", "mind-label", Value::String(mind.into())).unwrap();
        for fix in ["Unlock", "Add key", "Try again", "Pick again"] {
            probe.set_global_property("PickerState", "fix-label", Value::String(fix.into())).unwrap();
            settle(440);
            let get = |p: &str| num(probe.get_property(p).unwrap());
            assert!(get("pickers-uncut-right") <= get("pickers-right") + 0.5, "{fix} beside {mind}: {} of {}", get("pickers-uncut-right"), get("pickers-right"));
        }
    }
}
