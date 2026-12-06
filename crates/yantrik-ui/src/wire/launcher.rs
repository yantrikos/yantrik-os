//! The launcher's search, and its Running section.
//!
//! One typed query filters both sections of the launcher: the apps that are running (the dock's
//! own rows, so the launcher, the dock and `describe shell` cannot disagree about what is open)
//! and everything installed. The filter is here, pure, so the two sections cannot match
//! differently, and so it is tested without a screen. The filter is `yantrik_shell_core::search`,
//! the one scorer, which also orders what it keeps: the best match comes first, and Enter opens it.
//!
//! Running comes from `dock-buttons`, which is built from the person's window list: an app a mind
//! opened is not in that list (`windows::shell_windows`), so it is never offered here either.

use std::cell::RefCell;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use yantrik_shell_core::search::score_fields;

use crate::{App, DockButton, LauncherAsk};

thread_local! {
    /// What the person has typed. Kept here, not read back from the field, because the dock's
    /// refresh (every few seconds while windows come and go) has to re-apply it to Running.
    static QUERY: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Send what was typed to the assistant, as typing it into the ask field does: open the chat and
/// submit the words there.
pub fn wire_ask(ui: &App) {
    let weak = ui.as_weak();
    ui.global::<LauncherAsk>().on_ask(move |words| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_app_grid_open(false);
        ui.set_lens_open(true);
        ui.invoke_open_lens();
        ui.invoke_lens_submit(words);
    });
}

pub fn query() -> String {
    QUERY.with(|q| q.borrow().clone())
}

/// A new query: remember it and redraw Running. (All apps is filtered by `app_grid`.)
pub fn set_query(ui: &App, query: &str) {
    QUERY.with(|q| *q.borrow_mut() = query.to_string());
    ui.set_grid_query(query.into());
    refresh_running(ui);
}

/// Put the running apps that match the query into the launcher.
///
/// Called when the launcher opens, when the query changes, and from the dock's refresh, so an app
/// that opens or closes while the launcher is up appears or goes without a keypress.
pub fn refresh_running(ui: &App) {
    let query = query();
    let mut rows: Vec<(u32, DockButton)> = ui
        .get_dock_buttons()
        .iter()
        .filter(|b| b.running)
        .filter_map(|b| Some((score_fields(&query, &b.label, &b.app_id, "", "", &b.title)?, b)))
        .collect();
    // Stable: windows the query ranks alike stay in the dock's order.
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let rows: Vec<DockButton> = rows.into_iter().map(|(_, b)| b).collect();
    if let Some(model) = crate::models::update(ui.get_grid_running(), rows, |b| b.app_id.clone()) {
        ui.set_grid_running(model);
    }
}

/// Empty the query and the Running section, for a launcher that has just opened. The name the
/// "nothing matches" offer asks is read now, so it is the one the ask field wears.
pub fn reset(ui: &App) {
    ui.global::<LauncherAsk>().set_name(ui.get_assistant_display_name());
    QUERY.with(|q| q.borrow_mut().clear());
    ui.set_grid_query("".into());
    ui.set_grid_running(ModelRc::new(VecModel::default()));
    refresh_running(ui);
}

/// The `launcher` field of `describe shell`: whether it is open, what is typed, and what the
/// person would see — the running apps with their window counts, and how many apps match.
pub fn for_describe(ui: &App) -> serde_json::Value {
    let mind = crate::control_files_mind::a_mind_is_calling();
    let running: Vec<serde_json::Value> = ui
        .get_grid_running()
        .iter()
        .map(|b| running_row(&b.app_id, &b.label, b.windows, mind))
        .collect();
    describe_value(ui.get_app_grid_open(), &ui.get_grid_query(), running, ui.get_grid_apps().row_count())
}

/// One running app as `describe shell` lists it. An app with no name of its own is labelled by its
/// window's title, which can name a secret: for a `mind` that label, and an app id taken from it,
/// are the dock's (`control_window_titles::dock_label`), and `label_hidden` says so (#1247, gate 12).
fn running_row(app_id: &str, label: &str, windows: i32, mind: bool) -> serde_json::Value {
    let (app, shown, label_hidden) = crate::control_window_titles::dock_label(label, app_id, mind);
    serde_json::json!({ "app": app, "label": shown, "label_hidden": label_hidden, "windows": windows })
}

