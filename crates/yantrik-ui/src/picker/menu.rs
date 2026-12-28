//! What the picker's menus list, from what is known. Pure: the catalogue, the accounts, the
//! consent, the minds and the choice are handed in, and every row and every reason comes out.

use yantrik_ml::model_caps::ModelCaps;

use crate::ai_accounts::{account::Account, consent::Consent, store::Catalogue};
use crate::harness_catalogue::State;

/// A mind in the Mind menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MindRow {
    pub id: String,
    pub name: String,
    pub words: String,
    pub selectable: bool,
    pub current: bool,
}

/// A mind as the menu needs it: attached ones from the host, the rest from the Harnesses list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MindSeen {
    pub id: String,
    pub name: String,
    pub attached: bool,
    pub active: bool,
    /// The catalogue key (e.g. "not_installed" or "ready") when unattached.
    pub state: String,
    /// Pointed at the gateway (Use Yantrik models).
    pub on_gateway: bool,
    /// Keeps a memory of the person, so it sends private context.
    pub private_context: bool,
    /// The built-in companion: what it runs on is the desktop's own configuration, so the menus
    /// say it ("192.168.1.5:8080 · qwen3.8"), from `runs_on`, the one place it is resolved.
    /// `None` for every other mind; "" when nothing is set up for it.
    pub builtin_runs_on: Option<String>,
    /// The tokens of the first request this mind sends (`request_tokens` in its manifest), 0 when
    /// it declares none: a model whose provider takes fewer is marked too small for it (#1519).
    pub request_need: u64,
}

impl MindSeen {
    /// What it answers with, in the menus' words: "Yantrik models", the built-in companion's own
    /// endpoint, or "its own models" for a mind whose provider the desktop cannot see.
    pub fn runs_on_words(&self) -> String {
        match (&self.builtin_runs_on, self.on_gateway) {
            (_, true) => "Yantrik models".into(),
            (Some(line), false) if line.is_empty() => "nothing set up".into(),
            (Some(line), false) => line.clone(),
            (None, false) => "its own models".into(),
        }
    }
}

/// The picker and the start decision both receive State::key() from the catalogue.
/// Only an installed Yantrik Mind can be chosen before it attaches.
pub fn starts_when_chosen(id: &str, state: &str) -> bool {
    id == crate::memory_grants::FIRST_PARTY_MIND
        && [State::Ready.key(), State::Failed.key(), State::Starting.key()].contains(&state)
}

/// `locked`: whether that mind's key is in a vault that is shut, so it cannot answer whatever its state.
pub fn mind_rows(minds: &[MindSeen], locked: impl Fn(&str) -> bool) -> Vec<MindRow> {
    let mut rows: Vec<MindRow> = minds
        .iter()
        .map(|m| MindRow {
            id: m.id.clone(),
            name: m.name.clone(),
            words: match (m.active, m.attached) {
                (true, _) | (_, true) if locked(&m.id) => super::status::KEYS_LOCKED.to_string(),
                (true, _) => format!("answering · {}", m.runs_on_words()),
                (false, true) => format!("ready · {}", m.runs_on_words()),
                (false, false) if starts_when_chosen(&m.id, &m.state) => "Off. Starts when you choose it".to_string(),
                (false, false) => format!("{} · set it up in Settings", m.state.replace('_', " ")),
            },
            selectable: m.attached || starts_when_chosen(&m.id, &m.state),
            current: m.active,
        })
        .collect();
    // The ones that can answer first, the one answering first of all.
    rows.sort_by_key(|r| (!r.current, !r.selectable));
    rows
}

/// A row of the Model menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRow {
    /// "header", "model", "note", "banner" or "action".
    pub kind: &'static str,
    pub id: String,
    pub name: String,
    pub detail: String,
    pub disabled: bool,
    pub reason: String,
    /// The screen that fixes it, as an id (`FIX_AI_ACCOUNTS`, `FIX_MINDS`), or "": what a press of
    /// the row carries. Typed, never read back out of `reason`'s words.
    pub fix: &'static str,
    pub current: bool,
}

