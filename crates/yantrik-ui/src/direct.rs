//! The companion's two direct API paths bypass the gateway. Bind each one to its
//! actual destination. Only Share may build that API. A lane goes via the gateway.
use std::sync::{Arc, Mutex, Weak};

use crate::ai_accounts::{
    self,
    account::{Account, KeyRef, Source},
    consent,
};
use crate::bridge::CompanionBridge;
use crate::gateway::forwards::{self, Destination};
use crate::wire::settings::ProviderStore;
use yantrik_gateway::Sharing;

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    address: String,
    model: String,
    entry: Option<String>,
    destination: Option<Destination>,
    answer: Option<Sharing>,
    lane: Option<String>,
}

impl Binding {
    fn allowed(&self) -> bool {
        self.destination.is_none() || self.answer == Some(Sharing::Share)
    }
}

static CURRENT: Mutex<Option<Binding>> = Mutex::new(None);
type Backup = (String, Binding, Weak<yantrik_ml::CutFlag>);
static BACKUP: Mutex<Option<Backup>> = Mutex::new(None);

pub(crate) fn lane() -> Option<String> {
    consent::lane(&consent::load(&consent::path()), &ai_accounts::accounts())
}

fn account(kind: &str, url: &str, model: &str) -> Account {
    let address = crate::wire::provider_models::openai_base(url);
    let store = ProviderStore::load();
    // reload_now adds /v1 for native Ollama addresses. Keep the original account id and address.
    let entry = store
        .entries
        .iter()
        .filter(|p| {
            crate::wire::provider_models::openai_base(&p.base_url) == address || crate::wire::provider_panel::reload_address(p) == url
        })
        .min_by_key(|p| (!p.is_primary, p.model != model));
    let mut a = entry.and_then(|p| forwards::saved(p, &store.entries)).unwrap_or_else(|| Account {
        id: "@companion-config".into(),
        name: "the configured server".into(),
        provider_type: kind.into(),
        local: crate::runs_on::identity::is_local(&address),
        base_url: address,
        key: KeyRef::None,
        entry: None,
        source: Source::Saved,
        trains_on_prompts: false,
        saved_model: model.to_owned(),
    });
    if kind.eq_ignore_ascii_case("litellm")
        || (a.entry.is_none()
            && crate::wire::ai_status::config_kind().eq_ignore_ascii_case("litellm")
            && crate::wire::ai_status::config_target().0 == url)
    {
        a.provider_type = "litellm".into();
    }
    if kind.eq_ignore_ascii_case("ollama") && !a.provider_type.eq_ignore_ascii_case("litellm") {
        a.provider_type = "ollama".into();
    }
    a
}

fn binding(a: &Account, model: &str) -> Binding {
    let destination = Destination::new(a, model);
    let answer = destination.as_ref().and_then(Destination::answer);
    let lane = if answer == Some(Sharing::Lane) { lane() } else { None };
    Binding { address: a.base_url.clone(), entry: a.entry.clone(), model: model.into(), destination, answer, lane }
}

/// Give config.yaml a Settings row without adding a synthetic provider to the gateway.
pub(crate) fn configured() -> Option<Account> {
    let (url, model) = crate::wire::ai_status::config_target();
    if url.trim().is_empty() || model.trim().is_empty() {
        return None;
    }
    let mut a = account(&crate::wire::ai_status::config_kind(), &url, &model);
    a.name = "Companion server (config.yaml)".into();
    (a.entry.is_none() && a.local).then_some(a)
}

fn selected() -> Binding {
    let store = ProviderStore::load();
    if let Some(p) = store.primary() {
        let model = if p.model.is_empty() { crate::wire::provider_catalogue::default_model_for(&p.provider_type) } else { &p.model };
        if let Some(a) = forwards::saved(p, &store.entries) {
            return binding(&a, model);
        }
    }
    let (url, model) = crate::wire::ai_status::config_target();
    binding(&account(&crate::wire::ai_status::config_kind(), &url, &model), &model)
}

/// A direct reload overrides the saved gateway preference until restart, even
/// if the new address was blocked. A reload from the gateway file clears CURRENT.
pub(crate) fn uses_gateway(home: &std::path::Path) -> bool {
    use crate::provider_handoff::companion;
    companion::companion_on_gateway(home)
        && (!(companion::is_armed() || companion::is_stopped()) || CURRENT.lock().unwrap_or_else(|e| e.into_inner()).is_none())
}

pub(crate) fn destination() -> Option<Destination> {
    selected().destination
}

