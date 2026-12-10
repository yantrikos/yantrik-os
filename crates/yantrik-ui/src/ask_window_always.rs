//! The programs the person said "Always for {App}" to (#1511, step 2): Y Anywhere may send what it
//! reads in their windows to an online model without asking again.
//!
//! **Keyed by the pair** of the proved program path (`/proc/<pid>/exe` of the window's client) and
//! the app id it showed. The app id alone is whatever a program says, but the pair stops one entry
//! from covering every program a runtime or a browser hosts: "Always" for a Chrome web app is that
//! app id under that browser, not every page it runs (review of #1513, N3). The file is the person's own, mode 0600, in the
//! config directory beside the privacy settings, written whole or not at all (`private_file`).
//! Settings → Privacy lists the entries and removes each. A file that cannot be read says "no
//! one": the card asks again.

use std::path::{Path, PathBuf};

const FILE: &str = "ask-window-always.json";
const MOST_FILE: u64 = 64 * 1024;
const MOST_ENTRIES: usize = 200;

/// One program the person said "Always" to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The program's path: the first half of the key.
    pub exe: String,
    /// The app id it showed when the person said yes: the second half, and the Settings list's name.
    pub app: String,
}

fn path() -> Option<PathBuf> {
    let privacy = yantrik_ipc_transport::privacy::privacy_dir()?;
    Some(privacy.parent()?.join(FILE))
}

pub(crate) fn load_in(path: &Path) -> Vec<Entry> {
    use std::io::Read as _;
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let mut text = String::new();
    if file.take(MOST_FILE).read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    value["programs"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|e| {
                    // An entry with no app id is the old, program-only key: it covers nothing.
                    Some(Entry {
                        exe: e["exe"].as_str().filter(|x| x.starts_with('/'))?.to_string(),
                        app: e["app"].as_str().filter(|a| !a.is_empty())?.to_string(),
                    })
                })
                .take(MOST_ENTRIES)
                .collect()
        })
        .unwrap_or_default()
}

fn save_in(path: &Path, entries: &[Entry]) -> Result<(), String> {
    let programs: Vec<_> = entries
        .iter()
        .map(|e| serde_json::json!({ "exe": e.exe, "app": e.app }))
        .collect();
    let bytes = serde_json::to_vec_pretty(&serde_json::json!({ "programs": programs }))
        .map_err(|e| e.to_string())?;
    crate::private_file::write(path, &bytes, crate::private_file::Publish::Replace, || Ok(()))
}

/// The app id as it is kept and compared.
fn id_of(app: &str) -> String {
    crate::control_ask_window::plain(app, 80)
}

/// Whether the pair (`exe`, `app`) is on the list (`(deleted)` is not stripped: a replaced program is a new one).
pub(crate) fn has_in(path: &Path, exe: &str, app: &str) -> bool {
    let app = id_of(app);
    !exe.is_empty() && !app.is_empty() && load_in(path).iter().any(|e| e.exe == exe && e.app == app)
}

pub(crate) fn add_in(path: &Path, exe: &str, app: &str) -> Result<(), String> {
    let mut all = load_in(path);
    let app = id_of(app);
    if exe.is_empty() || !exe.starts_with('/') || app.is_empty() || all.iter().any(|e| e.exe == exe && e.app == app) {
        return Ok(());
    }
    if all.len() >= MOST_ENTRIES {
        return Err("the list of programs is full".into());
    }
    all.push(Entry { exe: exe.to_string(), app });
    save_in(path, &all)
}

pub(crate) fn remove_in(path: &Path, exe: &str, app: &str) -> Result<(), String> {
    let mut all = load_in(path);
    all.retain(|e| !(e.exe == exe && e.app == app));
    save_in(path, &all)
}

pub(crate) fn has(exe: &str, app: &str) -> bool {
    path().is_some_and(|p| has_in(&p, exe, app))
}

pub(crate) fn add(exe: &str, app: &str) {
    if let Some(p) = path() {
        if let Err(e) = add_in(&p, exe, app) {
            tracing::warn!(reason = %e, "Always for a program was not kept");
        }
    }
}

pub(crate) fn list() -> Vec<Entry> {
    path().map(|p| load_in(&p)).unwrap_or_default()
}

pub(crate) fn remove(exe: &str, app: &str) -> Result<(), String> {
    remove_in(&path().ok_or("no config directory")?, exe, app)
}
