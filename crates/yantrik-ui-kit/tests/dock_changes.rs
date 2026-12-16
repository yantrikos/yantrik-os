//! Real pointer events against the production dock, with synthetic OS receipts.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
use std::cell::RefCell;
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
fn hold_releases_without_a_tap_and_changes_routes_receipt_ids() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Platform(window.clone()))).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        ui.clone(),
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let src = r#"
        import { GroundedDock } from "components/grounded_dock.slint";
        import { DeedData } from "components/message_bubble.slint";
        export { ReplyActions } from "components/message_bubble.slint";
        export { DockRecord } from "components/dock_changes.slint";
        export component Probe inherits Window {
            out property <[DeedData]> samples: [
                {id:"first", sentence:"Garden", app:"Notes", object-app:"notes", time:"08:32", state:"done", can-open:true, can-take-back:true},
                {id:"second", sentence:"Planning", app:"Calendar", object-app:"calendar", time:"08:12", state:"done", can-open:true, can-take-back:true},
                {id:"last", sentence:"Volunteer", app:"Mail", object-app:"email", time:"07:40", state:"done", can-open:true, can-take-back:true}
            ];
            in-out property <bool> panel;
            in property <bool> private-mode;
            out property <bool> down;
            out property <bool> asked;
            GroundedDock {
                height: 100%; width: 100%;
                changes-open <=> root.panel;
                private-mode: root.private-mode;
                y-held(on) => { root.down = on; }
                open-companion => { root.asked = true; }
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("dock-test.slint")));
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
    for key in ["rows", "recent"] {
        probe
            .set_global_property("DockRecord", key, probe.get_property("samples").unwrap())
            .unwrap();
    }
    let reads = Rc::new(RefCell::new(Vec::new()));
    let requested = reads.clone();
    probe
        .set_global_callback("DockRecord", "read", move |args| {
            requested.borrow_mut().push(args[0].clone());
            Value::Void
        })
        .unwrap();
    let log = Rc::new(RefCell::new(Vec::new()));
    for callback in ["open-deed", "take-back-deed"] {
        let log = log.clone();
        probe
            .set_global_callback("ReplyActions", callback, move |args| {
                log.borrow_mut().push((callback, args[0].clone()));
                Value::Void
            })
            .unwrap();
    }
    probe.show().unwrap();
    let draw = |width, height| {
        window.set_size(slint::PhysicalSize::new(width, height));
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(pixels.make_mut_slice(), width as usize);
            });
        }
    };
    let button = PointerEventButton::Left;
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let flag = |key| probe.get_property(key).unwrap() == Value::Bool(true);
    draw(1280, 800);
    let position = slint::LogicalPosition::new(670., 768.);
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    draw(1280, 800);
    std::thread::sleep(std::time::Duration::from_millis(320));
    draw(1280, 800);
    assert!(flag("down"));
    assert_eq!(reads.take(), [Value::Bool(true)]);
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    draw(1280, 800);
    assert!(!flag("down") && !flag("panel") && !flag("asked"));
    assert_eq!(reads.take(), [Value::Bool(false)]);

    click(670., 768.);
    draw(1280, 800);
    assert!(flag("panel"));
    assert_eq!(reads.take(), [Value::Bool(true)]);
    probe
        .set_global_property("DockRecord", "busy", Value::Bool(true))
        .unwrap();
    click(630., 376.);
    assert!(log.take().is_empty());
    probe
        .set_global_property("DockRecord", "busy", Value::Bool(false))
        .unwrap();
    click(630., 376.);
    assert_eq!(
        log.take(),
        [("take-back-deed", Value::String("first".into()))]
    );
    assert!(flag("panel"));
    click(540., 504.);
    assert_eq!(log.take(), [("open-deed", Value::String("second".into()))]);
    assert!(!flag("panel"));
    draw(640, 480);
    click(350., 448.);
    draw(640, 480);
    assert!(flag("panel"));
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(250., 220.),
        delta_x: 0.,
        delta_y: -600.,
    });
    draw(640, 480);
    click(444., 312.);
    assert_eq!(
        log.take(),
        [("take-back-deed", Value::String("last".into()))]
    );
    click(580., 220.);
    draw(640, 480);
    assert!(!flag("panel"));
    reads.take();
    probe
        .set_property("private-mode", Value::Bool(true))
        .unwrap();
    click(350., 448.);
    draw(640, 480);
    click(444., 312.);
    assert!(log.take().is_empty() && reads.take().is_empty());
    click(444., 370.);
    assert!(!flag("panel") && flag("asked"));
}
