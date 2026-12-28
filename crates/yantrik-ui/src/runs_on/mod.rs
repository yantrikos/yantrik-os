//! What runs on what: for every mind on this desktop, the provider and model it runs on, where
//! that is set, and how the desktop knows. One answer, used by every surface that says it.
//!
//! VM 520, the day this was written: the Minds panel and Accounts said Claude was ACTIVE while no
//! mind ran on it, Ollama Cloud ran five of the six minds and showed nowhere, and the AI page
//! showed an endpoint above "No AI providers configured". Each surface had worked it out on its
//! own. They all ask here now, and every claim names its source.
//!
//! What may be read, and what never is:
//! - the built-in companion: the address the AI page already resolves (`ai_status::target`), a
//!   saved provider or config.yaml;
//! - a mind on this desktop's gateway (its handoff marker says so): what the gateway would do with
//!   its next call, decided by the gateway's own routing over the person's pick (`GatewayFact`).
//!   Such a mind asks for "picked" and cannot say where that goes; the desktop can.
//! - every other mind: only what it said about itself when it attached (`detail`). A mind's own
//!   settings are its own: the Mind's live under another account, and a harness's hold its key.
//!   So those rows say "its own settings" and "as it reported", never more than was said.
//! - a vendor sign-in: no mind here runs on one (no shipped harness takes a sign-in). The summary
//!   says so; when one does, the mind's row will name the account.

pub mod identity;
mod plain;

#[cfg(test)]
pub(crate) mod tests;

use identity::ProviderRef;

/// What the attached minds said about themselves (from the harness host's list).
#[derive(Clone, Debug, PartialEq)]
pub struct MindFact {
    pub id: String,
    pub name: String,
    /// The mind's own line, as it attached. Never parsed for anything but provider and model.
    pub detail: Option<String>,
    pub answering: bool,
    pub builtin: bool,
    /// When the mind is wired to this desktop's gateway: where the gateway sends its calls now.
    /// `None` for a mind with its own provider, whose own words are all there is.
    pub gateway: Option<GatewayFact>,
}

/// Where this desktop's gateway sends a mind's calls, as the gateway decides it
/// (`yantrik_gateway::server::route_call` over the person's one pick, consent and Private mode).
#[derive(Clone, Debug, PartialEq)]
pub enum GatewayFact {
    /// It forwards them to this account's address and model.
    Sends {
        /// The account as the person reads it ("Ollama Cloud", "Custom"): the one name every face
        /// uses for it. Empty when no account is known by that id; the address names it then.
        account: String,
        /// The account's address, as it is set up.
        base_url: String,
        /// The account's provider type ("custom", "litellm", "ollama"): names a proxy as one.
        provider_kind: String,
        model: String,
        /// The private lane, in place of the account the pick names: the person keeps private
        /// context on this computer for that account.
        lane: bool,
    },
    /// Nothing is picked, and nothing usable is there to pick.
    NoPick,
    /// Nothing is picked, and nothing is usable because sharing is off for every account (#1042).
    NoneShared,
    /// The gateway refuses the call, so nothing is sent: its refusal's code and sentence.
    Refused { code: String, message: String },
}

/// What the built-in companion is pointed at: the AI page's own answer.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CompanionFact {
    pub base_url: String,
    pub model: String,
    /// Where that is set: "config.yaml" or "saved provider".
    pub source: String,
    /// The saved provider's name, when it is one.
    pub provider_name: String,
    /// How the companion reaches its model: config.yaml's `llm.backend`, or the API when a saved
    /// provider is primary (Settings applies one as an API backend).
    pub backend: Backend,
    /// Where it turns when that fails, already said ("Ollama at localhost:8341", "llama.cpp in
    /// this process"): config.yaml's `llm.fallback` or a saved fallback provider. `None` when
    /// there is no fallback.
    pub fallback: Option<String>,
    /// What the endpoint was set up as: a saved provider's type ("litellm", "ollama"), or
    /// config.yaml's `llm.backend` name. Lets a proxy on a port the catalogue does not know be
    /// named as one.
    pub provider_kind: String,
}

