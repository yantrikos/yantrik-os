//! Refresh the desk when Calendar replaces or removes an event file. We only watch
//! names here. The service is still the sole source of event contents.

use std::path::Path;
use std::sync::Mutex;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::App;

fn watch(dir: &Path, wake: impl Fn() + Send + 'static) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(event) = event {
            if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_))
                || !event.paths.iter().any(|path| path.extension().is_some_and(|ext| ext == "json"))
            {
                return;
            }
        }
        wake();
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

// Called on the read worker. If the service has not created its directory yet,
// retry after the first fetch. The minute tick still works without a watch.
pub(super) fn follow(ui: &slint::Weak<App>) -> bool {
    static WATCH: Mutex<Option<RecommendedWatcher>> = Mutex::new(None);
    let mut watcher = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if watcher.is_some() {
        return false;
    }
    let Some(home) = std::env::var_os("HOME") else { return false };
    let dir = Path::new(&home).join(".local/share/yantrik/calendar");
    let weak = ui.clone();
    *watcher = watch(&dir, move || {
        let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), |ui| super::refresh_desk(&ui));
    }).ok();
    watcher.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn cancellation_wakes_the_desk_on_removal_and_atomic_replace() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("event.json");
        let temp = dir.path().join("event.tmp");
        std::fs::write(&file, "before").unwrap();
        let (tx, rx) = channel();
        let _watch = watch(dir.path(), move || { let _ = tx.send(()); }).unwrap();
        std::fs::remove_file(&file).unwrap();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        std::fs::write(&temp, "after").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        std::fs::rename(&temp, &file).unwrap();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
    }
}
