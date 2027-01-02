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

mod frame_controls;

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
    groups_and_ribbon();
    large_text_fits_the_header();
    scaffold();
    header();
}

fn groups_and_ribbon() {
    let beside = compile(
        r#"import { YGroup, YGroupRow } from "y_group.slint";
export component Probe inherits Window {
    HorizontalLayout {
        YGroup { YGroupRow { label: "Window"; interactive: false; value: "Silver"; } }
        YGroup { YGroupRow { label: "Accent"; value: "Change"; } }
    }
}"#,
    );
    let said: Vec<String> = beside.diagnostics().map(|d| d.to_string()).collect();
    assert!(!said.iter().any(|d| d.contains("binding loop")), "{}", said.join("\n"));
    let t = instance(
        r#"import { YGroup, YGroupRow } from "y_group.slint";
import { RibbonToolButton, RibbonTabButton, RibbonDropdown } from "y_ribbon.slint";
export component Probe inherits Window {
    width: 500px; height: 600px;
    in property <length> available: 460px;
    g := YGroup {
        width: root.available;
        YGroupRow { label: "Appearance"; description: "Use the colours from this picture for the whole desktop."; value: "Change"; }
        YGroupRow { divided: true; label: "Window"; interactive: false; value: "Silver"; }
    }
    HorizontalLayout {
        y: g.height;
        RibbonToolButton { label: "H1"; }
        tab := RibbonTabButton { label: "Design"; is-active: true; }
        RibbonDropdown { label: "Theme"; value: "Silver"; }
    }
    out property <length> group-height: g.height;
    out property <bool> selected: tab.chosen;
}"#,
        "Probe",
    );
    assert!(flag(&t, "selected"));
    let wide = num(&t, "group-height");
    assert!(wide >= 80.0);
    t.set_property("available", Value::Number(240.0)).unwrap();
    assert!(num(&t, "group-height") > wide);
}

#[test]
fn a_long_text_stays_inside_its_field() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { TextScale } from "theme.slint";
import { YInput } from "y_input.slint";
export { TextScale }
export component Probe inherits Window {
    width: 320px; height: 60px;
    in property <string> text: "short";
    forward-focus: field;
    field := YInput { x: 0px; y: 0px; width: 240px; value: root.text; }
    out property <length> text-room: field.text-room;
    out property <length> text-start: field.text-start;
}"#,
        "Probe",
    );
    for scale in [1.0, 1.5] {
        t.set_global_property("TextScale", "factor", Value::Number(scale)).unwrap();
        for text in ["short".to_string(), "blurry, watermark, signature, deformed hands. ".repeat(6)] {
            t.set_property("text", Value::String(text.into())).unwrap();
            // 240 less both edges, the gap and the clear button.
            assert_eq!(num(&t, "text-room"), 240.0 - 10.0 - 8.0 - 8.0 - 20.0, "at {scale}");
            assert!(num(&t, "text-start") <= 0.0);
        }
    }
}

fn large_text_fits_the_header() {
    let t = instance(
        r#"import { Theme, TextScale } from "theme.slint";
import { AppHeader } from "app_header.slint";
import { Icons } from "icon.slint";
import { YButton } from "y_button.slint";
import { YListItem } from "y_list_item.slint";
import { YStatusPill } from "y_status_pill.slint";
export { TextScale }
export component Probe inherits Window {
    title := Text { visible: false; text: "Agj"; font-size: Theme.fs-headline; font-weight: 600; }
    second := Text { visible: false; text: "Agj"; font-size: Theme.fs-micro; }
    out property <length> bar: Theme.h-app-header;
    out property <length> terminal-bar: Theme.h-app-header-terminal;
    out property <length> lines: title.preferred-height + 1px + second.preferred-height;
    header := AppHeader { visible: false; width: 1000px; title: "Downloads"; }
    button := YButton { visible: false; label: "Add URL"; icon-path: Icons.plus; size: 0; }
    item := YListItem { visible: false; two-line: true; }
    pill := YStatusPill { visible: false; text: "Running"; }
    body := Text { visible: false; text: "Agj"; font-size: Theme.fs-body; }
    caption := Text { visible: false; text: "Agj"; font-size: Theme.fs-caption; }
    out property <length> action-room: header.m-action-cost - Theme.sp-1 - button.preferred-width;
    out property <length> item-room: item.height - body.preferred-height - 2px - caption.preferred-height;
    out property <length> pill-room: pill.height - second.preferred-height;
}"#,
        "Probe",
    );
    assert_eq!(num(&t, "bar"), 48.0);
    assert_eq!(num(&t, "terminal-bar"), 44.0);
    for scale in [1.0, 1.25, 1.5] {
        t.set_global_property("TextScale", "factor", Value::Number(scale)).unwrap();
        for bar in ["bar", "terminal-bar"] {
            assert!(num(&t, "lines") <= num(&t, bar), "two lines do not fit the {bar} at {scale}");
        }
        for room in ["action-room", "item-room", "pill-room"] {
            assert!(num(&t, room) >= 0.0, "the words do not fit at {scale}: {room} {}", num(&t, room));
        }
    }
}

