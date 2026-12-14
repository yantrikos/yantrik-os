//! The Slint arithmetic against its pure Rust twins.
//!
//! `header_layout` and `scaffold_layout` are the specification of record; the components draw
//! with the same numbers. These tests run the real `.slint` through the interpreter (no window,
//! the software renderer's minimal platform) and require the same answers at the spec's widths
//! and at every breakpoint. One test function, because Slint is thread-bound and the platform is
//! installed once.
use crate::scaffold_layout::{plan, sidebar_width, INSPECTOR};
use slint_interpreter::{Compiler, ComponentInstance, Value};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Platform;
impl slint::platform::Platform for Platform {
    fn create_window_adapter(&self) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

pub fn compile(src: &str) -> slint_interpreter::CompilationResult {
    let root = repo();
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let mut fut = Box::pin(compiler.build_from_source(src.to_string(), root.join("crates/yantrik-ui-kit/slint/probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            return r;
        }
    }
}

fn instance(src: &str, name: &str) -> ComponentInstance {
    let result = compile(src);
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .map(|d| d.to_string())
        .collect();
    assert!(errors.is_empty(), "does not compile:\n  {}", errors.join("\n  "));
    result.component(name).unwrap().create().unwrap()
}

fn num(i: &ComponentInstance, name: &str) -> f64 {
    match i.get_property(name).unwrap() {
        Value::Number(n) => n,
        other => panic!("{name} is {other:?}"),
    }
}
fn flag(i: &ComponentInstance, name: &str) -> bool {
    match i.get_property(name).unwrap() {
        Value::Bool(b) => b,
        other => panic!("{name} is {other:?}"),
    }
}

#[test]
fn the_slint_arithmetic_matches_the_rust_twins() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    scaffold();
    header();
}

fn scaffold() {
    let t = instance(
        r#"import { AppScaffold } from "app_scaffold.slint";
export component Probe inherits Window {
    in property <length> w: 1000px;
    in property <bool> sw: true;
    in property <bool> sel: false;
    width: root.w; height: 600px;
    f := AppScaffold { width: root.w; height: 600px; sidebar-wanted: root.sw; has-selection: root.sel; selection-key: "k"; }
    out property <length> sidebar: f.sidebar-width;
    out property <length> inspector: f.inspector-width;
    out property <length> work-x: f.work-x;
    out property <length> work-width: f.work-width;
    out property <bool> persistent: f.sidebar-persistent;
    out property <bool> shown: f.inspector-shown;
    out property <int> bar: f.inspector-bar-height / 1px;
}"#,
        "Probe",
    );
    for sw in [true, false] {
        for sel in [true, false] {
            t.set_property("sw", Value::Bool(sw)).unwrap();
            t.set_property("sel", Value::Bool(sel)).unwrap();
            for l in 380..=2100 {
                t.set_property("w", Value::Number(l as f64)).unwrap();
                let want = plan(l as f32, sw, sel);
                let got = (flag(&t, "persistent"), flag(&t, "shown"));
                assert_eq!(got, (want.sidebar, want.inspector), "width {l}, sidebar wanted {sw}, selection {sel}");
                let s = if want.sidebar { sidebar_width(l as f32) } else { 0.0 };
                assert_eq!(num(&t, "sidebar") as f32, s, "sidebar at {l}");
                assert_eq!(num(&t, "inspector") as f32, if want.inspector { INSPECTOR } else { 0.0 }, "inspector at {l}");
                if want.sidebar || want.inspector {
                    let work = l as f32 - s - if want.inspector { INSPECTOR } else { 0.0 } - if want.sidebar { 1.0 } else { 0.0 } - if want.inspector { 1.0 } else { 0.0 };
                    assert_eq!(num(&t, "work-width") as f32, work, "work at {l}");
                }
            }
        }
    }
    assert_eq!(num(&t, "bar"), 54.0);
}

#[test]
fn the_window_and_every_kit_screen_compile() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    for src in [
        r#"import { AppWindow } from "app_window.slint"; export component A inherits AppWindow { title: "A"; Rectangle { } }"#,
        r#"import { AppHeader } from "app_header.slint"; export component A inherits Window { AppHeader { bar-contract: true; } }"#,
        r#"import { AppFrame } from "app_frame.slint"; export component A inherits Window { AppFrame { Rectangle { } } }"#,
    ] {
        let _ = instance(src, "A");
    }
}