/// How the built-in companion reaches its model: the split `bridge::build_companion` makes when it
/// builds the backend, by the same two predicates (`Backend::of`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Backend {
    /// An HTTP API at `base_url`: Ollama, vLLM, a cloud provider, a proxy.
    #[default]
    Api,
    /// A model loaded into this process (candle, llama.cpp): nothing goes over the network.
    InProcess,
    /// The Claude Code CLI, which sends what it is given to Anthropic whatever the URL says.
    ClaudeCli,
}

impl Backend {
    /// What `bridge::build_companion` builds from this config, decided by the predicates it
    /// decides by — `is_claude_cli_backend` first, then `is_api_backend` — so a spelling the
    /// bridge reads as an API ("Candle", " llamacpp") is an API here too and never "in process"
    /// (security review of #648, H1(b)).
    pub fn of(llm: &yantrik_companion::config::LLMConfig) -> Self {
        if llm.is_claude_cli_backend() {
            Backend::ClaudeCli
        } else if llm.is_api_backend() {
            Backend::Api
        } else {
            Backend::InProcess
        }
    }
}

/// An address as it was seen: "Ollama at localhost:11434", "Ollama at 127.0.0.1:11434" (a local
/// runtime by its default port on this machine), "Ollama Cloud", "10.0.0.2:8000, on this
/// network". The words a destination or a fallback is named in.
pub fn seen_at(base_url: &str) -> String {
    let host = identity::shown_host(base_url);
    match identity::from_url(base_url) {
        ProviderRef::Known(p) if p.kind == yantrik_ml::ProviderKind::Local => format!("{} at {host}", p.display_name),
        ProviderRef::Known(p) => p.display_name.to_string(),
        ProviderRef::Local(h) if identity::is_loopback(&h) => match local_by_port(&h) {
            Some(p) => format!("{} at {h}", p.display_name),
            None => h,
        },
        ProviderRef::Local(h) => format!("{h}, on this network"),
        ProviderRef::Custom(h) if h.is_empty() => "a service you set up".to_string(),
        ProviderRef::Custom(h) => h,
        ProviderRef::NotReported => "an address not known".to_string(),
    }
}

/// The local runtime whose default port a loopback address is on: 127.0.0.1:11434 is Ollama's,
/// 127.0.0.1:4000 LiteLLM's. The catalogue matches local runtimes by their exact default host
/// (`localhost:11434`), so the same daemon reached by its IP was only an address.
fn local_by_port(host: &str) -> Option<&'static yantrik_ml::ProviderDescriptor> {
    let port = host.rsplit_once(':').map(|(_, p)| p)?;
    yantrik_ml::KNOWN_PROVIDERS.iter().find(|p| {
        p.kind == yantrik_ml::ProviderKind::Local
            && identity::host(p.default_base_url).rsplit_once(':').map(|(_, q)| q) == Some(port)
    })
}

/// config.yaml's `llm.fallback`, as the destination line names it: "llama.cpp in this process", or
/// the address of the API it falls back to. Decided as `bridge` decides it: `llamacpp` exactly is
/// the embedded model, anything else an API.
pub fn fallback_label(backend: &str, api_base_url: Option<&str>) -> String {
    if backend == "llamacpp" {
        return "llama.cpp in this process".to_string();
    }
    match api_base_url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) => seen_at(url),
        None => "a fallback not known".to_string(),
    }
}

/// A provider that forwards what it is sent somewhere else, so an address on this machine is no
/// promise about where the words end up: a LiteLLM proxy — the catalogue's, one on LiteLLM's
/// port, or one set up as LiteLLM on any port — and a model that runs on Ollama's cloud
/// (`*-cloud` / `*:cloud`) through a daemon on this machine or this network.
pub(crate) fn forwards_elsewhere(provider: &ProviderRef, kind: &str, model: Option<&str>) -> Option<String> {
    let id = match provider {
        ProviderRef::Known(p) => Some(p.id),
        ProviderRef::Local(h) if identity::is_loopback(h) => local_by_port(h).map(|p| p.id),
        _ => None,
    };
    let kind = kind.trim().to_ascii_lowercase();
    if id == Some("litellm") || kind == "litellm" {
        return Some("a proxy that forwards it on".to_string());
    }
    let cloud_model = model.is_some_and(|m| {
        let m = m.trim().to_ascii_lowercase();
        let m = crate::ai_accounts::models::ollama_name(&m);
        m.ends_with("-cloud") || m.ends_with(":cloud")
    });
    let local = matches!(provider, ProviderRef::Local(_))
        || matches!(provider, ProviderRef::Known(p) if p.kind == yantrik_ml::ProviderKind::Local);
    if cloud_model && (local || id == Some("ollama") || kind == "ollama") {
        return Some("Ollama Cloud".to_string());
    }
    None
}

