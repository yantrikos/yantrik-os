//! `YContextMenu` caps its height to the space the screen leaves, scrolls what does not fit, and
//! keeps itself on the screen at its real row height (round 3, #1725). A 24-row desktop menu at
//! 36px a row is about 870px, which does not fit an 800x600 screen. These read the source, as the
//! kit's other layout guards do (`slint_source`), and compile the component through the
//! interpreter's front end; the sandbox has no display to measure a rendered menu on.

use crate::slint_source::strip;

const MENU: &str = include_str!("../slint/y_context_menu.slint");

fn compact() -> String {
    strip(MENU).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_panel_is_capped_to_the_screen_and_the_rows_scroll() {
    let c = compact();
    assert!(
        c.contains("out property <length> panel-height: min(root.content-height, max(0px, root.height - 2 * Theme.sp-1));"),
        "the panel is the rows' height, up to what the screen leaves less a margin each side"
    );
    assert!(c.contains("height: root.panel-height;"), "the panel takes the capped height");
    assert!(c.contains("viewport-height: root.content-height;"), "the rows scroll in a viewport of their own height");
    assert!(c.contains("interactive: root.capped;"), "the wheel and a drag scroll only when capped");
    assert!(c.contains("out property <bool> capped: root.content-height > root.panel-height;"));
}

#[test]
fn the_panel_keeps_itself_on_the_screen_and_takes_no_keys() {
    let c = compact();
    assert!(
        c.contains("panel-y: max(Theme.sp-1, min(root.menu-y, root.height - root.panel-height - Theme.sp-1));"),
        "the anchor is clamped by the real height, so no caller estimates the rows"
    );
    assert!(!c.contains("FocusScope") && !c.contains("key-pressed") && !c.contains(".focus()"), "the menu takes no keys (#1733)");
    assert!(c.contains("height: Theme.h-regular;"), "rows are the control height");
}

#[test]
fn no_call_site_estimates_the_rows_height() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for f in ["desktop", "app", "terminal_workbench"] {
        let src = std::fs::read_to_string(root.join(format!("crates/yantrik-ui-slint/ui/{f}.slint"))).unwrap();
        let src = strip(&src);
        assert!(!src.contains("* 32px + 12px"), "{f}.slint still sizes the menu from a 32px row");
        for l in src.lines().filter(|l| l.contains("menu-y:") && l.contains("root.height -")) {
            assert!(!l.contains("200px") && !l.contains("120px"), "{f}.slint guesses the menu's height: {l}");
        }
    }
}

#[test]
fn the_menu_compiles_with_a_24_row_list() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut compiler = slint_interpreter::Compiler::default();
    compiler.set_include_paths(vec![
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let rows: Vec<String> = (0..24)
        .map(|i| format!("{{ id: \"r{i}\", label: \"Row {i}\", separator-after: {} }}", i % 6 == 5))
        .collect();
    let src = format!(
        "import {{ YContextMenu }} from \"y_context_menu.slint\";\nexport component Probe inherits Window {{ width: 800px; height: 600px; YContextMenu {{ open: true; menu-y: 500px; actions: [{}]; }} }}",
        rows.join(", ")
    );
    let mut fut = Box::pin(compiler.build_from_source(src, root.join("crates/yantrik-ui-kit/slint/probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            break r;
        }
    };
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .map(|d| d.to_string())
        .collect();
    assert!(errors.is_empty(), "the menu does not compile:\n  {}", errors.join("\n  "));
    // 24 rows at 36px plus padding is taller than 600px: the cap has work to do.
    assert!(24.0 * 36.0 + 8.0 > 600.0 - 8.0);
}

/// An uncapped and a capped `YContextMenu` open and close over a focused text field, in a real
/// (software, displayless) window: the field has the focus before, while, and after. Nothing about
/// focus differs from a build without the menu (#1725 round 5).
#[test]
fn a_menu_leaves_focus_where_it_was_capped_or_not() {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{PointerEventButton, WindowAdapter, WindowEvent};
    use slint::{ComponentHandle, LogicalPosition};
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
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).expect("one platform for this test binary");

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rows = |n: usize| (0..n).map(|i| format!("{{ id: \"r{i}\", label: \"Row {i}\" }}")).collect::<Vec<_>>().join(", ");
    let src = format!(
        r#"import {{ YContextMenu }} from "y_context_menu.slint";
export component Probe inherits Window {{
    width: 800px; height: 600px;
    in-out property <bool> short-open: false;
    in-out property <bool> tall-open: false;
    out property <bool> field-focused: field.has-focus;
    field := TextInput {{ x: 10px; y: 10px; width: 200px; height: 30px; text: "ask"; }}
    if root.short-open : YContextMenu {{
        open: true; menu-x: 300px; menu-y: 100px;
        actions: [{}];
        close-menu => {{ root.short-open = false; }}
    }}
    if root.tall-open : YContextMenu {{
        open: true; menu-x: 300px; menu-y: 100px;
        actions: [{}];
        close-menu => {{ root.tall-open = false; }}
    }}
}}"#,
        rows(4),
        rows(24)
    );
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
    let mut fut = Box::pin(compiler.build_from_source(src, root.join("crates/yantrik-ui-kit/slint/probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            break r;
        }
    };
    let probe = result.component("Probe").expect("the probe compiles").create().unwrap();
    probe.window().set_size(slint::PhysicalSize::new(800, 600));
    probe.show().unwrap();

    let click = |x: f32, y: f32| {
        let at = LogicalPosition::new(x, y);
        probe.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Left });
        probe.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Left });
    };
    let flag = |name: &str| probe.get_property(name).unwrap() == Value::Bool(true);

    click(20.0, 20.0);
    assert!(flag("field-focused"), "the field takes focus from a click");

    for prop in ["short-open", "tall-open"] {
        // Closed by a click on the backdrop.
        probe.set_property(prop, Value::Bool(true)).unwrap();
        slint::platform::update_timers_and_animations();
        assert!(flag(prop));
        assert!(flag("field-focused"), "{prop}: the field keeps focus while the menu is open");
        click(600.0, 500.0);
        assert!(!flag(prop), "{prop}: a click outside closes the menu");
        assert!(flag("field-focused"), "{prop}: the field keeps focus after the backdrop click");

        // Closed by a row (the first row, inside the panel at 300,100).
        probe.set_property(prop, Value::Bool(true)).unwrap();
        slint::platform::update_timers_and_animations();
        click(400.0, 100.0 + 4.0 + 18.0);
        assert!(!flag(prop), "{prop}: a row click closes the menu");
        assert!(flag("field-focused"), "{prop}: the field keeps focus after a row click");
    }
}