impl ModelRow {
    fn header(name: &str) -> ModelRow {
        ModelRow { kind: "header", id: String::new(), name: name.to_uppercase(), detail: String::new(), disabled: false, reason: String::new(), fix: "", current: false }
    }
    /// The menu's header: what holds every model back.
    pub(super) fn banner(text: String) -> ModelRow {
        ModelRow { kind: "banner", id: String::new(), name: text, detail: String::new(), disabled: false, reason: String::new(), fix: "", current: false }
    }
    /// The header's one press; `id` is the action (`super::blocked`).
    pub(super) fn action(id: &str, label: String, fix: &'static str) -> ModelRow {
        ModelRow { kind: "action", id: id.into(), name: label, detail: String::new(), disabled: false, reason: String::new(), fix, current: false }
    }
    fn note(text: String) -> ModelRow {
        ModelRow { kind: "note", id: String::new(), name: text, detail: String::new(), disabled: false, reason: String::new(), fix: "", current: false }
    }
}

/// "thinks · sees images · 131K context · no tools".
pub fn caps_words(caps: &ModelCaps) -> String {
    let mut parts = Vec::new();
    if caps.thinks() {
        parts.push("thinks".to_string());
    }
    if caps.vision {
        parts.push("sees images".to_string());
    }
    if caps.context >= 1_000_000 {
        parts.push(format!("{}M context", caps.context / 1_000_000));
    } else if caps.context >= 1_000 {
        parts.push(format!("{}K context", caps.context / 1_000));
    }
    if !caps.tools {
        parts.push("no tools".to_string());
    }
    parts.join(" · ")
}

/// Why a mind cannot use a model of an account: the kind, which is what decides whether the
/// Model menu says it once at the top ([`super::blocked`]) or on each row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The mind keeps its own models.
    OwnModels,
    /// Private mode, and the account is not on this machine or network.
    PrivateMode,
    /// The mind sends private context and the person has not allowed this account to get it.
    SharingOff,
    MissingPrivateModel,
}

/// The ids of the screens a press of a held-back row can open.
pub const FIX_AI_ACCOUNTS: &str = "ai-accounts";
pub const FIX_MINDS: &str = "minds";

impl Why {
    /// The screen that fixes it ("" when none does: Private mode is switched off elsewhere).
    pub fn fix(self) -> &'static str {
        match self {
            Why::OwnModels => FIX_MINDS,
            Why::PrivateMode => "",
            Why::SharingOff | Why::MissingPrivateModel => FIX_AI_ACCOUNTS,
        }
    }

    /// The sentence, for `mind` and `account`; `lane_set`: a private lane is already kept.
    pub fn words(self, mind: &MindSeen, account: &Account, lane_set: bool) -> String {
        match self {
            Why::OwnModels => match &mind.builtin_runs_on {
                Some(_) => format!("{} runs on {}. Use Yantrik models (Settings → Minds) to pick here.", mind.name, mind.runs_on_words()),
                None => format!("{} uses its own models. Use Yantrik models (Settings → Minds) to pick here.", mind.name),
            },
            Why::PrivateMode => "Private mode: only models on this machine or network.".into(),
            Why::MissingPrivateModel => "This account needs a private model. Choose one in AI accounts first.".into(),
            Why::SharingOff if lane_set => format!("Allow sharing with {} in AI accounts, or choose your private lane for it there.", account.name),
            Why::SharingOff => format!("Set up a private lane, or allow sharing with {} in AI accounts.", account.name),
        }
    }
}

/// Why `mind` cannot use a model of `account`, or `None` when it can.
pub fn why(mind: &MindSeen, account: &Account, consent: &Consent, private_mode: bool, j: &crate::gateway::forwards::Judged) -> Option<Why> {
    if !mind.on_gateway {
        return Some(Why::OwnModels);
    }
    if private_mode && (!account.local || j.forwards) {
        return Some(Why::PrivateMode);
    }
    if mind.private_context && !j.unasked && j.sharing.unwrap_or_else(|| crate::gateway::sharing(account, consent)) == crate::ai_accounts::consent::Sharing::Off {
        return Some(Why::SharingOff);
    }
    None
}

/// Speech, safety and embedding endpoints do not take chat turns.
pub(crate) fn chat_model(id: &str) -> bool {
    let name = id.to_ascii_lowercase().replace('_', "-");
    !["whisper", "orpheus", "embed", "prompt-guard", "llama-guard", "safeguard",
      "moderation", "text-to-speech", "transcribe", "rerank"].iter().any(|s| name.contains(s))
        && !name.split(['-', '/', ':']).any(|part| matches!(part, "tts" | "asr" | "guard"))
}

pub(super) fn uses_lane(mind: &MindSeen, a: &Account, consent: &Consent, j: &crate::gateway::forwards::Judged) -> bool {
    mind.private_context && (!a.local || j.forwards) && !j.unasked
        && j.sharing.unwrap_or_else(|| consent.sharing_for(a)) == crate::ai_accounts::consent::Sharing::Lane
}