/// Where a mind's provider is set.
#[derive(Clone, Debug, PartialEq)]
pub enum SetIn {
    /// /opt/yantrik/config.yaml, the machine's file.
    ConfigYaml,
    /// A provider saved in Settings → AI & Intelligence, by its name.
    SavedProvider(String),
    /// The mind's own settings, which the desktop does not read.
    OwnSettings,
    /// This desktop's gateway, by the person's pick.
    Gateway,
    /// Nothing is set: the companion has no address.
    Nowhere,
}

/// One mind and what it runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct RunsOn {
    pub id: String,
    pub name: String,
    pub answering: bool,
    pub builtin: bool,
    pub provider: ProviderRef,
    pub model: Option<String>,
    pub set_in: SetIn,
    /// The facts came from the mind's own words, not from a file the desktop read.
    pub reported: bool,
    /// How the companion reaches its model; `Api` for every attached mind.
    pub backend: Backend,
    /// The companion's fallback, said; `None` for every attached mind.
    pub fallback: Option<String>,
    /// The companion's address as the desktop read it; empty for every attached mind.
    pub base_url: String,
    /// What the companion's endpoint was set up as (`CompanionFact::provider_kind`), or the
    /// gateway account's provider type; empty for every other attached mind.
    pub provider_kind: String,
    /// The gateway account's display name (`GatewayFact::Sends::account`); empty for every other row.
    pub account: String,
    /// What the gateway does with its calls, for a mind on it (`SetIn::Gateway`).
    pub via_gateway: Option<Via>,
    /// The mind's own line as it attached ("Hermes 0.21.5 · picked"), for Details only.
    pub said: Option<String>,
}

/// What the gateway does with a mind's calls; the address and model are the row's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Via {
    /// Sends them to the row's `base_url` and `model`; `lane`: the private lane.
    Sends { lane: bool },
    NoPick,
    /// As [`Via::NoPick`], because sharing is off for every account.
    NoneShared,
    Refused { code: String, message: String },
}

/// What `destination()` says when the words certainly stay here.
pub(crate) const STAYS_HERE: &str = "Stays on this machine";

impl RunsOn {
    /// "Ollama Cloud · deepseek-v4.1-flash"; "provider not reported · deepseek-v4.1-flash";
    /// "Nothing set up" when the companion has no address.
    pub fn runs_on(&self) -> String {
        let model = self.model.as_deref().filter(|m| !m.is_empty());
        let with_model = |what: &str| model.map_or(what.to_string(), |m| format!("{what} \u{b7} {m}"));
        match self.backend {
            Backend::ClaudeCli => return with_model("Anthropic (Claude CLI)"),
            Backend::InProcess => return with_model("This machine, in process"),
            Backend::Api => {}
        }
        if self.set_in == SetIn::Nowhere {
            return "Nothing set up".to_string();
        }
        match &self.via_gateway {
            Some(Via::NoPick | Via::NoneShared) => return "No model picked yet".to_string(),
            Some(Via::Refused { code, .. }) if code == "not_asked_yet" => return "Yantrik asks you first".into(),
            Some(Via::Refused { .. }) => return "Nothing is sent: the gateway refuses it".to_string(),
            _ => {}
        }
        match &self.model {
            Some(m) if !m.is_empty() => format!("{} \u{b7} {m}", self.provider.label()),
            _ => self.provider.label(),
        }
    }

    /// Where it is set, and how the desktop knows: "its own settings · as it reported";
    /// "/opt/yantrik/config.yaml"; "your saved provider “AIG”".
    pub fn source(&self) -> String {
        let place = match &self.set_in {
            SetIn::ConfigYaml => "set in /opt/yantrik/config.yaml".to_string(),
            SetIn::SavedProvider(name) => format!("your saved provider \u{201c}{name}\u{201d}"),
            SetIn::OwnSettings => "its own settings".to_string(),
            SetIn::Gateway => "set by this desktop".to_string(),
            SetIn::Nowhere => "add a provider under Providers".to_string(),
        };
        if self.reported {
            format!("{place} \u{b7} as it reported")
        } else {
            place
        }
    }

