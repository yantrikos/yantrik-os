//! The saved providers, live: one shared list that Settings, an agent's `add_provider` and the
//! file all agree on (#1530).
//!
//! `providers.yaml` can change under the shell: the installer writes it, a restore replaces it, a
//! person edits it. The list was read once at start, and the file's held copy (`config_store`) with
//! it, so a changed file was never seen and every save was refused until a restart. [`watch`] looks
//! for such a change every couple of seconds, takes it in, and tells the picker and the Providers
//! page; [`sync`] does the same just before a save, so a save never runs against a stale copy.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use slint::ComponentHandle;

use crate::bridge::CompanionBridge;
use crate::wire::settings::{providers_path, push_providers_to_ui, ProviderStore};
use crate::App;

static LIVE: OnceLock<Arc<Mutex<ProviderStore>>> = OnceLock::new();

const EVERY: Duration = Duration::from_secs(2);

/// Make `store` the shell's live list. Once, when Settings is wired.
pub(crate) fn install(store: Arc<Mutex<ProviderStore>>) {
    let _ = LIVE.set(store);
}

/// The live list, once Settings is wired.
pub(crate) fn live() -> Option<Arc<Mutex<ProviderStore>>> {
    LIVE.get().cloned()
}

fn same(a: &ProviderStore, b: &ProviderStore) -> bool {
    serde_yaml::to_string(a).ok() == serde_yaml::to_string(b).ok()
}

/// Put `disk` in place of the list, unless it is the same. True when the list changed.
pub(crate) fn take_in(live: &mut ProviderStore, disk: ProviderStore) -> bool {
    if same(live, &disk) {
        return false;
    }
    *live = disk;
    true
}

/// Read the file again if something else changed it, and take what it says into `live`. The list
/// is locked first, as a save locks it, so a save in flight is never read half-way. A file that
/// does not parse is left alone: the list is not emptied because of a typo.
pub(crate) fn sync_at(live: &Mutex<ProviderStore>, path: &str) -> bool {
    let Ok(mut held) = live.lock() else { return false };
    match crate::config_store::refresh(path) {
        Ok(true) => {}
        Ok(false) => return false,
        Err(why) => {
            tracing::warn!(%why, "providers.yaml could not be read again");
            return false;
        }
    }
    let text = match crate::config_store::load(path) {
        Ok(text) => text.unwrap_or_default(),
        Err(_) => return false,
    };
    match serde_yaml::from_str::<ProviderStore>(&text) {
        Ok(disk) => {
            let changed = take_in(&mut held, disk);
            if changed {
                tracing::info!(providers = held.entries.len(), "providers.yaml changed outside the shell; taken in");
            }
            changed
        }
        Err(_) => {
            tracing::warn!("providers.yaml changed but does not parse; the list in use is kept");
            false
        }
    }
}

/// [`sync_at`] on the real file.
pub(crate) fn sync(live: &Mutex<ProviderStore>) -> bool {
    sync_at(live, &providers_path())
}

/// The list changed (a save here, an agent, the file): draw it, and refresh the accounts, the
/// catalogue and the picker, so a provider added any way is usable at once.
pub(crate) fn applied(ui: &App, store: &Mutex<ProviderStore>, bridge: &Arc<CompanionBridge>) {
    if let Ok(store) = store.lock() {
        push_providers_to_ui(ui, &store);
        crate::wire::ai_status::refresh(ui, &store);
    }
    crate::ai_accounts::shared::sharing_changed(bridge.clone());
}

/// Watch the file from now on, on a thread of its own, for as long as the screen lives.
pub(crate) fn watch(ui: &App, bridge: Arc<CompanionBridge>, store: Arc<Mutex<ProviderStore>>) {
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("providers-watch".into()).spawn(move || loop {
        std::thread::sleep(EVERY);
        if !sync(&store) {
            continue;
        }
        let (weak, store, bridge) = (weak.clone(), store.clone(), bridge.clone());
        let sent = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                applied(&ui, &store, &bridge);
            }
        });
        if sent.is_err() {
            return;
        }
    });
    if spawned.is_err() {
        tracing::warn!("no thread to watch providers.yaml");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::settings::ProviderStoreEntry;

    fn entry(id: &str) -> ProviderStoreEntry {
        ProviderStoreEntry {
            id: id.into(),
            name: id.into(),
            provider_type: "custom".into(),
            base_url: "http://10.0.0.5:8080/v1".into(),
            api_key: None,
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "none".into(),
            is_primary: false,
            is_fallback: false,
            model: String::new(),
        }
    }

    #[test]
    fn a_changed_file_replaces_the_list_and_the_same_one_does_not() {
        let mut live = ProviderStore { entries: vec![entry("a")] };
        assert!(!take_in(&mut live, ProviderStore { entries: vec![entry("a")] }), "same: nothing to tell anyone");
        assert!(take_in(&mut live, ProviderStore { entries: vec![entry("a"), entry("b")] }));
        assert_eq!(live.entries.len(), 2);
    }

    #[test]
    fn a_hand_edited_file_is_seen_without_a_restart_and_a_broken_one_is_not_taken() {
        let dir = std::env::temp_dir().join(format!("yantrik-provider-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("providers.yaml");
        let at = path.to_str().unwrap().to_string();
        std::fs::write(&path, "entries: []\n").unwrap();
        crate::config_store::load(&at).unwrap();
        let live = Mutex::new(ProviderStore::default());
        assert!(!sync_at(&live, &at), "untouched");
        let mut edited = ProviderStore { entries: vec![entry("gateway")] };
        std::fs::write(&path, serde_yaml::to_string(&edited).unwrap()).unwrap();
        assert!(sync_at(&live, &at));
        assert_eq!(live.lock().unwrap().entries[0].id, "gateway");
        std::fs::write(&path, "entries: [this is: not: a list").unwrap();
        assert!(!sync_at(&live, &at));
        assert_eq!(live.lock().unwrap().entries.len(), 1, "the list is kept");
        // And a save from the shell is accepted again afterwards.
        edited.entries.push(entry("second"));
        std::fs::write(&path, serde_yaml::to_string(&edited).unwrap()).unwrap();
        assert!(sync_at(&live, &at));
        edited.save_at(&at).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
