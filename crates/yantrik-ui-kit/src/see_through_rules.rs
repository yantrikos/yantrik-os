//! Why text in a see-through window is always over the ground or over something more opaque
//! (#1660): three rules, each read from the sources, each failing when it is broken. As far as a
//! static read can tell (`slint_source`); the pixels are the preview scenes' and the test VM's.
//!
//! 1. Only the window's ground takes its alpha from the see-through level.
//! 2. Everything an app draws is inside the content that sits over that ground: no app sets the
//!    window's own `background`.
//! 3. What floats (popups, menus, tooltips, dialogs) is drawn on opaque surface tokens.
//!
//! Given all three, text on a `transparent` child is text on the ground, which the framework's
//! `an_unbacked_apps_lowest_setting_is_where_its_ground_alone_holds_the_contrast` holds at 4.5:1
//! at 80% over white (and an app that backs its text, the Terminal, at its own lowest).

use std::path::{Path, PathBuf};

use crate::slint_source::{blocks, names, own_text, strip, values};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn slint_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            slint_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "slint") {
            out.push(p);
        }
    }
}

/// Every `.slint` of the kit and of the apps, as (repo-relative path, stripped source).
fn sources() -> Vec<(String, String)> {
    let root = repo();
    let mut files = Vec::new();
    slint_files(&root.join("crates/yantrik-ui-kit/slint"), &mut files);
    if let Ok(apps) = std::fs::read_dir(root.join("apps")) {
        for app in apps.flatten() {
            slint_files(&app.path().join("ui"), &mut files);
        }
    }
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
            Some((rel, strip(&std::fs::read_to_string(&p).ok()?)))
        })
        .collect()
}

/// The files that mention the see-through level, and what each is allowed to do with it.
const READERS: &[(&str, &str)] = &[
    ("crates/yantrik-ui-kit/slint/window_chrome.slint", "defines it"),
    ("crates/yantrik-ui-kit/slint/app_window.slint", "the ground: the one rectangle drawn at the level"),
    ("crates/yantrik-ui-kit/slint/app_header.slint", "the menu's slider: the step, the readout and the note, never the alpha"),
    ("apps/terminal/ui/app.slint", "hands the level to the workbench, which drops its own opaque ground at the level (its text is backed in Rust)"),
];

#[test]
fn only_the_windows_ground_takes_its_alpha_from_the_level() {
    let mut found: Vec<String> = Vec::new();
    for (path, src) in sources() {
        if src.contains("see-through") {
            found.push(path.clone());
        }
        // The alpha: only the ground may be drawn at the level.
        let flat = src.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.contains("with-alpha(max(0.0, root.see-through))") {
            assert_eq!(path, "crates/yantrik-ui-kit/slint/app_window.slint", "{path} draws something at the see-through level");
        }
        if path != "crates/yantrik-ui-kit/slint/app_window.slint" {
            assert!(!flat.contains("WindowChrome.see-through;") && !flat.contains("WindowChrome.see-through <") && !flat.contains("WindowChrome.see-through)"), "{path} reads the level itself");
        }
    }
    let mut allowed: Vec<&str> = READERS.iter().map(|(p, _)| *p).collect();
    allowed.sort();
    assert_eq!(found.iter().map(String::as_str).collect::<Vec<_>>(), allowed, "who mentions the see-through level: {found:?}");
    eprintln!("see-through readers (kit and apps/*/ui): {READERS:#?}");
}

#[test]
fn no_app_sets_the_windows_own_background_so_everything_is_over_the_ground() {
    let mut apps = Vec::new();
    let mut not_framework = Vec::new();
    let mut offenders: Vec<String> = Vec::new();
    for (path, src) in sources().into_iter().filter(|(p, _)| p.starts_with("apps/")) {
        let all = blocks(&src);
        let mut any = false;
        for (at, _) in src.match_indices("inherits AppWindow") {
            any = true;
            let Some(block) = all.iter().find(|b| b.open > at).copied() else { continue };
            let own = own_text(&src, block, &all);
            let bg = values(&own, "background");
            if !bg.is_empty() {
                offenders.push(format!("{path}: {bg:?}"));
            }
            apps.push(path.clone());
        }
        let _ = any;
    }
    // Which apps the rule covers (an app not here has no AppWindow of its own to check).
    for (path, src) in sources().into_iter().filter(|(p, _)| p.starts_with("apps/") && p.ends_with("/app.slint")) {
        if !src.contains("inherits AppWindow") {
            not_framework.push(path);
        }
    }
    eprintln!("windows checked ({}): {apps:?}\nroot app.slint without an AppWindow: {not_framework:?}", apps.len());
    assert!(!apps.is_empty(), "the test found no app windows: it checks nothing");
    assert!(offenders.is_empty(), "windows that set their own `background`: {offenders:#?}");
}

/// Backgrounds a floating surface may be drawn on: opaque in both themes.
const OPAQUE: &[&str] = &["Theme.bg-elevated", "Theme.bg-card", "Theme.panel-solid", "Theme.bg-surface", "Theme.bg-deep", "Theme.osd-bg"];

fn opaque(value: &str) -> bool {
    OPAQUE.iter().any(|t| names(value, t)) && !value.contains("transparent") && !value.contains("ground")
}

#[test]
fn what_floats_is_drawn_on_opaque_surface_tokens() {
    let srcs: Vec<(String, String)> = sources().into_iter().filter(|(p, _)| p.starts_with("crates/")).collect();
    let mut checked = Vec::new();
    // 1. Every PopupWindow holds a surface whose background is opaque, directly or through `Menu`.
    for (path, src) in &srcs {
        let all = blocks(src);
        for (at, _) in src.match_indices("PopupWindow {") {
            let open = at + "PopupWindow ".len();
            let block = all.iter().find(|b| b.open == open).copied().expect("the popup's block");
            let inner = &src[block.open..=block.close];
            let backgrounds: Vec<String> = values(inner, "background");
            let through_menu = inner.contains("Menu {");
            assert!(
                backgrounds.iter().any(|b| opaque(b)) || through_menu,
                "{path}: a PopupWindow with no opaque surface: {backgrounds:?}"
            );
            checked.push(format!("{path}: PopupWindow"));
        }
        // `Menu` itself.
        if let Some(at) = src.find("component Menu inherits Rectangle") {
            let block = all.iter().find(|b| b.open > at).copied().unwrap();
            let own = own_text(src, block, &all);
            let bg = values(&own, "background");
            assert!(bg.len() == 1 && opaque(&bg[0]), "{path}: Menu is drawn on {bg:?}");
            checked.push(format!("{path}: Menu"));
        }
    }
    // 2. The components that float.
    for (file, token_ok) in [
        ("y_tooltip.slint", "the tooltip"),
        ("y_dialog.slint", "the dialog's card"),
        ("y_popover.slint", "the popover"),
        ("y_context_menu.slint", "the context menu"),
    ] {
        let (path, src) = srcs.iter().find(|(p, _)| p.ends_with(file)).unwrap_or_else(|| panic!("{file} is gone"));
        let bgs = values(src, "background");
        assert!(bgs.iter().any(|b| opaque(b)), "{path} ({token_ok}) has no opaque background: {bgs:?}");
        checked.push(format!("{path}: {token_ok}"));
    }
    eprintln!("floating surfaces checked: {checked:#?}");
    assert!(checked.len() >= 8);
}
