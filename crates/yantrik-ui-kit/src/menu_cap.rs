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
fn the_panel_keeps_itself_on_the_screen_and_the_arrows_scroll() {
    let c = compact();
    assert!(
        c.contains("panel-y: max(Theme.sp-1, min(root.menu-y, root.height - root.panel-height - Theme.sp-1));"),
        "the anchor is clamped by the real height, so no caller estimates the rows"
    );
    for k in ["Key.UpArrow", "Key.DownArrow", "Key.PageUp", "Key.PageDown", "Key.Escape"] {
        assert!(c.contains(k), "{k} is handled when the menu scrolls");
    }
    assert!(c.contains("if (root.capped) { self.focus(); }"), "the menu takes the keys only when it has to scroll");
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

/// The dismiss paths of a capped menu, run in a real (software, displayless) window with the
/// kit's own `YContextMenu`. The probe's key owner closes the menu the way the terminal, desktop
/// and taskbar call sites do (one `changed` handler hands the keys back), then a typed key must
/// reach the owner after Escape and after a click on the backdrop. The terminal workbench itself
/// imports the shell's component tree, which the kit cannot build, so the probe stands in for it.
#[test]
fn keys_return_to_the_owner_after_escape_and_after_a_backdrop_click() {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Key, PointerEventButton, WindowAdapter, WindowEvent};
    use slint::{ComponentHandle, LogicalPosition, SharedString};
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
    let rows: Vec<String> = (0..24).map(|i| format!("{{ id: \"r{i}\", label: \"Row {i}\" }}")).collect();
    let src = format!(
        r#"import {{ YContextMenu }} from "y_context_menu.slint";
export component Probe inherits Window {{
    width: 800px; height: 600px;
    in-out property <bool> menu-open: false;
    in-out property <string> typed: "";
    changed menu-open => {{ if (!root.menu-open) {{ keys.focus(); }} }}
    keys := FocusScope {{
        init => {{ self.focus(); }}
        key-pressed(e) => {{ root.typed += e.text; return accept; }}
    }}
    if root.menu-open : YContextMenu {{
        open: true; menu-x: 300px; menu-y: 100px;
        actions: [{}];
        close-menu => {{ root.menu-open = false; }}
    }}
}}"#,
        rows.join(", ")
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

    let key = |c: char| {
        let t = SharedString::from(c.to_string());
        probe.window().dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
        probe.window().dispatch_event(WindowEvent::KeyReleased { text: t });
    };
    let typed = || probe.get_property("typed").unwrap();
    let open = || {
        probe.set_property("menu-open", Value::Bool(true)).unwrap();
        slint::platform::update_timers_and_animations();
    };
    let is_open = || probe.get_property("menu-open").unwrap() == Value::Bool(true);

    key('a');
    assert_eq!(typed(), Value::String("a".into()), "the owner has the keys before the menu opens");

    // Escape: the capped menu holds the keys, closes, and the owner has them back.
    open();
    assert!(is_open());
    probe.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Escape.into() });
    probe.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Escape.into() });
    assert!(!is_open(), "Escape closes a capped menu");
    key('b');
    assert_eq!(typed(), Value::String("ab".into()), "a typed key reaches the owner after Escape");

    // A click on the backdrop, away from the panel.
    open();
    assert!(is_open());
    let at = LogicalPosition::new(40.0, 40.0);
    probe.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Left });
    probe.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Left });
    assert!(!is_open(), "a click outside closes the menu");
    key('c');
    assert_eq!(typed(), Value::String("abc".into()), "a typed key reaches the owner after a backdrop click");
}

#[test]
fn each_call_site_hands_the_keys_back_from_one_place() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |f: &str| strip(&std::fs::read_to_string(root.join(format!("crates/yantrik-ui-slint/ui/{f}.slint"))).unwrap());
    let t = read("terminal_workbench");
    assert_eq!(t.matches("changed menu-open").count(), 1);
    assert!(t.contains("if (!root.menu-open) { terminal-keys.focus(); }"));
    let a = read("app");
    assert!(a.contains("changed taskbar-menu-open => { if (!root.taskbar-menu-open) { global-keys.focus(); } }"));
    assert!(a.contains("menu-dismissed => { global-keys.focus(); }"));
    let d = read("desktop");
    assert!(d.contains("changed menu-shown => { if (!root.menu-shown) { root.menu-dismissed(); } }"));
}

/// The three call sites compile with the hand-back handlers (the interpreter's front end, no renderer).
#[test]
fn the_call_sites_compile() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ui = root.join("crates/yantrik-ui-slint/ui");
    for f in ["terminal_workbench", "desktop", "app"] {
        let mut compiler = slint_interpreter::Compiler::default();
        compiler.set_include_paths(vec![
            ui.clone(),
            root.join("crates/yantrik-design-tokens/slint"),
            root.join("crates/yantrik-ui-kit/slint"),
        ]);
        let path = ui.join(format!("{f}.slint"));
        let src = std::fs::read_to_string(&path).unwrap();
        let mut fut = Box::pin(compiler.build_from_source(src, path));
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
        assert!(errors.is_empty(), "{f}.slint does not compile:\n  {}", errors.join("\n  "));
    }
}