    /// Whether this model certainly stays on this machine: the one line `destination()` says
    /// "Stays on this machine" for. Anything else, "Runs in this process" with a fallback included,
    /// may send the words elsewhere. Ask this, never the display summary.
    pub fn stays_here(&self) -> bool {
        self.destination().starts_with(STAYS_HERE)
    }

    /// Where words typed to this mind go, for the row above the chat composer's Send:
    /// "Sends your message and conversation context to: Ollama Cloud · deepseek-v4.1-flash";
    /// "Stays on this machine · qwen3.5:9b". It says what leaves the machine (the message and the
    /// conversation sent with it; the composer carries no attachments) and to whom. Empty when the
    /// provider is not known: the line is an observed fact or nothing, never a guess (review of
    /// the UI overhaul by GPT-6 Astra, A).
    ///
    /// "Stays on this machine" is said for one thing only (security review of #648, H1): a model
    /// loaded into this process, with no fallback that could take the words elsewhere. An API is
    /// never "stays", loopback included — a daemon on this machine can forward what it is sent,
    /// and the desktop cannot see that it does not — so it is named as it was seen ("Ollama at
    /// 127.0.0.1:11434"), and a proxy or a cloud model behind it is named as forwarding.
    ///
    /// A mind on this desktop's gateway is said by where the gateway sends it, the account named
    /// as a configured provider is, "through this desktop's gateway"; or, when it refuses, that
    /// nothing is sent and why.
    pub fn destination(&self) -> String {
        let to = |whom: String| format!("Sends your message and conversation context to: {whom}");
        let model = self.model.as_deref().filter(|m| !m.is_empty());
        match &self.via_gateway {
            Some(Via::NoPick) => return "No model picked yet: nothing is sent".to_string(),
            Some(Via::NoneShared) => return "No model can be used yet: sharing is off for every account".to_string(),
            Some(Via::Refused { code, message }) => {
                return match code.as_str() {
                    "private_context_not_shared" => format!(
                        "Nothing is sent: what this Mind knows about you is not shared with the picked model's account. {message}"
                    ),
                    "not_asked_yet" => message.clone(),
                    "private_mode" => format!("Nothing is sent. {message}"),
                    _ => format!("Nothing is sent: the gateway refuses it. {message}"),
                }
            }
            Some(Via::Sends { lane }) => {
                let whom = if self.account.is_empty() { self.seen(model) } else { self.account.clone() };
                let said = format!("{whom} \u{b7} {}", model.unwrap_or("a model not known"));
                let lane = if *lane { ", your private lane" } else { "" };
                return to(format!("{said}{lane}, through this desktop's gateway"));
            }
            None => {}
        }
        let said = match (&self.backend, &self.provider) {
            // The CLI sends to Anthropic whatever address config.yaml also holds.
            (Backend::ClaudeCli, _) => to("Anthropic (Claude CLI)".to_string()),
            (Backend::InProcess, _) if self.fallback.is_none() => STAYS_HERE.to_string(),
            (Backend::InProcess, _) => "Runs in this process".to_string(),
            _ if self.set_in == SetIn::Nowhere => return String::new(),
            (_, ProviderRef::NotReported) => return String::new(),
            // A mind's own words ("ollama:qwen3.5:9b", "127.0.0.1:9000") could be about any
            // machine: the provider is named and no place is said for it.
            (_, provider) if self.reported => to(match provider {
                ProviderRef::Known(p) => p.display_name.to_string(),
                ProviderRef::Local(h) | ProviderRef::Custom(h) => h.clone(),
                ProviderRef::NotReported => return String::new(),
            }),
            _ => to(self.seen(model)),
        };
        let said = match model {
            Some(m) => format!("{said} \u{b7} {m}"),
            None => said,
        };
        match &self.fallback {
            Some(fb) => format!("{said} \u{b7} falls back to {fb}"),
            None => said,
        }
    }

    /// A configured address, said as it was seen, and as forwarding when it is a proxy or a cloud
    /// model behind a local daemon: "Ollama Cloud, through Ollama at 127.0.0.1:11434".
    fn seen(&self, model: Option<&str>) -> String {
        let seen = if self.base_url.is_empty() { self.provider.label() } else { seen_at(&self.base_url) };
        match forwards_elsewhere(&self.provider, &self.provider_kind, model) {
            Some(on) => format!("{on}, through {seen}"),
            None => seen,
        }
    }

