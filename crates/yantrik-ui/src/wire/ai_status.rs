//! Settings → AI's "Active AI" card: what the built-in companion talks to, and whether it answers.
//!
//! The card used to read three things that did not describe one fact. The name came from the
//! saved providers list, which a machine set up through config.yaml does not have, so it said "No
//! provider". The model came from config.yaml. And "Connected" was the bridge's `online` flag,
//! which starts true and only goes false after a chat has failed. So every machine read "No
//! provider · Connected · <whatever config.yaml names>" — a fresh install included, where
//! config.yaml named `yantrik-4b` at 127.0.0.1:8341 and nothing listened there.
//!
//! Now the card names what the companion actually uses — the saved primary provider, or else
//! the endpoint in config.yaml — and says what asking it found: the model is there, the model is
//! not among the ones it lists, the key was refused, nothing answered, or nothing is set up. It
//! asks with the one request the provider form's Connect uses (`provider_models::list_models`),
//! off the UI thread, and shows "Checking" until it has an answer.
//!
//! config-default.yaml now ships with no model chosen (11 Oct: the public nightly has no bundled
//! model, so `yantrik-4b` named one nothing served), and the card names a model only once the
//! account it is on lists it: a fresh install reads "Not set up", never a model name.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use slint::{ComponentHandle, SharedString};

use super::provider_models::{list_models, ListError, ListedModel};
use super::settings::ProviderStore;
use crate::App;
use yantrik_ui_slint::AIStatusData;

/// The key config.yaml gives the companion, if any, so asking its endpoint authenticates the way
/// the companion does. Held in memory only, as the companion already holds it.
static CONFIG_KEY: OnceLock<Mutex<Option<String>>> = OnceLock::new();

/// Each refresh's number; an answer that arrives after a newer question was asked is dropped.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// What the companion was last resolved to, for the "what runs on what" map: the same answer the
/// card shows, never worked out a second way. No key in it.
static COMPANION: Mutex<Option<crate::runs_on::CompanionFact>> = Mutex::new(None);

/// The companion's address, model and where they are set, as last resolved.
pub(crate) fn companion() -> Option<crate::runs_on::CompanionFact> {
    COMPANION.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the companion was built from, as `bridge::build_companion` built it: the backend by the
/// bridge's own predicates (`runs_on::Backend::of`), the fallback said (`runs_on::fallback_label`),
/// and config.yaml's backend name. What the destination line may claim rests on these (security
/// review of #648, H1). Set once at start, from the config the companion is built from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigLlm {
    pub backend: crate::runs_on::Backend,
    pub fallback: Option<String>,
    pub kind: String,
}

static CONFIG_LLM: Mutex<Option<ConfigLlm>> = Mutex::new(None);

pub(crate) fn set_config_llm(config: ConfigLlm) {
    *CONFIG_LLM.lock().unwrap_or_else(|e| e.into_inner()) = Some(config);
}

/// The companion as the destination line needs it: the target, how it is reached, its fallback
/// and what it was set up as. A saved primary is applied as an API backend (`ReloadLLM`),
/// whatever config.yaml names, and its type is what it was set up as. The only fallback there is
/// is config.yaml's `llm.fallback` (`FallbackLLM`), and a saved primary swaps in a bare API
/// backend that drops it, so with one applied no fallback is named. A provider's stored
/// `is_fallback` flag builds nothing and is never named. In-process and CLI backends are
/// described even with no address. `stopped`: the companion has no provider (its provider was
/// removed), so it sends nowhere whatever config.yaml names, and no destination is claimed.
pub(crate) fn companion_fact(
    target: Option<&Target>,
    config: &ConfigLlm,
    saved_primary_kind: Option<String>,
    stopped: bool,
) -> Option<crate::runs_on::CompanionFact> {
    use crate::runs_on::{Backend, CompanionFact};
    if stopped {
        return None;
    }
    let backend = if saved_primary_kind.is_some() { Backend::Api } else { config.backend };
    let provider_kind = saved_primary_kind.clone().unwrap_or_else(|| config.kind.clone());
    let fallback = if saved_primary_kind.is_some() { None } else { config.fallback.clone() };
    match target {
        Some(t) => Some(CompanionFact {
            base_url: t.base_url.clone(),
            model: t.model.clone(),
            source: t.source.clone(),
            provider_name: t.name.clone(),
            backend,
            fallback,
            provider_kind,
        }),
        None if backend != Backend::Api => {
            Some(CompanionFact { source: "config.yaml".into(), backend, fallback, provider_kind, ..CompanionFact::default() })
        }
        None => None,
    }
}

