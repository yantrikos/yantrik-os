//! What the Mind reads: the one line it reads first, and the state behind it.
//!
//! The summary used to be only the working directory, the one thing about a terminal that a mind
//! can already get from `cd`: it did not say whether the shell was alive, whether a command was
//! running in it, or how many tabs there were to choose from. Where the shell is and what runs in
//! it are the last probe's (`probe.rs`), at most a tenth of a second behind while a job runs.
//!
//! Private mode keeps none of these keys (`tests/private_mode.rs`): the framework answers with
//! the neutral view, because a screen can hold anything the person typed or was shown.

use yantrik_app::control::View;
use yantrik_app::for_mind::shown;

use crate::model::Model;
use crate::{layout, view_panes};

/// The keys the Terminal answers to, as the keyboard help and `describe` list them.
pub const KEYS: &[(&str, &str)] = &[
    ("Ctrl+Shift+T", "new tab"),
    ("Ctrl+Shift+W", "close the pane (the tab, if it is the only one)"),
    ("Ctrl+Shift+D", "add a pane after this one (the six layouts decide where it lands)"),
    ("Ctrl+Shift+E", "add a pane after this pane's row or column (the six layouts decide where it lands)"),
    ("Alt+Left/Right/Up/Down", "move to the pane in that direction"),
    ("Ctrl+Shift+Enter", "zoom the focused pane to the whole window, and back"),
    ("Ctrl+Shift+=", "make every pane the same size (larger text, with one pane)"),
    ("Ctrl+Shift+F", "find in the focused pane"),
    ("Ctrl+PageUp/PageDown", "previous or next tab"),
];

/// Each tab: its layout, which pane has the keyboard, and what is in each pane. Another Mind's
/// pane says whose it is and nothing of where it is or what runs in it.
fn layouts(m: &Model) -> Vec<serde_json::Value> {
    let reader = crate::owner::of_caller();
    let hide = |text: String| shown(m.masked_from(crate::owner::of_caller()), &text).into_owned();
    m.groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let panes: Vec<_> = m
                .panes_of(g)
                .enumerate()
                .map(|(p, t)| {
                    let theirs = reader.is_some() && t.owner.is_some() && t.owner != reader;
                    serde_json::json!({
                        "pane": p,
                        "focused": t.id == g.focus,
                        "directory": if theirs { "(another Mind's pane)".to_string() } else { hide(t.facts.cwd.display().to_string()) },
                        "running": if theirs { None } else { t.facts.running.clone().map(&hide) },
                        "alive": t.session.alive(),
                        "owner": match t.owner { None => "person".to_string(), Some(o) => view_panes::mind_name(o) },
                    })
                })
                .collect();
            serde_json::json!({
                "tab": i,
                "active": m.active_group().is_some_and(|a| a.id == g.id),
                "layout": layout::name(g.panes.len()),
                "panes": panes.len(),
                "starting": g.pending,
                "focus": g.focus_index(),
                "zoomed": g.zoomed,
                "type_in_all_panes": g.broadcast,
                "panes_detail": panes,
            })
        })
        .collect()
}

/// Whose window this is, as `describe` says it: "person", or the Mind's name.
fn owner_name(m: &Model) -> String {
    m.window.owner().map_or_else(|| "person".to_string(), view_panes::mind_name)
}

/// A Mind's window says which it is at the start of its line, so a listing (`yos ls`) shows whose
/// it is; the person's keeps its line as it was (#1742).
fn in_window(m: &Model, summary: String) -> String {
    match m.window.owner() {
        Some(owner) => format!("{} \u{2014} {}'s window \u{b7} {summary}", m.window.name(), view_panes::mind_name(owner)),
        None => summary,
    }
}

