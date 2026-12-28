//! What the Add Provider panel does beyond the form's fields (#1530): start empty each time, "No key
//! needed", who may use it, and the way the new provider is saved and its sharing written. The
//! dialog and the agents' `add_provider` both go through [`save_and_share`].

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, SharedString};

use super::{save_form_with, Form};
use crate::ai_accounts::{added, consent};
use crate::wire::provider_catalogue::is_local_runtime;
use crate::wire::provider_models::ListError;
use crate::wire::settings::{ProviderStore, ProviderStoreEntry};
use crate::{App, ProviderForm};

static STARTED_SHARED: AtomicBool = AtomicBool::new(false);

/// Each opening of Add Provider starts with nothing in it: no name, address, model, chosen preset,
/// result line, or choice left over from the last time.
pub(super) fn reset(ui: &App) {
    ui.set_settings_provider_form_name(SharedString::default());
    ui.set_settings_provider_form_url(SharedString::default());
    ui.set_settings_provider_form_model(SharedString::default());
    ui.set_settings_selected_preset(SharedString::default());
    ui.set_settings_editing_provider_id(SharedString::default());
    ui.set_settings_provider_form_connected(false);
    ui.set_settings_provider_form_host_changed(false);
    ui.set_settings_provider_test_result(SharedString::default());
    let g = ui.global::<ProviderForm>();
    g.set_key_optional(false);
    g.set_no_key(false);
    g.set_share(false);
    g.set_companion_on_gateway(crate::direct::uses_gateway(&crate::wire::harness_provider::home_dir()));
    g.set_share_note(SharedString::default());
}

/// A preset was chosen: a local runtime takes no key, and says so; a custom address may not.
pub(super) fn on_preset(ui: &App, preset: &str, url: &str) {
    let g = ui.global::<ProviderForm>();
    let local = is_local_runtime(preset);
    g.set_key_optional(local || preset == "custom");
    g.set_no_key(local);
    notes_for(ui, url);
}

/// A saved provider is being edited: its own card holds who may use it, not this panel.
pub(super) fn for_edit(ui: &App) {
    let g = ui.global::<ProviderForm>();
    g.set_key_optional(false);
    g.set_no_key(false);
    g.set_share_note(SharedString::default());
}

/// The address changed: say who may use it, before Save. The choice moves only when the address
/// changes from the person's own network to a cloud one or back, so what they set is not undone
/// by typing on.
pub(super) fn notes_for(ui: &App, url: &str) {
    let g = ui.global::<ProviderForm>();
    let share = added::initial(url, &consent::load(&consent::path()));
    // The person's own tick stays while they type on: it moves only when the address changes
    // from one that starts shared to one that does not, or back.
    let flipped = STARTED_SHARED.swap(share, Ordering::SeqCst) != share;
    let first = g.get_share_note().is_empty();
    g.set_share_note(added::note(url).into());
    if flipped || first {
        g.set_share(share);
    }
}

/// The sentence under a failed Connect. A provider whose chat works can still fail its model list
/// (a 502 from `/v1/models`); then the model is typed.
pub(super) fn list_failed_words(e: &ListError) -> String {
    match e {
        ListError::Status(_) | ListError::NoModelList | ListError::NotAList => format!("{e} Couldn't list models; type one you know."),
        other => other.to_string(),
    }
}