pub(crate) fn allowed(kind: &str, url: &str, model: &str) -> bool {
    kind == crate::provider_handoff::GATEWAY_ID || binding(&account(kind, url, model), model).allowed()
}

pub(crate) fn check_tool(kind: &str, url: &str, model: &str) -> Result<(), String> {
    // These tools use the native API, never the gateway transport.
    let route = binding(&account(kind, url, model), model);
    if route.allowed() {
        return Ok(());
    }
    let line = route.destination.map(|d| d.line).unwrap_or_default();
    let why = match route.answer {
        None => crate::forward_question::FIRST,
        Some(_) => "Nothing was sent. Sharing with this model is off in Settings under AI accounts.",
    };
    Err(format!("{line} {why}"))
}

pub(crate) fn observe(kind: &str, url: &str, model: &str) -> bool {
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if kind == crate::provider_handoff::GATEWAY_ID {
        *current = None;
        return false;
    }
    let next = binding(&account(kind, url, model), model);
    let forwards = next.destination.is_some();
    *current = Some(next);
    forwards
}

pub(crate) fn backup(kind: &str, url: &str, model: &str, flag: &Arc<yantrik_ml::CutFlag>) -> bool {
    let mut guard = BACKUP.lock().unwrap_or_else(|e| e.into_inner());
    let backup = binding(&account(kind, url, model), model);
    if !backup.allowed() {
        return false;
    }
    *guard = Some((kind.into(), backup, Arc::downgrade(flag)));
    true
}

pub(crate) fn refresh(bridge: &Arc<CompanionBridge>) {
    if let Some((kind, old, weak)) = BACKUP.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if let Some(flag) = weak.upgrade() {
            let now = binding(&account(kind, &old.address, &old.model), &old.model);
            if old.entry != now.entry || !now.allowed() {
                flag.cut();
            }
        }
    }
    let home = crate::wire::harness_provider::home_dir();
    if uses_gateway(&home) {
        return;
    }
    let next = selected();
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref() == Some(&next) {
        return;
    }
    // Ordinary provider changes still use the normal asynchronous reload.
    if next.destination.is_none() && current.as_ref().is_none_or(|c| c.destination.is_none()) {
        if current.as_ref().is_some_and(|c| c.entry.is_some() && c.address != next.address) {
            *current = None;
            drop(current);
            bridge.stop_llm();
        }
        return;
    }
    // Removing a saved primary must never silently put config.yaml back in charge.
    if next.entry.is_none() && current.as_ref().is_some_and(|c| c.entry.is_some()) {
        *current = None;
        drop(current);
        bridge.stop_llm();
        return;
    }
    drop(current);
    let _ = connect(bridge);
}

/// Queue the reload before releasing the held message. Asynchronous key lookup
/// here could let that message overtake the switch.
pub(crate) fn connect(bridge: &Arc<CompanionBridge>) -> Result<(), &'static str> {
    use crate::provider_handoff::companion;
    let next = selected();
    if next.lane.is_some() && companion::armed_on_gateway() && CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() == Some(&next) {
        // Reuse the live private route. A second message must not cut a turn in progress.
        return Ok(());
    }
    bridge.stop_llm();
    let failed = "Your message was not sent. Check your model in Settings.";
    if let Some(lane) = &next.lane {
        let grant = yantrik_gateway::Grant { harness: crate::wire::harness::BUILTIN_ID.into(), private_context: true };
        let tokens = crate::gateway::tokens();
        // Registration replaces the harness's token. Preserve any valid preference for the next start.
        let saved = companion::read(&crate::wire::harness_provider::home_dir()).map(|(_, _, token)| token);
        let token = match saved.filter(|token| tokens.verify(token).as_ref() == Some(&grant)) {
            Some(token) => token,
            None => {
                let token = yantrik_gateway::tokens::mint().map_err(|_| failed)?;
                tokens.register(&token, grant).map_err(|_| failed)?;
                token
            }
        };
        companion::note_on_saved(None);
        bridge.reload_llm(crate::provider_handoff::GATEWAY_ID.into(), yantrik_gateway::base_url(), Some(token), lane.clone());
    } else if !next.allowed() {
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(next);
        return Err("Your message was not sent. Choose a private model or allow sharing in Settings.");
    } else if let Some(primary) = ProviderStore::load().primary() {
        let sender = crate::wire::provider_panel::bridge_sender(bridge);
        crate::wire::provider_panel::reload_now(primary, &*sender).map_err(|_| failed)?;
    } else if !companion::put_back_on_config(bridge) {
        return Err(failed);
    }
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(next);
    Ok(())
}
