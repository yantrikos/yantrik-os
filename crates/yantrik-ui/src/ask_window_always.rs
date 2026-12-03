//! The programs the person said "Always for {App}" to (#1511, step 2): Y Anywhere may send what it
//! reads in their windows to an online model without asking again.
//!
//! **Keyed by the proved program path** (`/proc/<pid>/exe` of the window's client), never by the app
//! id or the name, which any program can set. The file is the person's own, mode 0600, in the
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
    /// The program's path: the key.
    pub exe: String,
    /// The name it had when the person said yes, for the Settings list only.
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
                    Some(Entry {
                        exe: e["exe"].as_str().filter(|x| x.starts_with('/'))?.to_string(),
                        app: e["app"].as_str().unwrap_or("").to_string(),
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

/// Whether the program at `exe` is on the list (`(deleted)` is not stripped: a replaced program is a new one).
pub(crate) fn has_in(path: &Path, exe: &str) -> bool {
    !exe.is_empty() && load_in(path).iter().any(|e| e.exe == exe)
}

pub(crate) fn add_in(path: &Path, exe: &str, app: &str) -> Result<(), String> {
    let mut all = load_in(path);
    if exe.is_empty() || !exe.starts_with('/') || all.iter().any(|e| e.exe == exe) {
        return Ok(());
    }
    if all.len() >= MOST_ENTRIES {
        return Err("the list of programs is full".into());
    }
    all.push(Entry { exe: exe.to_string(), app: crate::control_ask_window::plain(app, 80) });
    save_in(path, &all)
}

pub(crate) fn remove_in(path: &Path, exe: &str) -> Result<(), String> {
    let mut all = load_in(path);
    all.retain(|e| e.exe != exe);
    save_in(path, &all)
}

pub(crate) fn has(exe: &str) -> bool {
    path().is_some_and(|p| has_in(&p, exe))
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

pub(crate) fn remove(exe: &str) -> Result<(), String> {
    remove_in(&path().ok_or("no config directory")?, exe)
}