pub fn view(m: &Model) -> View {
    let notice = m.notice.clone();
    // A Mind that opened a tab of its own reads that one, wherever the person's keyboard is.
    let tab = crate::owner::of_caller()
        .and_then(|o| crate::update::panes::mind_target(m, o))
        .and_then(|i| m.tabs.get(i))
        .or_else(|| m.tab());
    let Some(tab) = tab else {
        let mut summary = "Terminal \u{2014} no shell is open; `new_tab` starts one".to_string();
        if !notice.is_empty() {
            summary.push_str(&format!(" \u{b7} {notice}"));
        }
        return View::new(in_window(m, summary))
            .with("window", m.window.name())
            .with("window_owner", owner_name(m))
            .with("tabs", 0)
            .with("alive", false)
            .with("execution", "interactive_pty")
            .with("notice", notice);
    };
    // Another Mind's shell is that Mind's: its screen and history are not read through this
    // one's describe (#1124, round 5, finding 7). The person's own shell is shown as it was.
    if let (Some(owner), Some(reader)) = (tab.owner, crate::owner::of_caller()) {
        if owner != reader {
            return View::new("Terminal - the active tab was opened by another Mind; `new_tab` starts one of yours")
                .with("alive", true)
                .with("tabs", m.groups.len())
                .with("execution", "interactive_pty")
                .with("notice", m.notice.clone());
        }
    }
    let session = &tab.session;
    let snap = session.snapshot();
    let busy = tab.facts.running.clone();
    let hide = |text: String| shown(m.masked_from(crate::owner::of_caller()), &text).into_owned();
    let cwd = hide(tab.facts.cwd.display().to_string());
    let mut summary = format!(
        "Terminal \u{2014} {cwd}, {}",
        if !snap.alive {
            snap.exit
                .map(|n| format!("shell exited (status {n}); `new_tab` starts another"))
                .unwrap_or_else(|| "the shell has ended".to_string())
        } else {
            match busy.as_deref().map(|j| hide(j.to_string())) {
                Some(job) => format!("running: {job}"),
                None => "shell idle at a prompt".to_string(),
            }
        }
    );
    if m.groups.len() > 1 {
        summary.push_str(&format!(", tab {} of {}", m.active_group_index().unwrap_or(0) + 1, m.groups.len()));
    }
    if let Some(g) = m.active_group().filter(|g| g.panes.len() > 1) {
        summary.push_str(&format!(
            ", {} panes ({}), pane {} has the keyboard{}{}",
            g.panes.len(),
            layout::name(g.panes.len()),
            g.focus_index(),
            if g.zoomed { ", zoomed" } else { "" },
            if g.broadcast { ", typing goes to every pane of the person's" } else { "" },
        ));
    }
    if snap.scrollback > 0 {
        summary.push_str(&format!(", scrolled back {} lines", snap.scrollback));
    }
    if !notice.is_empty() {
        summary.push_str(&format!(" \u{b7} {notice}"));
    }
    // The person's own shell runs as the person, so a workshop file they `cat` there is on its
    // screen, and `recent_output` hands the screen to whichever Mind asks (round 6, finding 6).
    if tab.owner.is_none() && crate::owner::of_caller().is_some() {
        summary.push_str(" \u{b7} this is the person's own shell: `recent_output` is whatever they have shown in it, workshop files they opened included");
    }
    // Which window this is, said first so a listing (`yos ls`) shows whose it is (#1742).
    let summary = in_window(m, summary);
    let view = View::new(summary)
        .with("window", m.window.name())
        .with("window_owner", owner_name(m))
        .with("directory", cwd)
        .with("alive", snap.alive)
        .with("running", busy.map(&hide))
        .with("shell_pid", session.pid())
        .with("tabs", m.groups.len())
        .with("sessions", m.tabs.len())
        .with("active_tab", m.active_group_index().unwrap_or(0))
        .with(
            "tab_directories",
            m.groups
                .iter()
                .filter_map(|g| m.tab_by_id(g.focus))
                .map(|t| hide(t.facts.cwd.display().to_string()))
                .collect::<Vec<_>>(),
        )
        // A window drawn for a Mind is opaque whatever was asked of it (#1660).
        .with("see_through_percent", if m.for_mind { crate::see_through::FULL } else { m.see_through })
        .with(
            "see_through_shows",
            if m.for_mind {
                "never"
            } else if crate::see_through::note(m.see_through, m.alpha_now).is_empty() {
                "now"
            } else {
                "next_open"
            },
        )
        .with("layouts", layouts(m))
        .with("keys", KEYS.iter().map(|(k, d)| format!("{k}: {d}")).collect::<Vec<_>>())
        .with("execution", "interactive_pty")
        .with("shell_exit_code", snap.exit)
        .with("scrollback", snap.scrollback as i64)
        .with("error", snap.error.map(&hide))
        .with("notice", notice)
        .with("recent_output", hide(snap.text));
    // Only whether, never what: and not at all in a Mind's own copy of the window, where nothing
    // can be selected (#1652).
    if m.for_mind {
        view
    } else {
        view.with("selection", m.tabs.iter().any(|t| t.selection.as_ref().is_some_and(|s| s.span().is_some())))
    }
}