fn header() {
    use crate::header_layout::{layout, Input, Role, Secondary, Trailing};
    let make = |variant: i32| instance(
        &(r#"import { AppHeader, AppAction } from "app_header.slint";
import { Icons } from "icon.slint";
export component Probe inherits Window {
    in property <length> w: 1000px;
    in property <length> side: 0px;
    in property <bool> route: false;
    in property <int> variant: VARIANT;
    width: root.w; height: 52px;
    h := AppHeader {
        width: root.w;
        bar-contract: true;
        window-bar: true;
        title: "Notes";
        icon: Icons.notes;
        show-search: true;
        sidebar-width: root.side;
        route: root.route;
        leading-actions: [{ id: "focus", icon: Icons.list, label: "Library", role: 3 }];
        primary: { id: "new", icon: Icons.plus, label: "New note", emphasis: 2 };
        actions: root.variant == 0 ? root.set0 : root.set1;
    }
    property <[AppAction]> set0: [{ id: "import", icon: Icons.import, label: "Import", priority: -1 }];
    property <[AppAction]> set1: [{ id: "a", icon: Icons.list, label: "A", priority: 1 },
               { id: "b", icon: Icons.list, label: "B" },
               { id: "v", icon: Icons.list, label: "V", role: 1, priority: 2 },
               { id: "i", icon: Icons.list, label: "I", role: 2, priority: 3 },
               { id: "m", icon: Icons.list, label: "M", priority: -1 }];
    out property <length> search-x: h.m-search-x;
    out property <length> search-w: h.m-search-w;
    out property <bool> search-compact: h.search-compact;
    out property <bool> search-shown: h.m-search-shown;
    out property <length> primary-x: h.m-primary-x;
    out property <length> primary-w: h.m-primary-w;
    out property <bool> primary-shown: h.m-primary-shown;
    out property <length> more-x: h.m-more-x;
    out property <bool> more-shown: h.m-more-shown;
    out property <length> controls-x: h.m-controls-x;
    out property <length> lead-end: h.m-lead-end;
    out property <int> inline: h.m-inline;
    out property <length> name-w: h.m-name-w;
    out property <int> n-elig: h.m-n-elig;
    out property <int> n-menu: h.m-n-menu;
    out property <int> capacity: h.m-capacity;
    out property <int> acts: h.actions.length;
    out property <int> var: root.variant;
    out property <length> label-w: h.m-primary-label-w;
}"#)
            .replace("VARIANT", &variant.to_string()),
        "Probe",
    );
    for variant in [0, 1] {
        let t = make(variant);
        for route in [false, true] {
            for l in 380..=2000 {
                for side in [0.0, sidebar_width(l as f32) as f64] {
                    if side > 0.0 && l < 620 {
                        continue;
                    }
                    t.set_property("w", Value::Number(l as f64)).unwrap();
                    t.set_property("side", Value::Number(side)).unwrap();
                    t.set_property("route", Value::Bool(route)).unwrap();
                    t.set_property("variant", Value::Number(variant as f64)).unwrap();
                    let name_w = num(&t, "name-w") as f32;
                    let label_w = num(&t, "label-w") as f32;
                    let secondaries = if variant == 0 {
                        vec![Secondary { id: "import".into(), priority: -1, role: Role::Normal }]
                    } else {
                        vec![
                            Secondary { id: "a".into(), priority: 1, role: Role::Normal },
                            Secondary { id: "b".into(), priority: 0, role: Role::Normal },
                            Secondary { id: "v".into(), priority: 2, role: Role::View },
                            Secondary { id: "i".into(), priority: 3, role: Role::Inspector },
                            Secondary { id: "m".into(), priority: -1, role: Role::Normal },
                        ]
                    };
                    let desk_w = 74;
                    let want = layout(&Input {
                        l: l as f32,
                        trailing: if route { Trailing::Desk(desk_w) } else { Trailing::Controls3 },
                        sidebar: side as f32,
                        name_w,
                        has_search: true,
                        primary_label_w: Some(label_w),
                        secondaries,
                        leading: 1,
                        presence_w: 0.0,
                        menu_extra: false,
                        mind_present: false,
                    });
                    let ctx = format!("variant {variant} route {route} width {l} sidebar {side}");
                    // The Desk word is measured by the real text here; compare only what does not depend on it.
                    if !route {
                        assert_eq!(num(&t, "controls-x") as f32, l as f32 - 138.0, "{ctx}");
                    }
                    assert_eq!(flag(&t, "more-shown"), want.more.is_some(), "more shown, {ctx}");
                    assert_eq!(flag(&t, "search-shown"), want.search.is_some(), "search shown, {ctx}");
                    assert_eq!(flag(&t, "primary-shown"), want.primary.is_some(), "primary shown, {ctx}");
                    assert_eq!(num(&t, "inline") as usize, want.inline.len(), "inline count, {ctx} elig {} menu {} cap {} acts {} var {} lead-end {}", num(&t, "n-elig"), num(&t, "n-menu"), num(&t, "capacity"), num(&t, "acts"), num(&t, "var"), num(&t, "lead-end"));
                    if route {
                        continue;
                    }
                    assert_eq!(num(&t, "lead-end") as f32, want.lead_end, "lead end, {ctx}");
                    if let Some(m) = want.more {
                        assert_eq!(num(&t, "more-x") as f32, m.x, "more x, {ctx}");
                    }
                    if let Some(p) = want.primary {
                        assert_eq!(num(&t, "primary-x") as f32, p.x, "primary x, {ctx}");
                        assert_eq!(num(&t, "primary-w") as f32, p.w, "primary w, {ctx}");
                    }
                    if let Some(s) = want.search {
                        assert_eq!(flag(&t, "search-compact"), want.search_compact, "compact, {ctx}");
                        assert_eq!(num(&t, "search-x") as f32, s.x, "search x, {ctx}");
                        assert_eq!(num(&t, "search-w") as f32, s.w, "search w, {ctx}");
                    }
                }
            }
        }
    }
}


/// A window behind recedes, and its controls stay reachable: the navy tint covers the body only,
/// never the bar, and the controls sit at the same place and the same size as when it is active.
#[test]
fn an_inactive_window_keeps_its_controls_reachable() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { AppFrame } from "app_frame.slint";
import { AppHeader } from "app_header.slint";
import { WindowChrome } from "window_chrome.slint";
export { WindowChrome }
export component Probe inherits Window {
    in property <bool> active: true;
    width: 800px; height: 600px;
    h := AppHeader { width: 800px; bar-contract: true; window-bar: true; title: "Notes"; }
    f := AppFrame { width: 800px; height: 600px; bar-height: h.height; active: root.active; Rectangle { } }
    out property <length> body-y: f.body-y;
    out property <length> body-height: f.body-height;
    out property <length> controls-x: h.m-controls-x;
    out property <length> bar: h.height;
}"#,
        "Probe",
    );
    for active in [true, false] {
        t.set_property("active", Value::Bool(active)).unwrap();
        assert_eq!(num(&t, "body-y"), 52.0, "the tint starts under the bar");
        assert_eq!(num(&t, "body-height"), 548.0);
        assert_eq!(num(&t, "controls-x"), 800.0 - 138.0, "the controls do not move when the window is behind");
        assert_eq!(num(&t, "bar"), 52.0);
    }
    // The tint is a child of the body rectangle, so it cannot reach the bar, and it takes no input.
    let frame = std::fs::read_to_string(repo().join("crates/yantrik-ui-kit/slint/app_frame.slint")).unwrap();
    let tint = frame.find("background: Theme.behind-tint;").expect("the recede tint");
    let body = frame.find("y: root.body-y;").expect("the body");
    assert!(tint > body, "the tint is inside the body");
    assert!(!frame.contains("TouchArea"), "the frame takes no input");
    assert!(!frame.contains("drop-shadow"), "no shadows on either tier");
}

/// The window controls: 46-wide targets at full bar height, 138 or 92 measured.
#[test]
fn the_window_controls_are_measured() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { WindowControls } from "window_controls.slint";
export component Probe inherits Window {
    in property <bool> three: true;
    c := WindowControls { show-minimize: root.three; bar-height: 52px; }
    out property <length> w: c.controls-width;
}"#,
        "Probe",
    );
    assert_eq!(num(&t, "w"), 138.0);
    t.set_property("three", Value::Bool(false)).unwrap();
    assert_eq!(num(&t, "w"), 92.0);
}