pub(crate) fn set_config_key(key: Option<String>) {
    let slot = CONFIG_KEY.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = key.filter(|k| !k.is_empty());
}

pub(crate) fn config_key() -> Option<String> {
    CONFIG_KEY.get().and_then(|m| m.lock().ok().and_then(|k| k.clone()))
}

/// config.yaml's address and model as the shell read them at start (url, model): what the way back
/// from a stop puts the companion on. Kept apart from Settings' fields, which choosing a provider
/// overwrites with that provider's model, so a removed provider's model is never offered or sent.
static CONFIG_TARGET: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

pub(crate) fn set_config_target(url: &str, model: &str) {
    *CONFIG_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = (url.to_string(), model.to_string());
}

/// (address, model) of config.yaml; empty strings where it names none.
pub(crate) fn config_target() -> (String, String) {
    CONFIG_TARGET.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn config_kind() -> String {
    CONFIG_LLM.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|c| c.kind.clone()).unwrap_or_default()
}

/// What says the companion can be asked, as the shell has it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Provision<'a> {
    /// Its provider was removed and nothing has put it on one since.
    pub stopped: bool,
    /// A reload put it on a provider: Yantrik models, a saved one, or Settings' own fields.
    pub armed: bool,
    /// The Yantrik models file exists (`companion-models.json`).
    pub gateway: bool,
    /// A saved provider is primary.
    pub saved_primary: bool,
    /// config.yaml's way, when the shell has read it.
    pub backend: Option<crate::runs_on::Backend>,
    pub url: &'a str,
    pub model: &'a str,
}

/// Whether the companion has anything to think with. Never when stopped. Otherwise when a reload
/// armed it (every way of choosing a provider goes through one), or the gateway file or a saved
/// primary will be applied, or config.yaml's own way stands: an in-process model or the Claude
/// CLI needs no address, an API needs an address and a model (the test the bridge builds its
/// not-set-up backend by).
pub(crate) fn has_provider(p: Provision) -> bool {
    !p.stopped
        && (p.armed
            || p.gateway
            || p.saved_primary
            || p.backend.is_some_and(|b| b != crate::runs_on::Backend::Api)
            || (!p.url.trim().is_empty() && yantrik_ml::not_set_up::chosen(Some(p.model)).is_some()))
}

/// [`has_provider`] for the shell as it is now.
pub(crate) fn companion_has_provider() -> bool {
    use crate::provider_handoff::companion;
    let (url, model) = config_target();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/root"));
    has_provider(Provision {
        stopped: companion::is_stopped(),
        armed: companion::is_armed(),
        gateway: companion::companion_on_gateway(&home),
        saved_primary: ProviderStore::load().primary().is_some(),
        backend: CONFIG_LLM.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|c| c.backend),
        url: &url,
        model: &model,
    })
}

/// Which mind there is, in the words the plain commands use (#1989): none set up (only when the built-in is the one answering,
/// nothing is there to think with and no provider was ever removed), one set up (or answering from beside the built-in), or one that
/// was removed. `chat.rs` and the composer's line read it, so they cannot say two things.
pub(crate) fn mind_now() -> yantrik_say::no_mind::Mind {
    let builtin_answering = super::harness::host().map_or(true, |h| h.active_id() == super::harness::BUILTIN_ID);
    yantrik_say::no_mind::Mind::of(builtin_answering, companion_has_provider(), crate::provider_handoff::companion::is_stopped())
}

