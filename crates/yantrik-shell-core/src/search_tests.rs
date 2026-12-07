use super::*;
use crate::apps::builtin_apps;

fn app(name: &str, id: &str, exec: &str, categories: &str, comment: &str) -> DesktopEntry {
    DesktopEntry {
        name: name.into(),
        app_id: id.into(),
        exec: exec.into(),
        categories: categories.into(),
        comment: comment.into(),
        ..Default::default()
    }
}

/// The catalogue the test VM showed: this OS's own screens and apps, and the neighbours whose
/// descriptions mention the same words, in the order the grid kept them (by name).
fn catalogue() -> Vec<DesktopEntry> {
    let mut v = vec![
        app("Browser", "chromium", "/usr/bin/chromium", "Network;WebBrowser;", "Browse the web and your network"),
        app("Downloads", "yantrik-download-manager", "/opt/yantrik/bin/downloads", "Network;", "Files from the network"),
        app("Email", "yantrik-email", "/opt/yantrik/bin/email", "Network;Email;", "Mail over the network"),
        app("Htop", "htop", "htop", "System;Monitor;", "Show system processes"),
        app("Images", "yantrik-image-viewer", "/opt/yantrik/bin/images", "Graphics;Viewer;", "View pictures and images"),
        app("Network", "yantrik-network-manager", "/opt/yantrik/bin/network", "Network;Settings;", "Wi-Fi and wired connections"),
        app("Print Settings", "system-config-printer", "system-config-printer", "Settings;HardwareSettings;", "Configure printers"),
        app("System Monitor", "yantrik-system-monitor", "/opt/yantrik/bin/sysmonitor", "System;Monitor;", "CPU, memory and disks"),
    ];
    v.extend(builtin_apps());
    v.sort_by_key(|e| e.name.to_lowercase());
    v
}

#[test]
fn a_name_typed_in_full_opens_the_app_of_that_name() {
    let all = catalogue();
    for (typed, wanted) in [
        ("settings", "Settings"),
        ("network", "Network"),
        ("system", "System"),
        ("system monitor", "System Monitor"),
        ("problems", "Problems"),
        ("about", "About"),
        ("files", "Files"),
        ("images", "Images"),
        ("packages", "Software"),
        ("software", "Software"),
    ] {
        let found = ranked(typed, &all);
        assert_eq!(found.first().map(|e| e.name.as_str()), Some(wanted), "{typed}: {:?}", found.iter().map(|e| &e.name).collect::<Vec<_>>());
    }
}

#[test]
fn a_name_prefix_beats_a_word_of_a_name_beats_an_id_beats_a_description() {
    let all = vec![
        app("Describes it", "zzz", "zzz", "Utility;", "mentions monitor here"),
        app("Other", "monitor-tool", "zzz", "Utility;", ""),
        app("Big Monitor", "bigm", "bigm", "Utility;", ""),
        app("Monitors", "mons", "mons", "Utility;", ""),
        app("Monitor", "mon", "mon", "Utility;", ""),
    ];
    let order: Vec<&str> = ranked("monitor", &all).iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, ["Monitor", "Monitors", "Big Monitor", "Other", "Describes it"]);
}

#[test]
fn every_word_must_be_found_and_case_is_ignored() {
    assert!(score_fields("TERM src", "Terminal", "terminal", "", "", "~/src").is_some());
    assert!(score_fields("term docs", "Terminal", "terminal", "", "", "~/src").is_none());
    assert_eq!(score_fields("  ", "Files", "files", "", "", ""), Some(0));
}

#[test]
fn equal_scores_keep_the_catalogue_order_and_an_empty_query_keeps_it_whole() {
    let all = vec![app("B one", "b", "b", "", ""), app("A one", "a", "a", "", "")];
    let names = |q: &str| ranked(q, &all).iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("one"), ["B one", "A one"]);
    assert_eq!(names(""), ["B one", "A one"]);
}

#[test]
fn the_lens_gets_the_best_few() {
    let all: Vec<DesktopEntry> = (0..10).map(|i| app(&format!("App {i}"), "x", "x", "", "")).collect();
    assert_eq!(search("app", &all).len(), 6);
    assert_eq!(ranked("app", &all).len(), 10);
}