/// The menu can offer a local confirmation for switching and sharing.
/// Agent actions continue to use the stricter rule without that exception.
pub(crate) fn held_for_press(mind: &MindSeen, a: &Account, consent: &Consent, private: bool,
    j: &crate::gateway::forwards::Judged, lane_set: bool) -> Option<Why> {
    if private && (!a.local || j.forwards) { return Some(Why::PrivateMode); }
    if !mind.on_gateway && crate::provider_handoff::adapter_for(&mind.id).is_none() { return Some(Why::OwnModels); }
    if !lane_set && uses_lane(mind, a, consent, j) { return Some(Why::MissingPrivateModel); }
    if a.trains_on_prompts && mind.private_context && consent.sharing_for(a) == crate::ai_accounts::consent::Sharing::Off {
        return Some(Why::SharingOff);
    }
    None
}

/// Whether a model matches what was typed in the search: every word, in its name, id or account.
fn matches(query: &str, haystack: &str) -> bool {
    let hay = haystack.to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

/// The Model menu: recent picks first, then each account's models under its name; models the
/// mind cannot use disabled with the reason. `query` narrows it.
#[allow(clippy::too_many_arguments)]
pub fn model_rows(
    mind: &MindSeen,
    catalogue: &Catalogue,
    accounts: &[Account],
    consent: &Consent,
    private_mode: bool,
    current: &str,
    recent: &[String],
    query: &str,
) -> Vec<ModelRow> {
    let mut out = Vec::new();
    let add = || ModelRow::action("add-account", "Add an account\u{2026}".into(), "add-account");
    if catalogue.models().next().is_none() {
        return vec![add()];
    }
    let blocker = super::blocked::private_only(catalogue, accounts, private_mode);
    if blocker {
        out.push(ModelRow::banner("Private mode is on. Choose a model on this computer or your network.".into()));
    }
    let lane_set = crate::ai_accounts::consent::lane(consent, accounts).is_some();
    let answers = crate::ai_accounts::forwarded::load(&crate::ai_accounts::forwarded::path());
    let row = |m: &crate::ai_accounts::models::CatalogueModel, a: &Account| {
        let j = crate::gateway::forwards::listed(a, m, &answers);
        let held = held_for_press(mind, a, consent, private_mode, &j, lane_set);
        let said = held.map(|w| match w {
            _ if blocker => String::new(),
            Why::SharingOff if a.trains_on_prompts => "This service may train on messages. Set up a private model in AI accounts.".into(),
            _ => w.words(mind, a, lane_set),
        });
        let room = crate::gateway::accounts::room_for(a, &m.model);
        let small = held.is_none() && crate::harness_request::too_small(mind.request_need, &room);
        let said = if small { Some(crate::harness_request::too_small_words(&mind.name, mind.request_need, &room)) } else { said };
        ModelRow {
            kind: "model",
            id: m.id.clone(),
            name: m.name.clone(),
            detail: [a.name.clone(), caps_words(&m.caps), if j.unasked { "asks you first".into() } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            disabled: held.is_some() || (small && !crate::harness_request::keeps_the_pick(&mind.id)),
            reason: said.unwrap_or_default(),
            fix: held.map(Why::fix).unwrap_or(""),
            current: m.id == current,
        }
    };
    let find = |id: &str| {
        let m = catalogue.find(id).filter(|m| chat_model(&m.model))?;
        let a = accounts.iter().find(|a| a.id == m.account)?;
        Some((m, a))
    };
    let searching = !query.trim().is_empty();
    if !searching {
        let recent: Vec<_> = recent.iter().filter_map(|id| find(id)).take(super::choices::RECENT).collect();
        if !recent.is_empty() {
            out.push(ModelRow::header("Recent"));
            out.extend(recent.into_iter().map(|(m, a)| row(m, a)));
        }
    }
    for group in &catalogue.accounts {
        let Some(a) = accounts.iter().find(|a| a.id == group.account) else { continue };
        let models: Vec<_> = group
            .models
            .iter()
            .filter(|m| chat_model(&m.model))
            .filter(|m| !searching || matches(query, &format!("{} {} {}", m.name, m.id, a.name)))
            .collect();
        if models.is_empty() {
            continue;
        }
        out.push(ModelRow::header(&a.name));
        out.extend(models.into_iter().map(|m| row(m, a)));
    }
    if searching && !out.iter().any(|r| r.kind == "model") {
        out.push(ModelRow::note(format!("No model matches \u{201c}{}\u{201d}.", query.trim())));
    }
    out.push(add());
    out
}
