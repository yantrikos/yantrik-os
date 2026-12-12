//! A file's text, kept, with a cheap check that it is still the file on disk (#1615).
//!
//! The settings and handoff files (`ai-accounts.json`, `pi.json`, `companion-models.json`,
//! `handoff/<mind>.json`) were opened on the UI thread, by whatever drew a row, many times a
//! second at rest. [`read`] costs one `stat` when nothing changed: the text is read again only
//! when the file's modification time or length differs (a file rewritten within one timestamp tick
//! usually changes length too, the same rule `harness_catalogue` applies to manifests). Meant for
//! what is *shown*. A decision, or a read-modify-write, reads the file fresh.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

type Stamp = Option<(SystemTime, u64)>;

struct Entry {
    stamp: Stamp,
    text: Option<Arc<String>>,
    /// How many times this path was opened and read, for the tests.
    opened: usize,
}

static KEPT: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len())))
}

/// The file's text, or `None` if it is missing or unreadable. Opens the file only when its
/// modification time or length differs from the last look. For drawing only: nothing that decides,
/// writes or sends may call this (a rewrite of the same length within one timestamp tick is not seen).
pub fn read(path: &Path) -> Option<Arc<String>> {
    let now = stamp(path);
    let mut guard = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = guard.get_or_insert_with(HashMap::new);
    if let Some(e) = kept.get(path) {
        if e.stamp == now {
            return e.text.clone();
        }
    }
    let opened = kept.get(path).map_or(0, |e| e.opened);
    let (text, opened) = if now.is_some() {
        (std::fs::read_to_string(path).ok().map(Arc::new), opened + 1)
    } else {
        (None, opened)
    };
    kept.insert(path.to_path_buf(), Entry { stamp: now, text: text.clone(), opened });
    text
}

/// Drop the kept copy of `path`: the shell has just written it, so the next draw reads it.
pub fn forget(path: &Path) {
    let mut guard = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(kept) = guard.as_mut() {
        if let Some(e) = kept.get_mut(path) {
            e.stamp = Some((SystemTime::UNIX_EPOCH, u64::MAX));
        }
    }
}

/// How many times `path` was opened by [`read`].
#[cfg(test)]
pub fn opened(path: &Path) -> usize {
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|k| k.get(path)).map_or(0, |e| e.opened)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-file-cache-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_unchanged_file_is_opened_once_however_often_it_is_asked() {
        let f = dir("once").join("a.json");
        std::fs::write(&f, "{\"a\":1}").unwrap();
        for _ in 0..50 {
            assert_eq!(read(&f).as_deref().map(String::as_str), Some("{\"a\":1}"));
        }
        assert_eq!(opened(&f), 1);
    }

    #[test]
    fn a_changed_length_is_read_again_and_a_missing_file_is_not_opened() {
        let f = dir("changed").join("b.json");
        std::fs::write(&f, "one").unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("one"));
        std::fs::write(&f, "three").unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("three"));
        assert_eq!(opened(&f), 2);
        std::fs::remove_file(&f).unwrap();
        for _ in 0..10 {
            assert!(read(&f).is_none());
        }
        assert_eq!(opened(&f), 2, "a missing file costs a stat, not an open");
    }

    #[test]
    fn a_forgotten_file_is_read_again_even_when_length_and_time_are_the_same() {
        let f = dir("forget").join("c.json");
        std::fs::write(&f, "aaaa").unwrap();
        let t = std::fs::metadata(&f).unwrap().modified().unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("aaaa"));
        std::fs::write(&f, "bbbb").unwrap();
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("aaaa"), "unforgotten, the stamp matches");
        forget(&f);
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("bbbb"));
    }
}
