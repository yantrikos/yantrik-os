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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

type Stamp = Option<(SystemTime, u64)>;

static KEPT: Mutex<Option<HashMap<PathBuf, (Stamp, Option<Arc<String>>)>>> = Mutex::new(None);
/// How many times a file was actually opened and read, for the tests.
static OPENED: AtomicUsize = AtomicUsize::new(0);

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len())))
}

/// The file's text, or `None` if it is missing or unreadable. Opens the file only when its
/// modification time or length differs from the last look.
pub fn read(path: &Path) -> Option<Arc<String>> {
    let now = stamp(path);
    let mut guard = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = guard.get_or_insert_with(HashMap::new);
    if let Some((was, text)) = kept.get(path) {
        if *was == now {
            return text.clone();
        }
    }
    let text = if now.is_some() {
        OPENED.fetch_add(1, Ordering::Relaxed);
        std::fs::read_to_string(path).ok().map(Arc::new)
    } else {
        None
    };
    kept.insert(path.to_path_buf(), (now, text.clone()));
    text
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
        let before = OPENED.load(Ordering::Relaxed);
        for _ in 0..50 {
            assert_eq!(read(&f).as_deref().map(String::as_str), Some("{\"a\":1}"));
        }
        assert_eq!(OPENED.load(Ordering::Relaxed) - before, 1);
    }

    #[test]
    fn a_changed_length_is_read_again_and_a_missing_file_is_not_opened() {
        let f = dir("changed").join("b.json");
        std::fs::write(&f, "one").unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("one"));
        std::fs::write(&f, "three").unwrap();
        assert_eq!(read(&f).as_deref().map(String::as_str), Some("three"));
        std::fs::remove_file(&f).unwrap();
        let before = OPENED.load(Ordering::Relaxed);
        for _ in 0..10 {
            assert!(read(&f).is_none());
        }
        assert_eq!(OPENED.load(Ordering::Relaxed) - before, 0, "a missing file costs a stat, not an open");
    }
}
