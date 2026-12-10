//! The built-in companion: it runs in this process on the backend the shell builds it with, so
//! "Use Yantrik models" is a small file of its own, ~/.config/yantrik/companion-models.json
//! (`base_url`, `model` — `picked`, so a pick in the ask bar is its next call's model — and
//! `api_key`, the companion's gateway token), applied to it at once and at every start. Revert
//! removes the file and puts it back on the primary provider from Settings.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use super::{Handoff, Offer, Plan, Write};
use crate::bridge::CompanionBridge;
use crate::wire::settings::ProviderStoreEntry;

pub(crate) const ID: &str = crate::wire::harness::BUILTIN_ID;

pub(crate) struct Companion;

static BRIDGE: OnceLock<Arc<CompanionBridge>> = OnceLock::new();

/// The bridge reload goes through. Set once, when the gateway starts.
pub(crate) fn set_bridge(bridge: Arc<CompanionBridge>) {
    let _ = BRIDGE.set(bridge);
}

pub(crate) fn file(home: &Path) -> PathBuf {
    home.join(".config/yantrik/companion-models.json")
}

/// What the file says: (base_url, model, token). `None` when the companion keeps its own.
pub(crate) fn read(home: &Path) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file(home)).ok()?).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some((s("base_url")?, s("model")?, s("api_key")?))
}

/// [`read`] as last kept: read again only when the file's modification time or length changes
/// (#1615). For drawing only. Nothing that decides, writes or sends (a reload carries the token)
/// may call it: a rewrite of the same length within one timestamp tick is not seen.
pub(crate) fn read_shown(home: &Path) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(&crate::file_cache::read(&file(home))?).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some((s("base_url")?, s("model")?, s("api_key")?))
}

/// [`companion_on_gateway`] for drawing: from [`read_shown`].
pub(crate) fn companion_on_gateway_shown(home: &Path) -> bool {
    read_shown(home).is_some()
}

/// Whether the built-in companion is on Yantrik models (its file says so). When it is not, it
/// talks to the saved primary provider itself. One answer for `adopt()` and for the accounts card,
/// so what the screen says cannot drift from what the code does.
pub(crate) fn companion_on_gateway(home: &Path) -> bool {
    read(home).is_some()
}

/// The id of the saved provider the companion was last put on by a reload, `None` when it was
/// put on Yantrik models, on no provider, or never moved. What [`primary_gone`] compares with the
/// saved providers.
static ON_SAVED: Mutex<Option<String>> = Mutex::new(None);

/// A reload put the companion on saved provider `id` (or on none of them).
pub(crate) fn note_on_saved(id: Option<String>) {
    *ON_SAVED.lock().unwrap_or_else(|e| e.into_inner()) = id;
}

/// Whether the companion is running on a saved provider that is no longer saved. Only then: a
/// companion on Yantrik models reaches providers through the gateway, which checks every call.
pub(crate) fn primary_gone(home: &Path, saved: &crate::wire::settings::ProviderStore) -> bool {
    if companion_on_gateway(home) {
        return false;
    }
    let on = ON_SAVED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    on.is_some_and(|id| !saved.entries.iter().any(|e| e.id == id))
}

/// Whether the companion was stopped (its provider removed) and nothing has put it on a provider
/// since. What the screens read so that none of them names a destination that gets nothing:
/// config.yaml's address is the fallback of the card and the composer, and while stopped it is
/// not where the companion sends.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Whether a reload has put the companion on a provider since it started or was last stopped:
/// Yantrik models, a saved provider or Settings' own fields. Every one of them goes through
/// `CompanionBridge::reload_llm`, so this is the bridge's own knowledge of what it armed.
static ARMED: AtomicBool = AtomicBool::new(false);

/// Whether the provider the companion was last put on is the gateway (Yantrik models). Its file
/// alone does not say: "Use for the companion" reloads it onto a saved provider at once and
/// leaves the file, so until the next start it answers from that provider while the file still
/// names Yantrik models.
static ON_GATEWAY: AtomicBool = AtomicBool::new(false);

/// The companion was stopped (`CompanionBridge::stop_llm`).
pub(crate) fn note_stopped() {
    STOPPED.store(true, Ordering::SeqCst);
    ARMED.store(false, Ordering::SeqCst);
    ON_GATEWAY.store(false, Ordering::SeqCst);
}

/// A reload put the companion on a provider of this kind (`CompanionBridge::reload_llm`): it is
/// not stopped, and it is behind the gateway only when the kind is the gateway's.
pub(crate) fn note_running_on(provider_type: &str) {
    STOPPED.store(false, Ordering::SeqCst);
    ARMED.store(true, Ordering::SeqCst);
    ON_GATEWAY.store(is_gateway_kind(provider_type), Ordering::SeqCst);
}

/// Whether a reload of this kind puts the companion behind the gateway: only the one
/// [`reload_with`] makes from its file does.
pub(super) fn is_gateway_kind(provider_type: &str) -> bool {
    provider_type == super::GATEWAY_ID
}

/// Whether the companion's calls go through the gateway now: the last reload put it there and
/// nothing has stopped it since. What `gateway::companion_is_kept_for_asked` asks, so a companion
/// answering from a provider of its own goes on learning whatever its file says.
pub(crate) fn armed_on_gateway() -> bool {
    ON_GATEWAY.load(Ordering::SeqCst)
}

/// Whether a reload has put the companion on a provider and nothing has stopped it since.
pub(crate) fn is_armed() -> bool {
    ARMED.load(Ordering::SeqCst)
}

/// Whether the companion is stopped, with no provider.
pub(crate) fn is_stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