    /// The word for its place in the chat: "Answering", "Built in", "Attached".
    pub fn state(&self) -> &'static str {
        if self.answering {
            "Answering"
        } else if self.builtin {
            "Built in"
        } else {
            "Attached"
        }
    }
}

/// Every mind and what it runs on: the answering one first, then the built-in companion, then the
/// rest by name. `minds` is the harness host's list; the built-in companion in it is described by
/// `companion` (its own `detail` is empty: its provider is the desktop's configuration).
pub fn resolve(minds: &[MindFact], companion: Option<&CompanionFact>) -> Vec<RunsOn> {
    let mut rows: Vec<RunsOn> = minds.iter().map(|m| one(m, companion)).collect();
    rows.sort_by(|a, b| {
        b.answering
            .cmp(&a.answering)
            .then(b.builtin.cmp(&a.builtin))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    rows
}

fn one(m: &MindFact, companion: Option<&CompanionFact>) -> RunsOn {
    let base = |provider, model, set_in, reported| RunsOn {
        id: m.id.clone(),
        name: m.name.clone(),
        answering: m.answering,
        builtin: m.builtin,
        provider,
        model,
        set_in,
        reported,
        backend: Backend::Api,
        fallback: None,
        base_url: String::new(),
        provider_kind: String::new(),
        account: String::new(),
        via_gateway: None,
        said: m.detail.clone().filter(|d| !d.trim().is_empty()),
    };
    // On the gateway, the gateway's answer is the fact, whatever the mind says (it says "picked").
    if let Some(g) = &m.gateway {
        return match g {
            GatewayFact::Sends { account, base_url, provider_kind, model, lane } => RunsOn {
                account: account.trim().to_string(),
                base_url: base_url.trim().to_string(),
                provider_kind: provider_kind.clone(),
                via_gateway: Some(Via::Sends { lane: *lane }),
                ..base(identity::from_url(base_url), Some(model.trim().to_string()).filter(|s| !s.is_empty()), SetIn::Gateway, false)
            },
            GatewayFact::NoneShared => RunsOn { via_gateway: Some(Via::NoneShared), ..base(ProviderRef::NotReported, None, SetIn::Gateway, false) },
            GatewayFact::NoPick => RunsOn { via_gateway: Some(Via::NoPick), ..base(ProviderRef::NotReported, None, SetIn::Gateway, false) },
            GatewayFact::Refused { code, message } => RunsOn {
                via_gateway: Some(Via::Refused { code: code.clone(), message: message.clone() }),
                ..base(ProviderRef::NotReported, None, SetIn::Gateway, false)
            },
        };
    }
    if m.builtin {
        return match companion {
            Some(c) if !c.base_url.trim().is_empty() || c.backend != Backend::Api => {
                let set_in = if c.source == "saved provider" {
                    SetIn::SavedProvider(c.provider_name.clone())
                } else {
                    SetIn::ConfigYaml
                };
                let model = Some(c.model.trim().to_string()).filter(|s| !s.is_empty());
                RunsOn {
                    backend: c.backend,
                    fallback: c.fallback.clone(),
                    base_url: c.base_url.trim().to_string(),
                    provider_kind: c.provider_kind.clone(),
                    ..base(identity::from_url(&c.base_url), model, set_in, false)
                }
            }
            _ => base(ProviderRef::NotReported, None, SetIn::Nowhere, false),
        };
    }
    let (provider, model) = m.detail.as_deref().map(identity::from_reported).unwrap_or((ProviderRef::NotReported, None));
    base(provider, model, SetIn::OwnSettings, true)
}

/// The sentences under the map: how many minds each provider runs, and how many do not say.
/// "Ollama Cloud runs 4 minds. 1 mind does not say what it runs on." Nothing is said about what
/// the minds do not run on: that was never computed, so it is not claimed. Empty when no row
/// names a provider.
pub fn summary(rows: &[RunsOn]) -> String {
    // Counted by the provider's words, not its address: the map above names no host, and two
    // services someone set up are said together, as what they are.
    let mut counts: Vec<(String, String, usize)> = Vec::new(); // key, label, minds
    for r in rows {
        if let Some(k) = plain::provider_words(&r.provider) {
            match counts.iter_mut().find(|(key, _, _)| *key == k) {
                Some(c) => c.2 += 1,
                None => counts.push((k.clone(), k, 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)));
    let mut parts: Vec<String> = counts
        .iter()
        .map(|(_, label, n)| format!("{label} runs {n} {}.", if *n == 1 { "mind" } else { "minds" }))
        .collect();
    let silent = rows
        .iter()
        .filter(|r| r.provider == ProviderRef::NotReported && !matches!(r.set_in, SetIn::Nowhere | SetIn::Gateway) && r.backend == Backend::Api)
        .count();
    if silent > 0 {
        parts.push(format!("{silent} {} not say what {} on.", if silent == 1 { "mind does" } else { "minds do" }, if silent == 1 { "it runs" } else { "they run" }));
    }
    parts.join(" ")
}

/// A provider the minds run on that is not saved in Settings, for the Providers list: so the list
/// never says "No AI providers configured" while minds plainly run on some.
#[derive(Clone, Debug, PartialEq)]
pub struct InUse {
    /// "Ollama Cloud", "Custom endpoint · aig.mycluster.cyou".
    pub label: String,
    /// The models the minds named, in order.
    pub models: Vec<String>,
    /// The minds that run on it.
    pub used_by: Vec<String>,
    /// Where it is set: "set in /opt/yantrik/config.yaml · used by the built-in companion", or
    /// "each mind keeps its own key in its own settings".
    pub where_set: String,
    /// What Add as provider fills in: the catalogue preset ("custom" for an address it does not
    /// know), the address when the desktop knows it, and the first model. Never a key.
    pub preset: String,
    pub base_url: String,
    pub model: String,
}

/// The providers in use that are not saved in Settings: everything `rows` names except what a
/// saved provider (by its address) already covers. The most-used first.
pub fn in_use_not_saved(rows: &[RunsOn], companion: Option<&CompanionFact>, saved_urls: &[String]) -> Vec<InUse> {
    let saved: Vec<String> = saved_urls.iter().filter_map(|u| identity::from_url(u).key()).collect();
    // key, entry, whether the companion's config.yaml address is one of its uses
    let mut out: Vec<(String, InUse, bool)> = Vec::new();
    for r in rows {
        let Some(key) = r.provider.key() else { continue };
        if saved.contains(&key) || matches!(r.set_in, SetIn::SavedProvider(_) | SetIn::Nowhere | SetIn::Gateway) {
            continue;
        }
        let i = match out.iter().position(|(k, _, _)| *k == key) {
            Some(i) => i,
            None => {
                let (preset, base_url) = match &r.provider {
                    ProviderRef::Known(p) => (p.id.to_string(), p.default_base_url.to_string()),
                    _ => ("custom".to_string(), String::new()),
                };
                let entry = InUse {
                    label: r.provider.label(),
                    models: Vec::new(),
                    used_by: Vec::new(),
                    where_set: String::new(),
                    preset,
                    base_url,
                    model: String::new(),
                };
                out.push((key, entry, false));
                out.len() - 1
            }
        };
        let (_, e, has_config) = &mut out[i];
        e.used_by.push(r.name.clone());
        if let Some(m) = r.model.as_ref().filter(|m| !m.is_empty()) {
            if !e.models.contains(m) {
                e.models.push(m.clone());
            }
        }
        if r.set_in == SetIn::ConfigYaml {
            *has_config = true;
            if let Some(c) = companion {
                e.base_url = c.base_url.clone();
            }
        }
    }
    let mut list: Vec<InUse> = out
        .into_iter()
        .map(|(_, mut e, has_config)| {
            e.model = e.models.first().cloned().unwrap_or_default();
            let others = e.used_by.len() - usize::from(has_config);
            e.where_set = match (has_config, others) {
                (true, 0) => "set in this computer\u{2019}s setup file \u{b7} used by the built-in companion".to_string(),
                (true, _) => "set in this computer\u{2019}s setup file for the built-in companion; the other minds keep their own key in their own settings".to_string(),
                (false, 1) => "kept in that mind's own settings, with its own key".to_string(),
                (false, _) => "each mind keeps its own key in its own settings".to_string(),
            };
            e
        })
        .collect();
    list.sort_by(|a, b| b.used_by.len().cmp(&a.used_by.len()).then(a.label.cmp(&b.label)));
    list
}
