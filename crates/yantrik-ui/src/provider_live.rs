//! The saved providers, live: one shared list that Settings, an agent's `add_provider` and the
//! file all agree on (#1530).
//!
//! `providers.yaml` can change under the shell: the installer writes it, a restore replaces it, a
//! person edits it. The list was read once at start, and the file's held copy (`config_store`) with
//! it, so a changed file was never seen and every save was refused until a restart. [`watch`] looks
//! for such a change every couple of seconds, takes it in, and tells the picker and the Providers
//! page; [`sync`] does the same just before a save, so a save never runs against a stale copy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use slint::ComponentHandle;

use crate::bridge::CompanionBridge;
use crate::config_store::Seen;
use crate::wire::settings::{providers_path, push_providers_to_ui, ProviderStore};
use crate::App;

static LIVE: OnceLock<Arc<Mutex<ProviderStore>>> = OnceLock::new();

/// A file that does not parse has been said so once.
static WARNED: AtomicBool = AtomicBool::new(false);

const EVERY: Duration = Duration::from_secs(2);

/// Make `store` the shell's live list. Once, when Settings is wired.
pub(crate) fn install(store: Arc<Mutex<ProviderStore>>) {
    let _ = LIVE.set(store);
}

/// The live list, once Settings is wired.
pub(crate) fn live() -> Option<Arc<Mutex<ProviderStore>>> {
    LIVE.get().cloned()
}

/// What a save says when the file on disk has a mistake in it.
pub(crate) const BROKEN: &str = "providers.yaml was edited and has a mistake, so nothing was saved and the file was left as it is. Fix it or put it back, then save again.";

/// Whether the text is a providers file: a list under `entries` and no other top-level key (a
/// mistyped `entrie:` would otherwise parse as an empty list and empty the picker).
pub(crate) fn parses(text: &str) -> bool {
    if text.trim().is_empty() {
        return true;
    }
    match serde_yaml::from_str::<serde_yaml::Value>(text) {
        Ok(serde_yaml::Value::Mapping(m)) => m.keys().all(|k| k.as_str() == Some("entries")) && serde_yaml::from_str::<ProviderStore>(text).is_ok(),
        _ => false,
    }
}

/// Ok unless the file on disk has a mistake in it: then [`BROKEN`], and the file is not touched.
pub(crate) fn intact(path: &str) -> Result<(), String> {
    match std::fs::read_to_string(path) {
        Ok(text) if !parses(&text) => Err(BROKEN.into()),
        _ => Ok(()),
    }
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
    match crate::config_store::refresh_if(path, parses) {
        Ok(Seen::Changed) => WARNED.store(false, Ordering::SeqCst),
        Ok(Seen::Same) => return false,
        Ok(Seen::Refused) => {
            // The file stays as the person left it, and is not written over until it is mended.
            if !WARNED.swap(true, Ordering::SeqCst) {
                tracing::warn!("providers.yaml was edited and does not parse; it is left as it is until it is fixed");
            }
            return false;
        }
        Err(why) => {
            tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "providers.yaml could not be read again");
            return false;
        }
    }
    let text = crate::config_store::load(path).ok().flatten().unwrap_or_default();
    let Ok(disk) = serde_yaml::from_str::<ProviderStore>(&text) else { return false };
    let changed = take_in(&mut held, disk);
    if changed {
        tracing::info!(providers = held.entries.len(), "providers.yaml changed outside the shell; taken in");
    }
    changed
}

/// [`sync_at`] on the real file.
pub(crate) fn sync(live: &Mutex<ProviderStore>) -> bool {
    sync_at(live, &providers_path())
}

/// The list changed (a save here, an agent, the file): draw it, and refresh the accounts, the
/// catalogue and the picker, so a provider added any way is usable at once.
pub(crate) fn applied(ui: &App, store: &Mutex<ProviderStore>, bridge: &Arc<CompanionBridge>) {
    crate::direct::refresh(bridge);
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
        let sent = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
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
        assert_eq!(edited.save_at(&at).unwrap_err(), BROKEN, "a save says what is wrong and does not write over a half-made edit");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "entries: [this is: not: a list");
        // Mended, a save from the shell is accepted again.
        edited.entries.push(entry("second"));
        std::fs::write(&path, serde_yaml::to_string(&edited).unwrap()).unwrap();
        assert!(sync_at(&live, &at));
        edited.save_at(&at).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_with_another_top_level_key_is_refused_with_the_same_sentence() {
        assert!(parses("entries: []\n") && parses(""));
        assert!(!parses("entrie: []\n") && !parses("entries: []\nextra: 1\n") && !parses("- a\n"));
        let dir = std::env::temp_dir().join(format!("yantrik-provider-typo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("providers.yaml");
        std::fs::write(&path, "entrie: []\n").unwrap();
        let at = path.to_str().unwrap();
        assert_eq!(intact(at).unwrap_err(), BROKEN);
        assert_eq!(ProviderStore::default().save_at(at).unwrap_err(), BROKEN);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "entrie: []\n");
        std::fs::remove_dir_all(&dir).ok();
    }
}