fn scaffold() {
    let t = instance(
        r#"import { AppScaffold } from "app_scaffold.slint";
export component Probe inherits Window {
    in property <length> w: 1000px;
    in property <bool> sw: true;
    in property <bool> sel: false;
    width: root.w; height: 600px;
    in-out property <bool> so: false;
    in-out property <bool> io: false;
    f := AppScaffold { width: root.w; height: 600px; sidebar-wanted: root.sw; has-selection: root.sel; selection-key: "k";
        sidebar-open <=> root.so; inspector-drawer-open <=> root.io; }
    out property <bool> sidebar-drawer: f.sidebar-drawer;
    out property <bool> inspector-drawer: f.inspector-drawer;
    out property <length> panel: f.sidebar-panel-width;
    out property <length> inspector-w: f.inspector-width;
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

    // The drawer states, at every width: a pane that does not fit beside the work is a drawer
    // when it is opened, of the width the scaffold gives it; one that fits is never a drawer.
    for sw in [true, false] {
        for sel in [true, false] {
            t.set_property("sw", Value::Bool(sw)).unwrap();
            t.set_property("sel", Value::Bool(sel)).unwrap();
            for l in 380..=2100 {
                t.set_property("w", Value::Number(l as f64)).unwrap();
                let want = plan(l as f32, sw, sel);
                let side = sidebar_width(l as f32);
                // Sidebar asked for.
                t.set_property("io", Value::Bool(false)).unwrap();
                t.set_property("so", Value::Bool(true)).unwrap();
                let ctx = format!("width {l}, sidebar wanted {sw}, selection {sel}");
                assert_eq!(flag(&t, "sidebar-drawer"), sw && !want.sidebar, "sidebar drawer, {ctx}");
                let panel = if want.sidebar { side } else if sw { side.min(l as f32 - 24.0) } else { 0.0 };
                assert_eq!(num(&t, "panel") as f32, panel, "sidebar panel width, {ctx}");
                // Inspector asked for.
                t.set_property("so", Value::Bool(false)).unwrap();
                t.set_property("io", Value::Bool(true)).unwrap();
                assert_eq!(flag(&t, "inspector-drawer"), sel && !want.inspector, "inspector drawer, {ctx}");
                let iw = if want.inspector { INSPECTOR } else if sel { INSPECTOR.min(l as f32 - 24.0) } else { 0.0 };
                assert_eq!(num(&t, "inspector-w") as f32, iw, "inspector width, {ctx}");
                t.set_property("io", Value::Bool(false)).unwrap();
            }
        }
    }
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
        &(r#"import { AppHeader, AppAction, RankProbe, BarRules } from "app_header.slint";
import { Icons } from "icon.slint";
export component Probe inherits Window {
    in property <length> w: 1000px;
    in property <length> side: 0px;
    in property <bool> route: false;
    in property <bool> live: false;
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
        presence-actor: "Pi";
        presence-verb: "reading";
        presence-session: root.live ? "s1" : "";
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
    // The inline actions, placed by the header's own rank and x (`inline-x`, which its draw reads).
    r0 := RankProbe { visible: false; actions: root.set1; index: 0; mine: root.set1[0]; l: root.w; kind: 0; }
    r1 := RankProbe { visible: false; actions: root.set1; index: 1; mine: root.set1[1]; l: root.w; kind: 0; }
    r2 := RankProbe { visible: false; actions: root.set1; index: 2; mine: root.set1[2]; l: root.w; kind: 0; }
    r3 := RankProbe { visible: false; actions: root.set1; index: 3; mine: root.set1[3]; l: root.w; kind: 0; }
    r4 := RankProbe { visible: false; actions: root.set1; index: 4; mine: root.set1[4]; l: root.w; kind: 0; }
    out property <bool> vis0: BarRules.eligible(root.set1[0], root.w) && r0.rank < h.m-inline;
    out property <bool> vis1: BarRules.eligible(root.set1[1], root.w) && r1.rank < h.m-inline;
    out property <bool> vis2: BarRules.eligible(root.set1[2], root.w) && r2.rank < h.m-inline;
    out property <bool> vis3: BarRules.eligible(root.set1[3], root.w) && r3.rank < h.m-inline;
    out property <bool> vis4: BarRules.eligible(root.set1[4], root.w) && r4.rank < h.m-inline;
    out property <length> x0: h.inline-x(r0.rank);
    out property <length> x1: h.inline-x(r1.rank);
    out property <length> x2: h.inline-x(r2.rank);
    out property <length> x3: h.inline-x(r3.rank);
    out property <length> x4: h.inline-x(r4.rank);
    out property <length> search-x: h.m-search-x;
    out property <length> search-y: h.m-search-y;
    out property <length> search-h: h.m-search-h;
    out property <length> search-w: h.m-search-w;
    out property <bool> search-compact: h.search-compact;
    out property <bool> search-shown: h.m-search-shown;
    out property <length> primary-x: h.m-primary-x;
    out property <length> primary-y: h.m-primary-y;
    out property <length> primary-h: h.m-primary-h;
    out property <length> primary-w: h.m-primary-w;
    out property <bool> primary-shown: h.m-primary-shown;
    out property <length> more-x: h.m-more-x;
    out property <length> more-y: h.m-more-y;
    out property <bool> more-shown: h.m-more-shown;
    out property <length> desk-w: h.m-desk-w;
    out property <length> controls-x: h.m-controls-x;
    out property <length> lead-end: h.m-lead-end;
    out property <int> inline: h.m-inline;
    out property <length> name-w: h.m-name-w;
    out property <length> presence-w: h.m-presence-w;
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
    let mut presence_seen = false;
    let mut desk_seen = false;
    let mut inline_ids_seen = 0usize;
    for variant in [0, 1] {
        let t = make(variant);
        for route in [false, true] {
            for live in [false, true] {
                for l in 380..=2000 {
                    // The sidebar both ways at every width, including under 620, where the scaffold
                    // would not keep it: the bar is asked for its seam all the same.
                    for side in [0.0, sidebar_width(l as f32) as f64] {
                        t.set_property("w", Value::Number(l as f64)).unwrap();
                        t.set_property("side", Value::Number(side)).unwrap();
                        t.set_property("route", Value::Bool(route)).unwrap();
                        t.set_property("live", Value::Bool(live)).unwrap();
                        t.set_property("variant", Value::Number(variant as f64)).unwrap();
                        let name_w = num(&t, "name-w") as f32;
                        let label_w = num(&t, "label-w") as f32;
                        let presence_w = num(&t, "presence-w") as f32;
                        assert_eq!(presence_w > 0.0, live, "the chip is measured exactly while a mind is live");
                        presence_seen |= live;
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
                        let desk_w = num(&t, "desk-w") as u32;
                        let want = layout(&Input {
                            l: l as f32,
                            trailing: if route { Trailing::Desk(desk_w) } else { Trailing::Controls3 },
                            sidebar: side as f32,
                            name_w,
                            has_search: true,
                            primary_label_w: Some(label_w),
                            secondaries,
                            leading: 1,
                            presence_w,
                            menu_extra: false,
                            mind_present: live,
                        });
                        let ctx = format!("variant {variant} route {route} live {live} width {l} sidebar {side}");
                        if route {
                            // The Desk button: 34 high, the measured word, 8 from the right edge.
                            let d = want.desk.expect("route has a Desk");
                            assert_eq!(num(&t, "controls-x") as f32, d.x, "desk x, {ctx}");
                            assert_eq!(num(&t, "desk-w") as f32, d.w, "desk w, {ctx}");
                            desk_seen = true;
                        } else {
                            assert_eq!(num(&t, "controls-x") as f32, l as f32 - 138.0, "{ctx}");
                        }
                        assert_eq!(flag(&t, "more-shown"), want.more.is_some(), "more shown, {ctx}");
                        assert_eq!(flag(&t, "search-shown"), want.search.is_some(), "search shown, {ctx}");
                        assert_eq!(flag(&t, "primary-shown"), want.primary.is_some(), "primary shown, {ctx}");
                        assert_eq!(num(&t, "inline") as usize, want.inline.len(), "inline count, {ctx} elig {} menu {} cap {} acts {} var {} lead-end {}", num(&t, "n-elig"), num(&t, "n-menu"), num(&t, "capacity"), num(&t, "acts"), num(&t, "var"), num(&t, "lead-end"));
                        assert_eq!(num(&t, "lead-end") as f32, want.lead_end, "lead end, {ctx}");
                        if let Some(m) = want.more {
                            assert_eq!(num(&t, "more-x") as f32, m.x, "more x, {ctx}");
                            assert_eq!(num(&t, "more-y") as f32, m.y, "more y, {ctx}");
                        }
                        if let Some(p) = want.primary {
                            assert_eq!(num(&t, "primary-x") as f32, p.x, "primary x, {ctx}");
                            assert_eq!(num(&t, "primary-w") as f32, p.w, "primary w, {ctx}");
                            assert_eq!(num(&t, "primary-y") as f32, p.y, "primary y, {ctx}");
                            assert_eq!(num(&t, "primary-h") as f32, p.h, "primary h, {ctx}");
                        }
                        if let Some(s) = want.search {
                            assert_eq!(flag(&t, "search-compact"), want.search_compact, "compact, {ctx}");
                            assert_eq!(num(&t, "search-x") as f32, s.x, "search x, {ctx}");
                            assert_eq!(num(&t, "search-w") as f32, s.w, "search w, {ctx}");
                            assert_eq!(num(&t, "search-y") as f32, s.y, "search y, {ctx}");
                            assert_eq!(num(&t, "search-h") as f32, s.h, "search h, {ctx}");
                        }
                        // The inline secondaries: which ids are on the bar, and where each one is.
                        if variant == 1 {
                            let mut got: Vec<(String, f32)> = Vec::new();
                            for (n, id) in ["a", "b", "v", "i", "m"].iter().enumerate() {
                                if flag(&t, &format!("vis{n}")) {
                                    got.push((id.to_string(), num(&t, &format!("x{n}")) as f32));
                                }
                            }
                            got.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
                            let mut exp: Vec<(String, f32)> = want.inline.iter().map(|(id, r)| (id.clone(), r.x)).collect();
                            exp.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
                            assert_eq!(got, exp, "inline ids and x, {ctx}");
                            inline_ids_seen += got.len();
                        }
                    }
                }
            }
        }
    }
    assert!(presence_seen && desk_seen && inline_ids_seen > 1000, "the sweep reached presence, route and inline ids");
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


// ── Drawers, by behaviour: real pointer and key events through the interpreter ──

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, SharedString};

fn press_key(t: &ComponentInstance, key: Key) {
    let text = SharedString::from(key);
    t.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    t.window().dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

fn click(t: &ComponentInstance, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    t.window().dispatch_event(WindowEvent::PointerMoved { position });
    t.window().dispatch_event(WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Left });
    t.window().dispatch_event(WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Left });
    slint::platform::update_timers_and_animations();
}

fn drawer_probe() -> ComponentInstance {
    let t = instance(
        r#"import { AppScaffold } from "app_scaffold.slint";
import { AppDrawer } from "app_drawer.slint";
export component Probe inherits Window {
    in property <length> w: 500px;
    in property <bool> sel: true;
    in-out property <int> work-clicks: 0;
    in-out property <int> lib-clicks: 0;
    in-out property <int> insp-clicks: 0;
    in-out property <int> closed: 0;
    width: root.w; height: 600px;
    f := AppScaffold { width: root.w; height: 600px; has-selection: root.sel; selection-key: "k";
        drawer-closed => { root.closed += 1; }
        work-a := FocusScope { x: 0px; y: 0px; width: 60px; height: 30px; }
        work-b := FocusScope { x: 100px; y: 0px; width: 60px; height: 30px; }
        work-hit := TouchArea { clicked => { root.work-clicks += 1; } }
    }
    lib := AppDrawer { x: 0px; y: 0px; width: f.sidebar-panel-width; height: 600px;
        modal: f.sidebar-drawer; close-requested => { f.close-drawers(); }
        lib-a := FocusScope { x: 0px; y: 40px; width: 60px; height: 30px; }
        lib-b := FocusScope { x: 0px; y: 80px; width: 60px; height: 30px; }
        lib-hit := TouchArea { x: 0px; y: 200px; width: 100px; height: 100px; clicked => { root.lib-clicks += 1; } }
    }
    if f.inspector-shown : insp := AppDrawer { x: f.inspector-x; y: f.inspector-body-y; width: f.inspector-width; height: 540px;
        modal: f.inspector-drawer; close-requested => { f.dismiss(); }
        insp-a := FocusScope { x: 0px; y: 10px; width: 60px; height: 30px; }
        insp-hit := TouchArea { x: 0px; y: 200px; width: 100px; height: 100px; clicked => { root.insp-clicks += 1; } }
    }
    public function open-lib() { f.open-sidebar(); }
    public function open-insp() { f.open-inspector(); }
    public function focus-work() { work-a.focus(); }
    out property <bool> sidebar-drawer: f.sidebar-drawer;
    out property <bool> inspector-drawer: f.inspector-drawer;
    out property <bool> inspector-available: f.inspector-available;
    out property <bool> sidebar-open: f.sidebar-open;
    out property <bool> work-focus: work-a.has-focus || work-b.has-focus;
    out property <bool> lib-focus: lib.holds-focus || lib-a.has-focus || lib-b.has-focus;
    out property <bool> lib-a-focus: lib-a.has-focus;
    out property <bool> lib-b-focus: lib-b.has-focus;
}"#,
        "Probe",
    );
    t.show().unwrap();
    t.window().set_size(slint::PhysicalSize::new(1400, 600));
    t
}

fn inum(t: &ComponentInstance, name: &str) -> i64 {
    num(t, name) as i64
}

/// A drawer is the scaffold's, so every app gets the same one: a click inside it reaches it, a click
/// on the scrim closes it and reaches nothing under it, Escape closes it, one drawer at a time, the
/// focus goes in, stays in on Tab, and comes back to the work.
#[test]
fn the_drawers_are_usable_exclusive_and_keep_the_focus() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = drawer_probe();
    let call = |name: &str| {
        t.invoke(name, &[]).unwrap();
        slint::platform::update_timers_and_animations();
    };
    // 500 wide: neither pane fits beside the work.
    call("open-lib");
    assert!(flag(&t, "sidebar-drawer"));
    // A click on the open drawer reaches the library, and the drawer stays open.
    click(&t, 40.0, 250.0);
    assert_eq!(inum(&t, "lib-clicks"), 1, "a click on the open library reaches it");
    assert!(flag(&t, "sidebar-drawer"), "a click inside the drawer does not close it");
    // A click on the scrim closes it and reaches nothing under it.
    click(&t, 450.0, 250.0);
    assert!(!flag(&t, "sidebar-drawer"), "a click on the scrim closes the drawer");
    assert_eq!(inum(&t, "work-clicks"), 0, "the scrim took the click: nothing under it was reached");
    assert_eq!(inum(&t, "closed"), 1);
    // Closed, the work is reachable again.
    click(&t, 450.0, 250.0);
    assert_eq!(inum(&t, "work-clicks"), 1);

    // One drawer at a time, either way round.
    call("open-lib");
    assert!(flag(&t, "sidebar-drawer") && !flag(&t, "inspector-drawer"));
    call("open-insp");
    assert!(flag(&t, "inspector-drawer"), "the inspector opens (Show details)");
    assert!(!flag(&t, "sidebar-drawer"), "opening the inspector closed the library");
    call("open-lib");
    assert!(flag(&t, "sidebar-drawer") && !flag(&t, "inspector-drawer"), "and the library closed the inspector");
    // The inspector drawer: a click inside reaches it; the scrim closes it.
    call("open-insp");
    click(&t, 500.0 - 292.0 + 40.0, 54.0 + 250.0);
    assert_eq!(inum(&t, "insp-clicks"), 1, "a click on the open inspector reaches it");
    assert!(flag(&t, "inspector-drawer"));
    click(&t, 20.0, 250.0);
    assert!(!flag(&t, "inspector-drawer"), "a click on the scrim closes the inspector");
    assert!(flag(&t, "inspector-available"), "closed, it is on offer in the bar again");

    // Focus: it goes into the drawer, Tab stays inside it, Escape closes it, focus returns to the work.
    call("focus-work");
    assert!(flag(&t, "work-focus"));
    call("open-lib");
    assert!(flag(&t, "lib-focus"), "the focus moved into the drawer");
    assert!(!flag(&t, "work-focus"));
    for _ in 0..12 {
        press_key(&t, Key::Tab);
        assert!(flag(&t, "lib-focus"), "Tab stayed inside the drawer");
        assert!(!flag(&t, "work-focus"), "the covered work was reached by Tab");
    }
    press_key(&t, Key::Tab);
    press_key(&t, Key::Tab);
    press_key(&t, Key::Tab);
    for _ in 0..12 {
        press_key(&t, Key::Backtab);
        assert!(flag(&t, "lib-focus"), "Shift+Tab stayed inside the drawer");
        assert!(!flag(&t, "work-focus"), "the covered work was reached by Shift+Tab");
    }
    press_key(&t, Key::Escape);
    assert!(!flag(&t, "sidebar-drawer"), "Escape from inside the drawer closed it, with no help from the app");
    assert!(!flag(&t, "lib-focus"), "the focus left the closed drawer");
    assert_eq!(inum(&t, "closed"), 3, "the app was told each drawer closed (scrim, scrim, Escape)");

    // Escape over the work (the focus never moved into the drawer) closes it from the scaffold's scope.
    call("focus-work");
    call("open-insp");
    assert!(flag(&t, "inspector-drawer"));
    call("focus-work");
    press_key(&t, Key::Escape);
    assert!(!flag(&t, "inspector-drawer"), "Escape from the work closes the drawer from the scaffold");
}

/// A drawer that stops being one is closed: widen the window until the library fits beside the
/// work, narrow it again, and it does not reopen by itself.
#[test]
fn a_drawer_does_not_reopen_by_itself_after_a_resize() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = drawer_probe();
    t.set_property("sel", Value::Bool(false)).unwrap();
    t.invoke("open-lib", &[]).unwrap();
    slint::platform::update_timers_and_animations();
    assert!(flag(&t, "sidebar-drawer"));
    t.set_property("w", Value::Number(1200.0)).unwrap();
    slint::platform::update_timers_and_animations();
    assert!(!flag(&t, "sidebar-drawer"), "beside the work it is not a drawer");
    t.set_property("w", Value::Number(500.0)).unwrap();
    slint::platform::update_timers_and_animations();
    assert!(!flag(&t, "sidebar-drawer"), "narrow again: it stays closed");
    assert!(!flag(&t, "sidebar-open"), "the open flag was cleared when the sidebar became persistent");
}

/// Exercise the components the shell actually draws. The status row can move as
/// fonts and spacing change, so look up the right edge instead of pinning its y.
#[test]
fn both_agents_pages_deliver_the_personal_press_only_with_an_offer() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    for page in ["AgentsScreen", "AgentSession"] {
        let src = format!(r#"
            import {{ AgentsState, {page} }} from "../../yantrik-ui-slint/ui/agents.slint";
            export {{ AgentsState }}
            export component Probe inherits Window {{
                {page} {{ width: parent.width; height: parent.height; }}
            }}"#);
        let t = instance(&src, "Probe");
        let set = |key: &str, value: Value| t.set_global_property("AgentsState", key, value).unwrap();
        let Value::Struct(mut header) = t.get_global_property("AgentsState", "header").unwrap() else { panic!() };
        header.set_field("status".into(), Value::String("Pi stopped before it started any action.".into()));
        set("header", Value::Struct(header));
        set("detail-open", Value::Bool(true));
        set("has-agent", Value::Bool(true));
        let presses = Rc::new(std::cell::Cell::new(0));
        let count = presses.clone();
        t.set_global_callback("AgentsState", "retry-turn", move |args| {
            let expected = if count.get() == 0 { "43:1" } else { "shorten:sample" };
            assert_eq!(args[0], Value::String(expected.into()));
            count.set(count.get() + 1);
            Value::Void
        }).unwrap();
        t.show().unwrap();
        t.window().set_size(slint::PhysicalSize::new(1000, 680));
        set("retry-key", Value::String("43:1".into()));
        slint::platform::update_timers_and_animations();
        let hit = (1..=20).rev().map(|n| n as f32 * 14.0).find(|y| {
            click(&t, 944.0, *y);
            presses.get() != 0
        }).unwrap_or_else(|| panic!("no Try again press on {page}"));
        assert_eq!(presses.get(), 1);
        set("retry-key", Value::String("".into()));
        slint::platform::update_timers_and_animations();
        click(&t, 944.0, hit);
        assert_eq!(presses.get(), 1, "{page} still offers a retry without a key");
        set("retry-label", Value::String("Shorten and retry".into()));
        set("retry-key", Value::String("shorten:sample".into()));
        slint::platform::update_timers_and_animations();
        click(&t, 944.0, hit);
        assert_eq!(presses.get(), 2, "{page} must deliver the shortening press");
        set("retry-key", Value::String("".into()));
        slint::platform::update_timers_and_animations();
        click(&t, 944.0, hit);
        assert_eq!(presses.get(), 2, "{page} kept a withdrawn shortening offer");
        t.hide().unwrap();
    }
}

// ── The pointer-only switch (#1864), by behaviour: real pointer and key events ──

fn switch_probe(pointer_only: bool) -> ComponentInstance {
    let t = instance(
        &format!(
            r#"import {{ YSwitch }} from "y_switch.slint";
export component Probe inherits Window {{
    width: 300px; height: 100px;
    in-out property <int> toggles: 0;
    YSwitch {{ x: 0px; y: 0px; label: "A"; pointer-only: {pointer_only}; toggled => {{ root.toggles += 1; }} }}
}}"#
        ),
        "Probe",
    );
    t.show().unwrap();
    t.window().set_size(slint::PhysicalSize::new(300, 100));
    t
}

fn toggles(t: &ComponentInstance) -> i64 {
    match t.get_property("toggles").unwrap() {
        Value::Number(n) => n as i64,
        other => panic!("toggles is {other:?}"),
    }
}

/// A click flips a pointer-only switch; Tab, Space and Enter do not (it takes no focus). The same probe without
/// `pointer-only` answers the keys, so the test would see them.
#[test]
fn a_pointer_only_switch_answers_a_click_and_not_the_keys() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let keyed = switch_probe(false);
    press_key(&keyed, Key::Tab);
    press_key(&keyed, Key::Return);
    assert_eq!(toggles(&keyed), 1, "the control: an ordinary switch answers Tab, Enter");
    let only = switch_probe(true);
    for key in [Key::Tab, Key::Return] {
        press_key(&only, key);
    }
    for text in [" ", "\n"] {
        only.window().dispatch_event(WindowEvent::KeyPressed { text: SharedString::from(text) });
        only.window().dispatch_event(WindowEvent::KeyReleased { text: SharedString::from(text) });
    }
    assert_eq!(toggles(&only), 0, "no key presses a pointer-only switch");
    click(&only, 10.0, 5.0);
    assert_eq!(toggles(&only), 1, "the pointer does");
}