/// What the companion runs on when it has no provider: every turn is refused here with
/// [`yantrik_ml::Stopped`], and nothing leaves the machine. It holds no address and no key.
pub(crate) struct NoProvider;

impl yantrik_ml::LLMBackend for NoProvider {
    fn chat(&self, _: &[yantrik_ml::ChatMessage], _: &yantrik_ml::GenerationConfig, _: Option<&[Value]>) -> anyhow::Result<yantrik_ml::LLMResponse> {
        Err(yantrik_ml::Stopped.into())
    }

    fn chat_streaming(&self, _: &[yantrik_ml::ChatMessage], _: &yantrik_ml::GenerationConfig, _: Option<&[Value]>, _: &mut dyn FnMut(&str)) -> anyhow::Result<yantrik_ml::LLMResponse> {
        Err(yantrik_ml::Stopped.into())
    }

    fn count_tokens(&self, text: &str) -> anyhow::Result<usize> {
        Ok(text.len() / 4)
    }

    fn backend_name(&self) -> &str {
        yantrik_ml::STOPPED_BACKEND
    }
}

/// The worker's side of `StopLLM`, run in order behind the turn that was running. The backend was
/// already cut when the button was pressed (`CompanionBridge::stop_llm`); this takes the stopped
/// backend out of the companion: no address, no key, and one that refuses every call. The switch
/// is released too, so it holds no backend and no key once the stop is applied, whatever order the
/// commands came in. Its epoch stays: a reload asked for after the press is still wanted.
pub(crate) fn stop(
    companion: &mut yantrik_companion::CompanionService,
    online: &std::sync::atomic::AtomicBool,
    switch: &yantrik_ml::LlmSwitch,
) {
    tracing::info!("the stopped backend is out of the companion");
    switch.release();
    companion.config.llm.api_base_url = None;
    companion.config.llm.api_key = None;
    companion.swap_llm(Arc::new(NoProvider));
    online.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// Put the companion on the provider from Settings' own fields (nothing saved is primary): it no
/// longer runs on a saved provider, so none is noted.
pub(crate) fn reload_config(bridge: &CompanionBridge, base_url: String, key: Option<String>, model: String) {
    note_on_saved(None);
    bridge.reload_llm("api".into(), base_url, key, model);
}

/// The way back, and "stop using the saved provider": put the companion on config.yaml's own
/// address and model (`ai_status::config_target`) with its key. False, and nothing sent, when
/// config.yaml names no address.
pub(crate) fn put_back_on_config(bridge: &CompanionBridge) -> bool {
    let (url, model) = crate::wire::ai_status::config_target();
    if url.trim().is_empty() {
        return false;
    }
    reload_config(bridge, url, crate::wire::ai_status::config_key(), model);
    true
}

/// The saved provider the companion ran on is gone. Stopped first, now and in this thread, so the
/// removed provider's key is out of the companion whatever follows; only then moved onto the
/// primary, when there is one. A move that cannot get its key leaves the companion stopped, not on
/// the removed provider. The channel keeps the order: a later `ReloadLLM` replaces the stop.
pub(crate) fn stop_then_move(bridge: &Arc<CompanionBridge>, primary: Option<&ProviderStoreEntry>) {
    note_on_saved(None);
    bridge.stop_llm();
    match primary {
        Some(primary) => crate::wire::provider_panel::reload_primary(bridge, primary),
        None => tracing::info!("the companion has no provider: it is stopped, not left on a removed one"),
    }
}

/// Put the companion on what its file says, or back on the primary provider when there is none,
/// or on no provider at all when there is no primary either.
pub(crate) fn reload(home: &Path) {
    let Some(bridge) = BRIDGE.get() else { return };
    reload_with(bridge, home);
}

pub(crate) fn reload_with(bridge: &Arc<CompanionBridge>, home: &Path) {
    match read(home) {
        Some((base, model, token)) => {
            tracing::info!(model = %model, "the companion uses Yantrik models");
            note_on_saved(None);
            bridge.reload_llm(super::GATEWAY_ID.into(), base, Some(token), model);
        }
        None => match crate::wire::settings::ProviderStore::load().primary() {
            Some(primary) => crate::wire::provider_panel::reload_primary(bridge, primary),
            None => stop_then_move(bridge, None),
        },
    }
}

impl Handoff for Companion {
    fn harness(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Yantrik Companion"
    }

    fn files(&self, home: &Path) -> Vec<PathBuf> {
        vec![file(home)]
    }

    fn unit(&self) -> Option<&'static str> {
        None
    }

    fn plan(&self, _home: &Path, _provider: &ProviderStoreEntry) -> Result<Plan, String> {
        Err("The built-in companion runs on the primary provider under AI & Intelligence".into())
    }

    /// Its file's `model`, while its `base_url` is the gateway's.
    fn asks_gateway_for(&self, home: &Path) -> Option<String> {
        let (base_url, model, _) = read(home)?;
        (super::is_gateway(&base_url) && !model.trim().is_empty()).then(|| model.trim().to_string())
    }

    fn plan_gateway(&self, home: &Path, offer: &Offer) -> Result<Plan, String> {
        let text = serde_json::to_string_pretty(&json!({ "base_url": offer.base_url(), "model": yantrik_gateway::PICKED, "api_key": offer.token.0 }))
            .map_err(|e| e.to_string())?;
        Ok(super::gateway_plan(
            self,
            offer,
            vec![Write { path: file(home), content: format!("{text}\n"), what: "the model it runs on and its gateway token".into() }],
        ))
    }
}
