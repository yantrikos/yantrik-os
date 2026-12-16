//! Disclosure belongs to a notice id, never its position in the Lens.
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
fn a_new_notice_cannot_inherit_the_open_controls() {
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
        import { NoticeCard, InboxState } from "components/for_you.slint";
        export { InboxState }
        export component Probe inherits Window {
            in property <string> notice-id: "first";
            in property <bool> interrupt;
            in property <string> answer;
            out property <length> notice-height: notice.height;
            notice := NoticeCard {
                x: 0px; y: 0px; width: 380px;
                data: { id: root.notice-id, title: "Meeting notes", family: "Calendar",
                    body: "Review your draft.", sender: "Calendar", why: "Meeting preparation",
                    action-label: "Open", interrupt: root.interrupt, answer-0: root.answer };
            }
        }"#;
    let mut future =
        Box::pin(compiler.build_from_source(src.into(), ui.join("notice-probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(result) = future.as_mut().poll(&mut cx) {
            break result;
        }
    };
    assert!(
        !result.has_errors(),
        "{:?}",
        result.diagnostics().collect::<Vec<_>>()
    );
    let probe = result.component("Probe").unwrap().create().unwrap();
    probe
        .set_global_property("InboxState", "expanded", true.into())
        .unwrap();
    probe.show().unwrap();
    window.set_size(slint::PhysicalSize::new(380, 500));
    let height = || {
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(380, 500);
        for _ in 0..2 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(frame.make_mut_slice(), 380);
            });
        }
        num(probe.get_property("notice-height").unwrap())
    };
    let summary = height();
    assert!(summary > 0. && summary < 100.);
    probe
        .set_global_property("InboxState", "detail-id", Value::String("first".into()))
        .unwrap();
    let full = height();
    assert!(full > summary, "open {full}, closed {summary}");
    probe
        .set_property("notice-id", Value::String("second".into()))
        .unwrap();
    assert_eq!(height(), summary);
    probe.set_property("interrupt", true.into()).unwrap();
    assert!(height() > summary);
    probe.set_property("interrupt", false.into()).unwrap();
    probe
        .set_property("answer", Value::String("Ready".into()))
        .unwrap();
    assert!(height() > summary);
}