/// The stopped card, offering config.yaml's own address and model.
pub(crate) fn way_back_card() -> AIStatusData {
    let (url, model) = config_target();
    stopped_card(&url, &model)
}

/// What the companion is pointed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub name: String,
    /// Where the card says this came from: "saved provider" or "config.yaml".
    pub source: String,
    pub base_url: String,
    pub model: String,
    pub key: Option<String>,
    /// Where the vault keeps the key, when it does: read on the thread that asks, not here.
    pub vault_id: Option<String>,
    pub auth_type: String,
}

/// The saved primary provider when there is one — Settings points the companion at it — or
/// else the endpoint config.yaml gives it. `None` when neither names an address.
pub(crate) fn target(store: &ProviderStore, config_url: &str, config_model: &str, key: Option<String>) -> Option<Target> {
    if let Some(p) = store.primary() {
        return Some(Target {
            name: p.name.clone(),
            source: "saved provider".into(),
            base_url: p.base_url.clone(),
            model: if p.model.is_empty() { config_model.to_string() } else { p.model.clone() },
            key: p.key_source().plain,
            vault_id: p.vault_key_id(),
            auth_type: p.auth_type.clone(),
        });
    }
    let url = config_url.trim();
    if url.is_empty() {
        return None;
    }
    Some(Target {
        name: name_for(url),
        source: "config.yaml".into(),
        base_url: url.to_string(),
        model: config_model.trim().to_string(),
        key,
        vault_id: None,
        auth_type: "bearer".into(),
    })
}

/// A provider's own name when the address is one the catalogue knows, else the address itself.
/// What an address is called: the catalogue's name for it, or its host. The same answer every
/// other surface gives (runs_on::identity).
fn name_for(url: &str) -> String {
    use crate::runs_on::identity::{from_url, shown_host, ProviderRef};
    match from_url(url) {
        ProviderRef::Known(p) => p.display_name.to_string(),
        // No host that can be drawn without part of the sign-in details (`shown_host`).
        ProviderRef::Custom(h) if h.is_empty() => "A service you set up".to_string(),
        ProviderRef::Custom(h) | ProviderRef::Local(h) => h,
        ProviderRef::NotReported => shown_host(url),
    }
}

/// What asking the target found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Health {
    Checking,
    Connected,
    /// It answered, and the model the companion asks for is not among the ones it lists.
    ModelMissing { listed: usize },
    KeyRefused,
    Unreachable(String),
    /// It answered, but not with a model list: its models could not be checked.
    Unverified(String),
    NotSetUp,
}

/// Whether `model` is one of `listed`, as the provider names them. Ollama lists `name:latest`
/// for a model asked for as `name`.
pub(crate) fn serves(listed: &[ListedModel], model: &str) -> bool {
    let want = model.trim();
    !want.is_empty()
        && listed.iter().any(|m| {
            m.id == want || m.id.strip_suffix(":latest") == Some(want) || want.strip_suffix(":latest") == Some(m.id.as_str())
        })
}

pub(crate) fn judge(result: Result<Vec<ListedModel>, ListError>, model: &str) -> Health {
    match result {
        Ok(listed) if serves(&listed, model) => Health::Connected,
        Ok(listed) => Health::ModelMissing { listed: listed.len() },
        Err(ListError::KeyRefused) => Health::KeyRefused,
        Err(e @ (ListError::Unreachable { .. } | ListError::TimedOut { .. })) => Health::Unreachable(e.to_string()),
        Err(ListError::BadUrl) => Health::NotSetUp,
        Err(e) => Health::Unverified(e.to_string()),
    }
}

