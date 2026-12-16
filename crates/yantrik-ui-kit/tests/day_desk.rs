//! The same handover is reachable from the headline and the paper, even at 800×480.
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
fn desk_routes_the_handover_calendar_and_ask() {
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
        import { DesktopScreen } from "desktop.slint";
        import { BenchItem } from "components/bench_state.slint";
        import { DeskNextRow } from "components/desk_next.slint";
        import { Theme } from "theme.slint";
        export { DeskNextState } from "components/desk_next.slint";
        export { OneLineState } from "components/one_true_line.slint";
        export { BenchState } from "components/bench_state.slint";
        export component Probe inherits Window {
            default-font-family: Theme.font-ui;
            out property <string> opened;
            out property <int> launches;
            out property <[DeskNextRow]> agenda: [
                { title:"Stand-up", when:"11:30", minute:690, prepared:true },
                { title:"Review", when:"11:30", minute:690 },
                { title:"Planning", when:"09:00", minute:540, tomorrow:true }
            ];
            out property <length> bench-y: Theme.status-bar-height + desk.bench-top;
            out property <[BenchItem]> icons: [
                { id: "a" }, { id: "b" }, { id: "c" }, { id: "d" }, { id: "e" }, { id: "f" },
                { id: "g" }, { id: "h" }, { id: "i" }, { id: "j" }, { id: "k" }, { id: "l" }
            ];
            desk := DesktopScreen {
                width: 100%; height: 100%; companion-online: true;
                clock-text: "08:42"; greeting-text: "Good morning";
                open-lens => { root.opened = "ask"; }
                launch-app(id) => { root.opened = id; root.launches += 1; }
            }
        }"#;
    let mut future = Box::pin(compiler.build_from_source(src.into(), ui.join("desk-test.slint")));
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
    let set = |k, s: &str| {
        probe
            .set_global_property("OneLineState", k, Value::String(s.into()))
            .unwrap()
    };
    set("id", "garden");
    set("thing", "Garden review");
    set("first", "Garden review is at 10,");
    set("second", "and your notes are ready.");
    set("did", "Nothing was sent or changed.");
    set("show", "open_folder");
    set("show-label", "Show me the drafts");
    probe
        .set_global_property(
            "DeskNextState",
            "rows",
            probe.get_property("agenda").unwrap(),
        )
        .unwrap();
    let log = Rc::new(RefCell::new(Vec::new()));
    for (global, callback) in [
        ("OneLineState", "show-me"),
        ("OneLineState", "not-now"),
        ("BenchState", "continue-open"),
    ] {
        let log = log.clone();
        probe
            .set_global_callback(global, callback, move |args| {
                log.borrow_mut().push((callback, args.to_vec()));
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let handover = (
        "show-me",
        vec![
            Value::String("garden".into()),
            Value::String("open_folder".into()),
        ],
    );
    draw(1280, 800);
    click(160., 322.);
    click(954., 210.);
    click(320., 322.);
    assert_eq!(
        log.take(),
        [
            handover.clone(),
            handover.clone(),
            ("not-now", vec![Value::String("garden".into())])
        ]
    );
    // Equal start times need separate labels. The third entry is tomorrow.
    for x in [572., 802., 1032.] {
        click(x, 450.);
        assert_eq!(
            probe.get_property("opened").unwrap(),
            Value::String("calendar".into())
        );
    }
    assert_eq!(probe.get_property("launches").unwrap(), Value::Number(3.));
    draw(800, 480);
    click(90., 134.);
    click(600., 93.);
    assert_eq!(log.take(), [handover.clone(), handover]);
    set("id", "attention");
    set("show", "attention");
    probe
        .set_global_property("OneLineState", "decision", true.into())
        .unwrap();
    draw(800, 480);
    click(600., 93.);
    click(225., 134.);
    click(90., 134.);
    assert_eq!(
        log.take(),
        [(
            "show-me",
            vec![
                Value::String("attention".into()),
                Value::String("attention".into())
            ]
        )]
    );
    set("id", "");
    set("first", "No decisions are waiting.");
    set("second", "");
    set("did", "");
    probe
        .set_global_property("OneLineState", "decision", false.into())
        .unwrap();
    probe
        .set_global_property("BenchState", "has-continue", true.into())
        .unwrap();
    probe
        .set_global_property(
            "BenchState",
            "continue-title",
            Value::String("Field notes".into()),
        )
        .unwrap();
    draw(800, 480);
    click(600., 93.);
    assert_eq!(log.take(), [("continue-open", vec![])]);
    // Two or more rows leave space for the four-row icon workspace.
    probe
        .set_global_property("BenchState", "items", probe.get_property("icons").unwrap())
        .unwrap();
    draw(1280, 800);
    let Value::Number(top) = probe.get_property("bench-y").unwrap() else {
        panic!("missing icon area")
    };
    assert!((200.0..260.0).contains(&top), "first icon at {top}");
    click(960., 200.);
    assert_eq!(
        probe.get_property("opened").unwrap(),
        Value::String("ask".into())
    );
}