/// The real Settings file compiles with the row's global, its struct and its three callbacks.
#[test]
fn the_initiative_settings_file_compiles_with_the_mail_sense_row() {
    let src = r#"import { InitiativeSettings, InitiativeState } from "../../yantrik-ui-slint/ui/components/initiative_settings.slint";
export component Probe inherits Window { width: 800px; height: 900px; InitiativeSettings { } }"#;
    let result = compile(src);
    let errors: Vec<String> = result.diagnostics().filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error).map(|d| d.to_string()).collect();
    assert!(errors.is_empty(), "does not compile:\n  {}", errors.join("\n  "));
}

/// A slide at any size is the page at 960 by 540, made larger or smaller: what fits is decided on the
/// page, and no text on it is under 18 of its pixels.
#[test]
fn slide_page_scales_the_same_fitted_text_in_every_view() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { SlidePage, SlidePoint } from "../../yantrik-ui-slint/ui/components/slide_page.slint";
export component Probe inherits Window {
    width: 960px; height: 540px;
    in property <length> page-width: 960px;
    in property <string> content: "A short line";
    in property <string> line: root.content;
    in property <int> lines: 1;
    in property <int> kind: 1;
    property <[SlidePoint]> none: [];
    property <[SlidePoint]> one: [{ head: "Head", text: root.line }];
    property <[SlidePoint]> many: [
        { text: root.line }, { text: root.line }, { text: root.line }, { head: "Head", text: root.line }, { text: root.line },
        { text: root.line }, { text: root.line }, { text: root.line }, { text: root.line }, { text: root.line },
    ];
    page := SlidePage {
        width: root.page-width;
        kind: root.kind;
        title: "The title";
        body: root.content;
        points: root.lines == 0 ? root.none : root.lines == 1 ? root.one : root.many;
        split: root.lines / 2;
    }
    out property <length> h: page.height;
    out property <length> title-size: page.title-size;
    out property <length> body-size: page.body-size;
    out property <bool> too-full: page.too-full;
}"#,
        "Probe",
    );
    assert_eq!((num(&t, "body-size"), num(&t, "title-size")), (30.0, 58.0));
    assert!(!flag(&t, "too-full"));
    // The lines are a list, and a window makes its lists when something happens to it.
    let made = || t.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1.0, 1.0) });
    // More to say: the lines are made smaller and the title moves up, and it fits.
    t.set_property("lines", Value::Number(10.0)).unwrap();
    made();
    assert!(num(&t, "body-size") < 30.0 && num(&t, "title-size") < 58.0);
    assert!(!flag(&t, "too-full"));
    // Far too much: every layout says so, at every size, and stops at 18.
    t.set_property("content", Value::String("More text than any slide can hold. ".repeat(60).into())).unwrap();
    for lines in [0.0, 10.0] {
        t.set_property("lines", Value::Number(lines)).unwrap();
        for layout in 0..6 {
            t.set_property("kind", Value::Number(layout as f64)).unwrap();
            made();
            for w in [960.0, 152.0, 1440.0] {
                t.set_property("page-width", Value::Number(w)).unwrap();
                assert!((num(&t, "h") - w * 9.0 / 16.0).abs() < 0.01);
                assert!(flag(&t, "too-full"), "layout {layout} at {w}");
                assert!((num(&t, "body-size") - 18.0 * w / 960.0).abs() < 0.01, "layout {layout} at {w}: {}", num(&t, "body-size"));
            }
        }
    }
}