/// The card, from a target and what asking it found. Never carries a key.
pub(crate) fn card(target: Option<&Target>, health: &Health) -> AIStatusData {
    let (status, detail) = match (target, health) {
        (None, _) | (_, Health::NotSetUp) => (
            "unset",
            "No model is set up for the built-in companion. Add a provider below.".to_string(),
        ),
        (Some(_), Health::Checking) => ("checking", String::new()),
        (Some(_), Health::Connected) => ("connected", String::new()),
        (Some(t), Health::ModelMissing { listed }) => (
            "missing",
            if t.model.is_empty() {
                format!("No model is chosen. {} lists {listed} — pick one under Providers.", t.name)
            } else {
                format!("“{}” is not one of the {listed} models {} lists.", t.model, t.name)
            },
        ),
        (Some(_), Health::KeyRefused) => ("refused", "The key was refused.".to_string()),
        (Some(_), Health::Unreachable(why)) => ("unreachable", why.clone()),
        (Some(_), Health::Unverified(why)) => ("error", why.clone()),
    };
    AIStatusData {
        provider_name: target.map(|t| t.name.clone()).unwrap_or_default().into(),
        provider_type: target.map(|t| format!("from {}", t.source)).unwrap_or_default().into(),
        // Only a model its account lists: one it was only configured with is not shown as if it ran.
        model_name: match (target, health) {
            (Some(t), Health::Connected) => t.model.clone(),
            _ => String::new(),
        }
        .into(),
        model_tier: SharedString::default(),
        status: status.into(),
        detail: detail.into(),
        stopped: false,
        config_setup: SharedString::default(),
    }
}

/// The card of a companion whose provider was removed: it says so, names no destination, and
/// carries what the way back would put it on (`config_setup`, empty when config.yaml names no
/// address), for the one button that hands it back to this computer's setup.
pub(crate) fn stopped_card(config_url: &str, config_model: &str) -> AIStatusData {
    AIStatusData {
        detail: yantrik_ml::NO_PROVIDER.into(),
        stopped: true,
        config_setup: config_offer(config_url, config_model).into(),
        ..card(None, &Health::NotSetUp)
    }
}

/// "<host> · <model>" of config.yaml's address, as the button names it; empty when it has none.
/// The host is the one every surface draws (`shown_host`), never the sign-in details of the URL.
pub(crate) fn config_offer(url: &str, model: &str) -> String {
    let url = url.trim();
    if url.is_empty() {
        return String::new();
    }
    let host = match crate::runs_on::identity::shown_host(url) {
        h if h.is_empty() => name_for(url),
        h => h,
    };
    match model.trim() {
        "" => host,
        m => format!("{host} \u{b7} {m}"),
    }
}