/// The same, from plain data so its shape is tested without a screen.
pub fn describe_value(open: bool, query: &str, running: Vec<serde_json::Value>, apps_shown: usize) -> serde_json::Value {
    serde_json::json!({
        "open": open,
        "query": query,
        "running": running,
        "apps_shown": apps_shown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window ranks by the same scorer as an app: the one named by the query before the one
    /// whose title merely mentions it.
    #[test]
    fn a_running_window_is_ranked_like_an_app() {
        let named = score_fields("term", "Terminal", "terminal", "", "", "~/src").unwrap();
        let mentions = score_fields("term", "Notes", "notes", "", "", "terminal log").unwrap();
        assert!(named > mentions);
        assert!(score_fields("term docs", "Terminal", "terminal", "", "", "~/src").is_none());
    }

    /// `describe shell` → `launcher` is read by minds; its keys are a contract.
    #[test]
    fn describe_launcher_has_open_query_running_and_apps_shown() {
        let v = describe_value(true, "te", vec![serde_json::json!({"app": "terminal", "label": "Terminal", "windows": 2})], 3);
        assert_eq!(v["open"], true);
        assert_eq!(v["query"], "te");
        assert_eq!(v["running"][0]["windows"], 2);
        assert_eq!(v["apps_shown"], 3);
    }

    /// Gate 12: the launcher's running list carried a secret's name in a window title that a mind could
    /// read, though every other surface hid it. The person's own view is whole.
    #[test]
    fn a_running_apps_label_that_names_a_secret_is_hidden_from_a_mind_only() {
        for (app, label) in [("gedit", "tokens.json (~/backup) - gedit"), ("tokens.json", "tokens.json - test"), ("window", "Local State - test")] {
            let seen = running_row(app, label, 1, true);
            assert_eq!(seen["label_hidden"], true, "{label}");
            assert!(!seen.to_string().contains("tokens") && !seen.to_string().contains("Local State"), "{label}: {seen}");
            let own = running_row(app, label, 1, false);
            assert_eq!((own["label"].as_str(), own["app"].as_str(), own["label_hidden"].clone()), (Some(label), Some(app), serde_json::json!(false)), "{label}");
        }
        let plain = running_row("terminal", "Terminal", 2, true);
        assert_eq!((plain["label"].as_str(), plain["windows"].clone(), plain["label_hidden"].clone()), (Some("Terminal"), serde_json::json!(2), serde_json::json!(false)));
    }

    /// A mind's apps stay off the person's launcher. Running is read from the dock's rows, and
    /// the dock's rows from the person's window list, which drops what a mind opened
    /// (`a_minds_apps_stay_off_the_dock` in dock_bar.rs holds that half). This holds the other:
    /// the launcher takes nothing from anywhere else.
    #[test]
    fn running_comes_only_from_the_docks_rows() {
        let src = include_str!("launcher.rs");
        let f = &src[src.find("pub fn refresh_running").unwrap()..src.find("/// Empty the query").unwrap()];
        assert!(f.contains("get_dock_buttons()"), "Running is built from the dock's rows:\n{f}");
        assert!(f.contains("score_fields"), "Running is ranked by the one scorer:\n{f}");
        for forbidden in ["mind_view", "launched", "app_pids", "window_list"] {
            assert!(!f.contains(forbidden), "Running must not read `{forbidden}` itself:\n{f}");
        }
    }

    /// The dock's refresh has to keep Running current while the launcher is open.
    #[test]
    fn the_docks_refresh_updates_the_launchers_running_section() {
        let src = include_str!("dock_bar.rs");
        let f = &src[src.find("pub fn publish").unwrap()..src.find("pub fn for_describe").unwrap()];
        assert!(f.contains("launcher::refresh_running"), "dock_bar::publish refreshes the launcher's Running section:\n{f}");
    }
}