#[test]
fn the_presented_slide_ends_above_the_speakers_notes() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    let t = instance(
        r#"import { PresentationScreen } from "../../yantrik-ui-slint/ui/presentation.slint";
export component Probe inherits Window {
    width: 960px; height: 540px;
    in property <length> w: 960px;
    in property <length> h: 540px;
    in-out property <bool> panel <=> screen.speaker-panel;
    screen := PresentationScreen { width: root.w; height: root.h; is-presenting: true; }
    out property <length> gap: screen.present-gap;
    out property <length> slide: screen.presented-width;
}"#,
        "Probe",
    );
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (996.0, 572.0), (640.0, 900.0)] {
        t.set_property("w", Value::Number(w)).unwrap();
        t.set_property("h", Value::Number(h)).unwrap();
        t.set_property("panel", Value::Bool(true)).unwrap();
        assert!(num(&t, "gap") >= 0.0, "the notes cover the slide in a window of {w} by {h}");
        let with_panel = num(&t, "slide");
        // Alone, the slide is as large as the screen allows.
        t.set_property("panel", Value::Bool(false)).unwrap();
        assert!((num(&t, "slide") - w.min(h * 16.0 / 9.0)).abs() <= 1.0, "the slide alone in {w} by {h}: {}", num(&t, "slide"));
        assert!(num(&t, "gap") >= 0.0 && with_panel <= num(&t, "slide"));
    }
}
