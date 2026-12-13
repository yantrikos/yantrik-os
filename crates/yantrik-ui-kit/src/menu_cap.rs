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
