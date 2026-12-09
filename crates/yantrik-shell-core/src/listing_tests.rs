use super::*;
use crate::apps::{builtin_apps, DesktopEntry};

fn grid(entries: &[DesktopEntry]) -> Vec<&str> {
    entries
        .iter()
        .filter(|e| !e.unlisted)
        .map(|e| e.app_id.as_str())
        .collect()
}

#[test]
fn the_grid_shows_no_screen_of_the_desktop() {
    let entries = builtin_apps();
    let shown = grid(&entries);
    for id in [
        "about",
        "bond",
        "personality",
        "permissions",
        "recipes",
        "notifications",
        "devices",
        "packages",
        "memory",
        "system",
        "agents",
    ] {
        assert!(!shown.contains(&id), "{id} must not be in the grid");
    }
    assert!(shown.contains(&"files") && shown.contains(&"settings"));
}

#[test]
fn search_still_finds_unlisted_entries() {
    let entries = builtin_apps();
    let found = crate::apps::search("about", &entries);
    assert!(found.iter().any(|e| e.app_id == "about" && e.unlisted));
}

#[test]
fn system_tools_from_desktop_files_are_unlisted() {
    let mut v = vec![
        DesktopEntry {
            app_id: "htop".into(),
            name: "Htop".into(),
            ..Default::default()
        },
        DesktopEntry {
            app_id: "system-config-printer".into(),
            name: "Print Settings".into(),
            ..Default::default()
        },
        DesktopEntry {
            app_id: "gimp".into(),
            name: "GIMP".into(),
            ..Default::default()
        },
    ];
    mark_unlisted(&mut v);
    assert_eq!(grid(&v), ["gimp"]);
}

#[test]
fn the_agent_facing_list_keeps_every_builtin() {
    // `builtin_apps()` is what `describe shell` reads; marking never removes an entry.
    let ids: Vec<String> = builtin_apps().into_iter().map(|e| e.app_id).collect();
    for id in [
        "files",
        "bond",
        "personality",
        "memory",
        "notifications",
        "system",
        "settings",
        "about",
        "packages",
        "devices",
        "permissions",
        "agents",
        "recipes",
        "skills",
    ] {
        assert!(
            ids.iter().any(|i| i == id),
            "{id} must still be listed for agents"
        );
    }
}

#[test]
fn the_browser_is_called_browser() {
    let e = DesktopEntry {
        app_id: "chromium".into(),
        name: "Chromium Web Browser".into(),
        categories: "Network;WebBrowser;".into(),
        ..Default::default()
    };
    assert_eq!(grid_name(&e), "Browser");
    let other = DesktopEntry {
        name: "GIMP".into(),
        ..Default::default()
    };
    assert_eq!(grid_name(&other), "GIMP");
}