/// Show what the companion is pointed at as "Checking", then ask it, and show the answer.
pub(crate) fn refresh(ui: &App, store: &ProviderStore) {
    // A stopped companion has no destination: config.yaml's address is only what it could be put
    // back on, offered on a button, and never named as where it sends.
    let stopped = crate::provider_handoff::companion::is_stopped();
    let target = target(
        store,
        &ui.get_settings_llm_api_url(),
        &ui.get_settings_llm_api_model(),
        config_key(),
    )
    .filter(|_| !stopped);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    // Before the config is known, nothing is claimed for it: an API, which is never "stays".
    let config = CONFIG_LLM
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| ConfigLlm { kind: ui.get_settings_llm_backend().to_string(), ..ConfigLlm::default() });
    *COMPANION.lock().unwrap_or_else(|e| e.into_inner()) = companion_fact(
        target.as_ref(),
        &config,
        store.primary().map(|p| p.provider_type.clone()),
        stopped,
    );
    super::runs_on_card::publish(ui);
    if crate::forward_question::pending(crate::wire::harness::BUILTIN_ID) {
        ui.set_settings_ai_status(AIStatusData {
            detail: crate::forward_question::FIRST.into(),
            ..card(target.as_ref(), &Health::Checking)
        });
        return;
    }
    if stopped {
        ui.set_settings_ai_status(way_back_card());
        return;
    }
    let Some(target) = target else {
        ui.set_settings_ai_status(card(None, &Health::NotSetUp));
        return;
    };
    ui.set_settings_ai_status(card(Some(&target), &Health::Checking));
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("ai-status".into()).spawn(move || {
        let key = crate::provider_vault::read_now(&crate::provider_vault::KeySource {
            plain: target.key.clone(),
            vault_id: target.vault_id.clone(),
        });
        let health = match key {
            Ok(key) => judge(list_models(&target.base_url, key.as_deref(), &target.auth_type), &target.model),
            // A shut vault is said, and nothing is asked of the provider.
            Err(why) => Health::Unverified(why.to_use(&target.name)),
        };
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if GENERATION.load(Ordering::SeqCst) != generation {
                return; // a newer question was asked; its answer is the one to show
            }
            if let Some(ui) = weak.upgrade() {
                ui.set_settings_ai_status(card(Some(&target), &health));
            }
        });
    });
    if spawned.is_err() {
        tracing::warn!("no thread to check the companion's model");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The AI page's provider name never holds a part of the sign-in details (review of #844).
    #[test]
    fn the_provider_name_is_never_a_part_of_the_sign_in_details() {
        for url in crate::runs_on::tests::HOSTILE_URLS {
            crate::runs_on::tests::assert_clean(url, &name_for(url));
        }
        assert_eq!(name_for("https://user:p/w@aig.example/v1"), "A service you set up");
        assert_eq!(name_for("https://user:pw@aig.example/v1?api-key=x#f"), "aig.example");
        assert_eq!(name_for("http://u@127.0.0.1:11434"), "127.0.0.1:11434");
    }
    use crate::wire::settings::ProviderStoreEntry;

    /// The card for a companion on config.yaml's service asks with config.yaml's key and never
    /// reaches for the vault, so a shut or silent vault cannot change what it reads.
    #[test]
    fn the_config_yaml_card_reads_its_key_without_the_vault() {
        let t = target(&ProviderStore::default(), "https://svc.example/v1", "m", Some("sk-fake-config-key".into())).unwrap();
        assert_eq!((t.source.as_str(), t.vault_id.as_deref()), ("config.yaml", None));
        let source = crate::provider_vault::KeySource { plain: t.key.clone(), vault_id: t.vault_id.clone() };
        assert_eq!(crate::provider_vault::read(&source, None), Ok(Some("sk-fake-config-key".to_string())));
    }

    /// A stopped companion's card says its provider was removed, names no provider, and carries the
    /// way back as "<host> · <model>" of config.yaml's address, with no sign-in details in it.
    #[test]
    fn a_stopped_card_names_no_provider_and_offers_this_computers_setup() {
        let card = stopped_card("https://user:pw@aig.example.test/v1?key=k", "qwen3.8:27b");
        assert!(card.stopped);
        assert_eq!((card.provider_name.as_str(), card.status.as_str()), ("", "unset"));
        assert_eq!(card.detail.as_str(), yantrik_ml::NO_PROVIDER);
        assert_eq!(card.config_setup.as_str(), "aig.example.test \u{b7} qwen3.8:27b");
        assert!(!card.config_setup.contains("pw") && !card.config_setup.contains("key"));
        // No address in config.yaml: nothing to put it back on, so no button.
        assert_eq!(stopped_card("  ", "m").config_setup.as_str(), "");
    }

    fn listed(ids: &[&str]) -> Vec<ListedModel> {
        ids.iter().map(|i| ListedModel { id: i.to_string(), name: i.to_string(), size_bytes: 0, remote: false, native: false }).collect()
    }

    /// What the destination line rests on: a saved primary is an API backend whatever config.yaml
    /// says, config.yaml's in-process and CLI backends are described with no address, and a
    /// fallback is carried — the saved one over config.yaml's.
    #[test]
    fn the_companion_fact_carries_its_backend_and_fallback() {
        use crate::runs_on::Backend;
        let cfg = |backend: Backend, fallback: Option<&str>, kind: &str| ConfigLlm {
            backend,
            fallback: fallback.map(String::from),
            kind: kind.into(),
        };
        let t = target(&ProviderStore::default(), "http://localhost:11434/v1", "qwen3.5:9b", None).unwrap();
        let f = companion_fact(Some(&t), &cfg(Backend::Api, None, "api"), None, false).unwrap();
        assert_eq!((f.backend, f.fallback.as_deref(), f.provider_kind.as_str()), (Backend::Api, None, "api"));
        let f = companion_fact(Some(&t), &cfg(Backend::ClaudeCli, None, "claude-cli"), None, false).unwrap();
        assert_eq!(f.backend, Backend::ClaudeCli);
        let saved = companion_fact(Some(&t), &cfg(Backend::ClaudeCli, None, "claude-cli"), Some("litellm".into()), false).unwrap();
        assert_eq!((saved.backend, saved.provider_kind.as_str()), (Backend::Api, "litellm"), "a saved primary is applied as the API, as what it was saved as");
        let f = companion_fact(None, &cfg(Backend::InProcess, Some("Ollama at localhost:8341"), "llamacpp"), None, false).unwrap();
        assert_eq!((f.backend, f.fallback.as_deref()), (Backend::InProcess, Some("Ollama at localhost:8341")));
        assert!(companion_fact(None, &cfg(Backend::Api, None, "api"), None, false).is_none());
        // Only config.yaml's fallback is named, and only while no saved primary is applied: a
        // saved primary swaps in a bare API backend that drops it.
        let f = companion_fact(Some(&t), &cfg(Backend::Api, Some("x"), "api"), None, false).unwrap();
        assert_eq!(f.fallback.as_deref(), Some("x"), "config.yaml's fallback is real");
        let f = companion_fact(Some(&t), &cfg(Backend::Api, Some("x"), "api"), Some("openai".into()), false).unwrap();
        assert_eq!(f.fallback, None, "a saved primary drops it");

    }

    #[test]
    fn a_machine_with_only_config_yaml_names_its_endpoint_not_no_provider() {
        let t = target(&ProviderStore::default(), "http://192.168.4.35:11434/v1", "qwen3.5:9b", None).unwrap();
        assert_eq!((t.name.as_str(), t.source.as_str(), t.model.as_str()), ("192.168.4.35:11434", "config.yaml", "qwen3.5:9b"));
        let local = target(&ProviderStore::default(), "http://localhost:11434/v1", "x", None).unwrap();
        assert_eq!(local.name, "Ollama", "an address the catalogue knows is called by its name");
        assert!(target(&ProviderStore::default(), "  ", "x", None).is_none());
    }

    #[test]
    fn a_saved_primary_is_what_the_card_names() {
        let mut store = ProviderStore::default();
        store.entries.push(ProviderStoreEntry {
            id: "p".into(),
            name: "NVIDIA NIM".into(),
            provider_type: "nvidia-nim".into(),
            base_url: "https://integrate.api.nvidia.com/v1".into(),
            api_key: Some("nvapi-x".into()),
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "bearer".into(),
            is_primary: true,
            is_fallback: false,
            model: "nvidia/nemotron-3-super-120b-a12b".into(),
        });
        let t = target(&store, "", "", None).unwrap();
        assert_eq!((t.name.as_str(), t.model.as_str()), ("NVIDIA NIM", "nvidia/nemotron-3-super-120b-a12b"));
    }

    /// One row per state the companion can be in: whether `prove` may ask it.
    #[test]
    fn the_companion_can_be_asked_exactly_when_it_has_a_provider() {
        use crate::runs_on::Backend::{Api, ClaudeCli};
        let (url, model) = ("http://127.0.0.1:8341/v1", "qwen3.5-4b");
        let config = Provision { backend: Some(Api), url, model, ..Provision::default() };
        let rows: [(&str, Provision, bool); 11] = [
            ("first boot, before any choice (the shipped config names no model)", Provision { backend: Some(Api), ..Provision::default() }, false),
            ("first boot, an address but no model", Provision { backend: Some(Api), url, ..Provision::default() }, false),
            ("stopped by a Remove, whatever else is there", Provision { stopped: true, armed: true, gateway: true, saved_primary: true, ..config }, false),
            ("config.yaml's own address and model", config, true),
            ("a saved primary", Provision { saved_primary: true, ..Provision::default() }, true),
            ("on Yantrik models, with no saved primary (the file is there)", Provision { gateway: true, ..Provision::default() }, true),
            ("on Yantrik models, reloaded, no saved primary", Provision { armed: true, gateway: true, ..Provision::default() }, true),
            ("on Settings' own fields with no saved primary (a reload armed it)", Provision { armed: true, ..Provision::default() }, true),
            ("the Claude CLI needs no address", Provision { backend: Some(ClaudeCli), ..Provision::default() }, true),
            ("config not read yet, nothing set", Provision::default(), false),
            ("stopped and nothing else", Provision { stopped: true, ..Provision::default() }, false),
        ];
        for (state, p, expect) in rows {
            assert_eq!(has_provider(p), expect, "{state}");
        }
    }

    #[test]
    fn connected_means_the_model_asked_for_is_one_it_serves() {
        assert_eq!(judge(Ok(listed(&["qwen3.5:9b", "bge-m3:latest"])), "qwen3.5:9b"), Health::Connected);
        assert_eq!(judge(Ok(listed(&["llama3:latest"])), "llama3"), Health::Connected, "Ollama's :latest");
        assert_eq!(judge(Ok(listed(&["a", "b"])), "qwen3.5-4b"), Health::ModelMissing { listed: 2 });
        assert_eq!(judge(Err(ListError::KeyRefused), "m"), Health::KeyRefused);
        assert!(matches!(judge(Err(ListError::Unreachable { host: "127.0.0.1:8341".into() }), "m"), Health::Unreachable(_)));
    }

    #[test]
    fn the_fresh_install_card_no_longer_says_connected() {
        // A local endpoint with nothing listening there.
        let t = target(&ProviderStore::default(), "http://127.0.0.1:8341/v1", "qwen3.5-4b", None).unwrap();
        let health = judge(Err(ListError::Unreachable { host: "127.0.0.1:8341".into() }), &t.model);
        let c = card(Some(&t), &health);
        assert_eq!(c.status, "unreachable");
        assert_eq!(c.detail, "Could not reach 127.0.0.1:8341.");
        assert_eq!(c.provider_name, "127.0.0.1:8341");
    }

    #[test]
    fn a_fresh_default_config_is_not_set_up_and_names_no_model() {
        let shipped: yantrik_companion::CompanionConfig =
            serde_yaml::from_str(include_str!("../../../../deploy/yantrik-os/config-default.yaml")).unwrap();
        let url = shipped.llm.resolve_api_base_url().unwrap_or_default();
        let model = shipped.llm.api_model.clone().unwrap_or_default();
        let t = target(&ProviderStore::default(), &url, &model, None);
        assert_eq!(t, None, "nothing is chosen");
        let c = card(t.as_ref(), &Health::NotSetUp);
        assert_eq!(c.status, "unset", "the card reads Not set up");
        assert_eq!((c.model_name.as_str(), c.provider_name.as_str()), ("", ""));
        assert!(!c.detail.to_string().contains("yantrik-4b"));
    }

    #[test]
    fn a_model_is_named_only_once_its_account_lists_it() {
        let t = target(&ProviderStore::default(), "http://127.0.0.1:8341/v1", "qwen3.5-4b", None).unwrap();
        for h in [Health::Checking, Health::ModelMissing { listed: 2 }, Health::Unreachable("x".into()), Health::KeyRefused] {
            assert_eq!(card(Some(&t), &h).model_name, "", "{h:?}");
        }
        assert_eq!(card(Some(&t), &Health::Connected).model_name, "qwen3.5-4b");
    }

    #[test]
    fn nothing_on_the_card_carries_a_key() {
        let t = Target {
            name: "X".into(),
            source: "saved provider".into(),
            base_url: "https://x/v1".into(),
            model: "m".into(),
            key: Some("sk-secret-123".into()),
            vault_id: None,
            auth_type: "bearer".into(),
        };
        for h in [Health::Checking, Health::Connected, Health::KeyRefused, Health::ModelMissing { listed: 3 }] {
            let c = card(Some(&t), &h);
            let all = format!("{}{}{}{}{}", c.provider_name, c.provider_type, c.model_name, c.status, c.detail);
            assert!(!all.contains("sk-secret"), "{all}");
        }
    }
}