/// Save the form and, for a new provider, write who may use it. A key goes to the vault and nowhere
/// else; a provider with none never asks the vault. `share`: the person's choice, or `None` to
/// take what the address starts as.
pub(crate) fn save_and_share(
    providers: &Arc<Mutex<ProviderStore>>,
    editing: &str,
    form: Form,
    share: Option<bool>,
    vault: Option<Arc<dyn crate::provider_vault::KeyVault>>,
    save: &mut dyn FnMut(&mut ProviderStore) -> Result<(), String>,
    consent_path: &Path,
) -> Result<ProviderStoreEntry, String> {
    let url = form.base_url.clone();
    let saved = save_form_with(providers, editing, form, vault, save)?;
    if editing.is_empty() {
        let entries = providers.lock().map(|s| s.entries.clone()).unwrap_or_default();
        let recorded = if let Some(allow) = share {
            // Either named button is an answer even when it matches the default.
            let a = added::account_of(&entries, &saved.id).ok_or("Account saved. Review sharing in AI accounts.")?;
            let choice = if allow { consent::Sharing::Share } else { consent::Sharing::Off };
            consent::set(consent_path, &a.id, choice)
        } else {
            added::record(consent_path, &entries, &saved.id, added::initial(&url, &consent::load(consent_path)))
        };
        recorded.map_err(|_| "Account saved, but sharing could not be saved. Review it in AI accounts.")?;
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lan_form(model: &str) -> Form {
        Form {
            name: "My gateway".into(),
            provider_type: "custom".into(),
            base_url: "http://192.168.1.20:8080/v1".into(),
            api_key: None,
            auth_type: "none".into(),
            model: model.into(),
        }
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-add-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_lan_provider_with_no_key_and_a_typed_model_saves_without_the_vault_and_is_shared() {
        let dir = tmp("lan");
        let (file, consent_file) = (dir.join("providers.yaml"), dir.join("ai-accounts.json"));
        std::fs::write(&file, "entries: []\n").unwrap();
        let at = file.to_str().unwrap().to_string();
        let providers = Arc::new(Mutex::new(ProviderStore::default()));
        // No vault at all: a provider with no key never asks for one.
        let saved = save_and_share(&providers, "", lan_form("qwen3.8:27b"), None, None, &mut |s| s.save_at(&at), &consent_file).expect("saved");
        assert_eq!((saved.model.as_str(), saved.auth_type.as_str(), saved.has_key()), ("qwen3.8:27b", "none", false));
        let yaml = std::fs::read_to_string(&file).unwrap();
        assert!(yaml.contains("192.168.1.20") && !yaml.contains("api_key"), "{yaml}");
        assert_eq!(consent::load(&consent_file).sharing.get("my-gateway"), Some(&crate::ai_accounts::consent::Sharing::Share));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn choosing_no_key_on_an_edit_drops_the_saved_key() {
        let dir = tmp("edit");
        let mut store = ProviderStore::default();
        let first = super::super::save::apply_form(&mut store, "", Form { api_key: Some("sk-x".into()), auth_type: "bearer".into(), ..lan_form("m") });
        assert!(first.has_key());
        let edited = super::super::save::apply_form(&mut store, &first.id, lan_form("m"));
        assert!(!edited.has_key(), "No key needed removes the key it had");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_list_says_to_type_a_model_only_when_the_provider_answered() {
        assert!(list_failed_words(&ListError::Status(502)).ends_with("Couldn't list models; type one you know."));
        assert!(list_failed_words(&ListError::NoModelList).contains("type one you know"));
        assert!(!list_failed_words(&ListError::KeyRefused).contains("type one"), "a refused key is not fixed by typing a model");
        assert!(!list_failed_words(&ListError::Unreachable { host: "h".into() }).contains("type one"));
    }

    #[test]
    fn a_broken_providers_file_is_named_and_left_byte_for_byte() {
        let dir = tmp("broken");
        let (file, consent_file) = (dir.join("providers.yaml"), dir.join("ai-accounts.json"));
        let broken = "entries: [this is: not: a list";
        std::fs::write(&file, broken).unwrap();
        let at = file.to_str().unwrap().to_string();
        let providers = Arc::new(Mutex::new(ProviderStore::default()));
        let why = save_and_share(&providers, "", lan_form("m"), None, None, &mut |s| s.save_at(&at), &consent_file).unwrap_err();
        assert_eq!(why, format!("Not saved: {}", crate::provider_live::BROKEN));
        assert!(why.contains("has a mistake") && !why.contains("try again"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A vault that remembers every id written to it, so a test can see what was left behind.
    #[derive(Default)]
    struct Kept(Mutex<std::collections::HashMap<String, String>>, Mutex<Vec<String>>);

    impl crate::provider_vault::KeyVault for Kept {
        fn store(&self, id: &str, value: &str) -> Result<(), crate::provider_vault::VaultError> {
            self.1.lock().unwrap().push(id.to_string());
            self.0.lock().unwrap().insert(id.to_string(), value.to_string());
            Ok(())
        }
        fn value(&self, id: &str) -> Result<Option<String>, crate::provider_vault::VaultError> {
            Ok(self.0.lock().unwrap().get(id).cloned())
        }
        fn remove(&self, id: &str) -> Result<(), crate::provider_vault::VaultError> {
            self.0.lock().unwrap().remove(id);
            Ok(())
        }
    }

    #[test]
    fn choose_here_both_save_buttons_record_the_answer_even_without_a_previous_choice() {
        let dir = tmp("choose-here");
        let vault = Arc::new(Kept::default());
        for allow in [false, true] {
            let store = Arc::new(Mutex::new(ProviderStore::default()));
            let path = dir.join(format!("{allow}.json"));
            let form = Form {
                name: "Anthropic".into(), base_url: "https://api.anthropic.com/v1".into(), provider_type: "anthropic".into(),
                api_key: Some("fake".into()), auth_type: "bearer".into(), ..lan_form("claude-sonnet")
            };
            let entry = save_and_share(&store, "", form, Some(allow), Some(vault.clone()), &mut |_| Ok(()), &path).unwrap();
            assert!(entry.api_key_ref.is_some());
            let account = added::account_of(&[entry.clone()], &entry.id).unwrap();
            assert_eq!(consent::load(&path).sharing.get(&account.id), Some(if allow { &consent::Sharing::Share } else { &consent::Sharing::Off }));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refused_save_leaves_no_key_behind_in_the_vault() {
        let dir = tmp("orphan");
        let vault = Arc::new(Kept::default());
        let providers = Arc::new(Mutex::new(ProviderStore::default()));
        let form = Form { api_key: Some("sk-typed".into()), auth_type: "bearer".into(), ..lan_form("m") };
        let mut refuse = |_: &mut ProviderStore| Err::<(), String>("the file has a mistake".into());
        let why = save_and_share(&providers, "", form, None, Some(vault.clone()), &mut refuse, &dir.join("ai-accounts.json"))
            .unwrap_err();
        assert!(why.starts_with("Not saved: "));
        assert!(providers.lock().unwrap().entries.is_empty());
        assert!(!vault.1.lock().unwrap().is_empty(), "the key was written before the save, as the flow does");
        assert!(vault.0.lock().unwrap().is_empty(), "a key was left in the vault after a refused save");
        std::fs::remove_dir_all(&dir).ok();
    }
}
