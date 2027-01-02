//! The first run, wired to what is true (design/experience-final-2026-10-10.md, "First run,
//! minute by minute"; the screens are `onboarding_first_run.slint`).
//!
//! What this file decides, and nothing else draws:
//! - **The cards.** A few named cards, each with one plain line and its honest requirement, and
//!   behind them every provider the catalogue knows (`yantrik_ml::KNOWN_PROVIDERS`), never a
//!   shortened list. "On this computer" is a card only when a model is actually here (or the
//!   private-lane backend says one can be downloaded), and it says its size.
//! - **The check rows.** Not checked yet → Checking (started h:mm) → Passed / Needs attention:
//!   <reason>, from what each check returned. No percentage, no step counter pretending to know.
//! - **The model.** Connect account lists the account's models and the person chooses one;
//!   a recommendation is never saved by itself. After an explicit press the model is
//!   proven with a real answer, saved on the account, and made the one pick for every mind
//!   (`ai_accounts::onboarding::choose_model`, after the catalogue is listed again); a pick that
//!   did not take is said on screen, with Try again.
//! - **The sharing choice.** Share / Private lane / Off, recorded through #675's onboarding calls
//!   (`ai_accounts::onboarding`: `agree_to_share`, `keep_personal_things_on`).
//! - **"Can it answer?"** tests the active mind after the sharing choice and handover.
//!
//! The provider is chosen once: a choice made through these screens in the installer (carried to
//! the new home in `first-run.json`) skips "Who should do the thinking?" and "What your minds
//! share" at first boot. A provider merely present (the `--with-llm` image's own account) does not.
//!
//! The checks behind [`Proofs`] are real for the built-in companion (wire/onboarding_proofs.rs),
//! and a check that cannot run is not shown at all. What is not built yet sits behind [`Lane`]
//! (browser sign-in and a downloadable local model), whose stub, marked `STUB(#…)`, offers
//! nothing it cannot do.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use yantrik_ml::{ProviderDescriptor, ProviderKind, KNOWN_PROVIDERS};

use crate::app_context::AppContext;
use crate::wire::onboarding_nearby::Found;
use crate::wire::provider_catalogue::auth_type_for;
use crate::wire::settings::{ProviderStore, ProviderStoreEntry};
use crate::{App, FirstRunCheck, FirstRunMind, FirstRunModel, FirstRunProvider, TextScale};

// ── The cards ──────────────────────────────────────────────────────────────────────────────

/// The named accounts, in the order shown, after what already works for the person (a model found
/// here or on the network, the one on this computer, the free one). Everything else is one press
/// away, under "Show every provider".
const FEATURED: [&str; 6] = ["anthropic", "openai", "gemini", "deepseek", "openrouter", "nvidia-nim"];

/// The free choice for someone with no account: a free tier the gateway knows
/// (`yantrik_ml::provider::pool::tiers::FREE_TIERS`), that does not train on what it is sent.
const FREE: &str = "groq";

/// The bundled model the ISO puts on the machine (deploy/yantrik-os/build-debian-iso.sh), served
/// by llama-server on the loopback port below.
const LOCAL_MODEL_DIR: &str = "/opt/yantrik/models/llm";
const LOCAL_ENDPOINT: &str = "http://127.0.0.1:8341/v1";
const THIS_COMPUTER: &str = "this-computer";
/// Settings, and its Harnesses section (wire/harness.rs), where Add another mind goes.
/// The first run's screen, which is also the chooser "Choose a mind" opens (#1989).
const FIRST_RUN_SCREEN: i32 = 2;
const SETTINGS_SCREEN: i32 = 7;
const HARNESSES_SECTION: i32 = 8;

/// A model on this machine, or one the private-lane backend can download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModel {
    pub bytes: u64,
    /// On the disk now; otherwise downloadable.
    pub present: bool,
}

/// What a person sees on a card. `Card` → `FirstRunProvider` is a field-for-field copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub line: String,
    pub needs: String,
    pub group: String,
    pub key_placeholder: String,
    pub browser_sign_in: bool,
    pub key_help: bool,
    /// "Recommended: …" with its reason, on the one card the screen leads with; else empty.
    pub recommended: String,
    /// What the person should know before choosing it, said on the card: where a model on another
    /// computer sends their conversations. Empty on the rest.
    pub caution: String,
}

/// The name on the card. Anthropic's models are known by their own name.
fn card_name(p: &ProviderDescriptor) -> String {
    match p.id {
        "anthropic" => "Claude".into(),
        _ => p.display_name.into(),
    }
}

/// The one plain line for the named cards; the catalogue's own description for the rest.
fn plain_line(p: &ProviderDescriptor) -> String {
    match p.id {
        "anthropic" => "online, careful with words".into(),
        "openai" => "online, a good all-rounder".into(),
        "gemini" => "online, reads long documents".into(),
        "deepseek" => "online, strong at reasoning, low cost".into(),
        "openrouter" => "online, one account for many models".into(),
        "nvidia-nim" => "online, many open models".into(),
        _ if p.kind == ProviderKind::Local => "on a computer you run it on".into(),
        _ => p.description.trim_end_matches('.').into(),
    }
}

/// The honest requirement. A cloud needs an account with its maker; a runtime the person hosts
/// needs to be running; neither is disguised as effortless.
fn needs(p: &ProviderDescriptor) -> String {
    match p.kind {
        ProviderKind::Local => format!("needs {} running on this computer or your network", p.short_name),
        _ if p.key_placeholder.is_empty() => "needs no key".into(),
        _ => {
            let who = match p.id {
                "anthropic" => "Anthropic",
                "gemini" => "Google",
                "nvidia-nim" => "NVIDIA",
                _ => p.display_name,
            };
            let a = if who.starts_with(['A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };
            format!("needs {a} {who} account")
        }
    }
}

/// Where the provider shows a person their key. Only pages known to exist; a provider without
/// one gets no "Show me where to find it" rather than a guess.
pub fn key_page(id: &str) -> Option<&'static str> {
    Some(match id {
        "anthropic" => "https://console.anthropic.com/settings/keys",
        "openai" => "https://platform.openai.com/api-keys",
        "gemini" => "https://aistudio.google.com/apikey",
        "deepseek" => "https://platform.deepseek.com/api_keys",
        "openrouter" => "https://openrouter.ai/settings/keys",
        "nvidia-nim" => "https://build.nvidia.com/settings/api-keys",
        "groq" => "https://console.groq.com/keys",
        "mistral" => "https://console.mistral.ai/api-keys",
        "huggingface" => "https://huggingface.co/settings/tokens",
        "together" => "https://api.together.ai/settings/api-keys",
        "cohere" => "https://dashboard.cohere.com/api-keys",
        "ollama-cloud" => "https://ollama.com/settings/keys",
        _ => return None,
    })
}

/// Gigabytes, one decimal, the way a person reads a download: "2.5 GB".
pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

fn card(p: &ProviderDescriptor, lane: &dyn Lane) -> Card {
    Card {
        id: p.id.into(),
        name: card_name(p),
        line: plain_line(p),
        needs: needs(p),
        group: match p.kind {
            ProviderKind::Cloud => "cloud",
            ProviderKind::Aggregator => "aggregator",
            ProviderKind::Local => "local",
        }
        .into(),
        key_placeholder: p.key_placeholder.into(),
        browser_sign_in: lane.browser_sign_in(p.id),
        key_help: key_page(p.id).is_some(),
        recommended: String::new(),
        caution: String::new(),
    }
}

/// "On this computer", only for a model that is here or can be fetched, with its size.
pub fn this_computer_card(local: &LocalModel) -> Card {
    Card {
        id: THIS_COMPUTER.into(),
        name: "On this computer".into(),
        line: "private, slower".into(),
        needs: if local.present {
            format!("already here ({})", gb(local.bytes))
        } else {
            format!("downloads {}", gb(local.bytes))
        },
        group: THIS_COMPUTER.into(),
        key_placeholder: String::new(),
        browser_sign_in: false,
        key_help: false,
        recommended: String::new(),
        caution: String::new(),
    }
}

/// A model server found here or on the network: free, already running, nothing to sign up for.
/// One on another computer says so, and that the conversations go there: on a shared network
/// (an office, a café, a hotel) anyone can answer the look, so it is the person's to judge, and it
/// is never the recommended card.
pub fn found_card(f: &Found) -> Card {
    Card {
        id: f.card_id(),
        name: if f.on_this_computer {
            "Found on this computer".into()
        } else {
            format!("On {}, another computer on this network", f.ip())
        },
        line: crate::wire::onboarding_nearby::found_line(f),
        needs: "already running, needs no account".into(),
        group: if f.on_this_computer { "nearby" } else { NETWORK }.into(),
        key_placeholder: String::new(),
        browser_sign_in: false,
        key_help: false,
        recommended: String::new(),
        caution: if f.on_this_computer { String::new() } else { NETWORK_CAUTION.into() },
    }
}

/// The group of a card for a model found on another computer.
pub const NETWORK: &str = "network";

/// Said on that card, under what it runs.
pub const NETWORK_CAUTION: &str = "Your conversations go to that computer. Choose it only if it's yours.";

/// The free tier's card: its own sign-up, said as free, with its daily limit.
fn free_card(lane: &dyn Lane) -> Option<Card> {
    let tier = yantrik_ml::provider::pool::tiers::tier(FREE)?;
    let p = ProviderDescriptor::by_id(FREE)?;
    Some(Card {
        line: "free, fast open models".into(),
        needs: format!("needs a free {} account; {}", tier.name, tier.note.split(". ").next().unwrap_or(tier.note).trim_end_matches('.')),
        group: "free".into(),
        ..card(p, lane)
    })
}

/// Why the card the screen leads with is the one to choose, from what is true of it.
fn recommend(c: &Card) -> String {
    match c.group.as_str() {
        "nearby" => "Recommended: it works now, with nothing to sign up for or pay".into(),
        "free" => match yantrik_ml::provider::pool::tiers::tier(FREE) {
            Some(t) if !t.trains_on_prompts => "Recommended: free to start, and it does not train on what you send".into(),
            _ => "Recommended: free to start".into(),
        },
        _ => String::new(),
    }
}

/// The cards in the order a person with no account needs them: what was found running (here or
/// on the network), the model on this computer, the free choice, then the accounts. One card is
/// marked Recommended, with its reason: the first found on this computer, else the free one. A
/// model on another computer is never recommended.
pub fn featured_cards(found: &[Found], local: Option<&LocalModel>, lane: &dyn Lane) -> Vec<Card> {
    let mut cards: Vec<Card> = found.iter().map(found_card).collect();
    if let Some(l) = local {
        cards.push(this_computer_card(l));
    }
    cards.extend(free_card(lane));
    cards.extend(FEATURED.iter().filter_map(|id| ProviderDescriptor::by_id(id)).map(|p| card(p, lane)));
    if let Some(c) = cards.iter_mut().find(|c| !recommend(c).is_empty()) {
        c.recommended = recommend(c);
    }
    cards
}

/// Every provider the catalogue knows, in its order: the full selection, never a simplified one.
pub fn every_card(lane: &dyn Lane) -> Vec<Card> {
    KNOWN_PROVIDERS.iter().filter(|p| !p.id.is_empty()).map(|p| card(p, lane)).collect()
}

fn find_card(id: &str, found: &[Found], local: Option<&LocalModel>, lane: &dyn Lane) -> Option<Card> {
    if id == THIS_COMPUTER {
        return local.map(this_computer_card);
    }
    if id.starts_with(crate::wire::onboarding_nearby::CARD_PREFIX) {
        return found.iter().find(|f| f.card_id() == id).map(found_card);
    }
    ProviderDescriptor::by_id(id).map(|p| card(p, lane))
}

/// A GGUF in the bundled model directory, by its size on disk.
pub fn local_model_in(dir: &Path) -> Option<LocalModel> {
    let bytes = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "gguf"))
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .max()?;
    Some(LocalModel { bytes, present: true })
}

// ── The check rows ─────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    Answer,
    Remember,
    Desktop,
}

impl CheckKind {
    pub const ALL: [CheckKind; 3] = [CheckKind::Answer, CheckKind::Remember, CheckKind::Desktop];
    pub fn id(self) -> &'static str {
        match self {
            CheckKind::Answer => "answer",
            CheckKind::Remember => "remember",
            CheckKind::Desktop => "desktop",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            CheckKind::Answer => "Can it answer?",
            CheckKind::Remember => "Can it remember?",
            CheckKind::Desktop => "Can it reach the desktop?",
        }
    }
}

/// What a check found: the proof for Details, or the plain reason it needs attention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    Passed { details: String },
    Attention { reason: String, details: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckState {
    NotChecked,
    /// Started at this wall-clock time, "2:16".
    Checking(String),
    Done(Proof),
}

impl CheckState {
    pub fn state(&self) -> &'static str {
        match self {
            CheckState::NotChecked => "not-checked",
            CheckState::Checking(_) => "checking",
            CheckState::Done(Proof::Passed { .. }) => "passed",
            CheckState::Done(Proof::Attention { .. }) => "attention",
        }
    }
    pub fn words(&self) -> String {
        match self {
            CheckState::NotChecked => "Not checked yet".into(),
            CheckState::Checking(at) => format!("Checking (started {at})"),
            CheckState::Done(Proof::Passed { .. }) => "Passed".into(),
            CheckState::Done(Proof::Attention { reason, .. }) if reason == crate::forward_question::FIRST => reason.clone(),
            CheckState::Done(Proof::Attention { reason, .. }) => format!("Needs attention: {reason}"),
        }
    }
    fn details(&self) -> String {
        match self {
            CheckState::Done(Proof::Passed { details } | Proof::Attention { details, .. }) => details.clone(),
            _ => String::new(),
        }
    }
}

/// "2:16", the clock a person reads: hour without a leading zero, no seconds.
pub fn clock(t: chrono::DateTime<chrono::Local>) -> String {
    t.format("%-I:%M").to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MindRows {
    pub id: String,
    pub name: String,
    pub checks: Vec<(CheckKind, CheckState)>,
}

impl MindRows {
    pub fn new(id: &str, name: &str, kinds: &[CheckKind]) -> Self {
        Self { id: id.into(), name: name.into(), checks: kinds.iter().map(|k| (*k, CheckState::NotChecked)).collect() }
    }
    fn done(&self) -> bool {
        self.checks.iter().all(|(_, s)| matches!(s, CheckState::Done(_)))
    }
    fn ok(&self) -> bool {
        self.checks.iter().all(|(_, s)| matches!(s, CheckState::Done(Proof::Passed { .. })))
    }
    /// The one line on "Your minds": what was seen, never what was assumed.
    pub fn words(&self) -> String {
        if self.ok() {
            return "Ready".into();
        }
        if let Some(r) = self.checks.iter().find_map(|(_, s)| match s {
            CheckState::Done(Proof::Attention { reason, .. }) => Some(reason.clone()),
            _ => None,
        }) {
            if r == crate::forward_question::FIRST { return r; }
            return format!("Needs attention: {r}");
        }
        if self.checks.iter().any(|(_, s)| matches!(s, CheckState::Checking(_))) {
            return "Checking".into();
        }
        "Not checked yet".into()
    }
    fn set(&mut self, kind: CheckKind, state: CheckState) {
        if let Some(slot) = self.checks.iter_mut().find(|(k, _)| *k == kind) {
            slot.1 = state;
        }
    }
    fn to_ui(&self) -> FirstRunMind {
        let checks: Vec<FirstRunCheck> = self
            .checks
            .iter()
            .map(|(k, s)| FirstRunCheck {
                id: k.id().into(),
                label: k.label().into(),
                state: s.state().into(),
                words: s.words().into(),
                details: s.details().into(),
            })
            .collect();
        FirstRunMind {
            id: self.id.clone().into(),
            name: self.name.clone().into(),
            words: self.words().into(),
            ok: self.ok(),
            checks: ModelRc::new(VecModel::from(checks)),
        }
    }
}

// ── What the minds share ───────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharing {
    /// The person's context goes to the chosen provider with their consent.
    Share,
    /// Calls that carry it go to a model on this machine instead.
    PrivateLane,
    /// Neither: such calls are refused, with the fix named. Nothing is sent quietly.
    Off,
}

impl Sharing {
    pub fn parse(s: &str) -> Option<Sharing> {
        match s {
            "share" => Some(Sharing::Share),
            "private-lane" => Some(Sharing::PrivateLane),
            "off" => Some(Sharing::Off),
            _ => None,
        }
    }
}

/// "What's shared?", in plain words.
pub const SHARED_ITEMS: [&str; 4] = [
    "Your name",
    "Your town",
    "The app you're in",
    "What your minds remember about you",
];

/// The private-lane offer under the sharing sentence: its size, and that answers may be slower.
/// Empty when there is no model here and none can be fetched; the screen then says so.
pub fn private_lane_words(local: Option<&LocalModel>) -> String {
    match local {
        Some(l) if l.present => format!("Uses the {} model already on this computer. Answers about you may be slower.", gb(l.bytes)),
        Some(l) => format!("Downloads a {} model to this computer. Answers about you may be slower.", gb(l.bytes)),
        None => String::new(),
    }
}

/// The local model that keeps personal things here: the bundled one when it is listed (it is on
/// this machine, not only the network), else the first local model.
pub fn lane_model(choices: &[(String, String)]) -> Option<String> {
    choices
        .iter()
        .find(|(_, url)| url.contains("127.0.0.1") || url.contains("localhost"))
        .or_else(|| choices.first())
        .map(|(id, _)| id.clone())
}

/// Share / Private lane / Off, through #675's onboarding calls. A private lane with no local
/// model to keep it is refused with the reason, and sharing stays off: nothing is sent quietly.
fn apply_sharing(sharing: Sharing) -> Result<(), String> {
    use crate::ai_accounts::onboarding as ob;
    match sharing {
        Sharing::Share => ob::agree_to_share(true),
        Sharing::Off => ob::agree_to_share(false),
        Sharing::PrivateLane => {
            ob::agree_to_share(false)?;
            let accounts = crate::ai_accounts::accounts();
            let choices: Vec<(String, String)> = ob::private_lane_choices()
                .into_iter()
                .map(|m| {
                    let url = accounts.iter().find(|a| a.id == m.account).map(|a| a.base_url.clone()).unwrap_or_default();
                    (m.id, url)
                })
                .collect();
            let lane = lane_model(&choices).ok_or("no model on this computer is ready to keep personal things yet")?;
            ob::keep_personal_things_on(&lane)
        }
    }
}

// ── The checks, and what other branches provide ──────────────────────────────────────────

/// The minds and their proofs. The answer proof is ours: the mind is asked, through its own
/// chat path. A mind lists only the checks that really run for it: a row that could only ever
/// say "cannot check yet" is not drawn (13 Oct: two such rows read as a broken system).
pub trait Proofs: Send + Sync {
    /// Every mind to check, `(id, name)`.
    fn minds(&self) -> Vec<(String, String)>;
    /// The checks that run for `mind`, in the order shown.
    fn checks(&self, mind: &str) -> Vec<CheckKind>;
    /// Write a temporary note to the mind's memory, read it back, delete it.
    fn remember(&self, mind: &str) -> Proof;
    /// See the mind reach the desktop.
    fn desktop(&self, mind: &str) -> Proof;
}

/// The built-in companion's three checks, all real (wire/onboarding_proofs.rs). The harness
/// minds check themselves as they install (Hermes records its three proofs
/// in `installed`; `crate::default_mind`), and the first run says what that install says.
pub struct CompanionProofs;

/// How long a proof on the companion's worker may take: it queues behind whatever the worker is
/// doing, the "Can it answer?" turn included.
const PROOF_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

impl Proofs for CompanionProofs {
    fn minds(&self) -> Vec<(String, String)> {
        vec![("companion".into(), "Yantrik Companion".into())]
    }
    fn checks(&self, mind: &str) -> Vec<CheckKind> {
        if mind == "companion" { CheckKind::ALL.to_vec() } else { vec![CheckKind::Answer] }
    }
    fn remember(&self, _mind: &str) -> Proof {
        let Some(bridge) = BRIDGE.get() else {
            return Proof::Attention { reason: "Yantrik Companion is not running".into(), details: "no companion in this process".into() };
        };
        let nonce = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        match bridge.handle().prove_memory(nonce, PROOF_TIMEOUT) {
            Ok(details) => Proof::Passed { details },
            Err(reason) => Proof::Attention { details: reason.clone(), reason },
        }
    }
    fn desktop(&self, _mind: &str) -> Proof {
        let Some(bridge) = BRIDGE.get() else {
            return Proof::Attention { reason: "Yantrik Companion is not running".into(), details: "no companion in this process".into() };
        };
        let started = std::time::Instant::now();
        let said = bridge.handle().describe_desktop(PROOF_TIMEOUT);
        crate::wire::onboarding_proofs::desktop_proof(said, started.elapsed().as_millis())
    }
}

/// Browser sign-in and a downloadable local model: AI accounts' backend, not built yet.
pub trait Lane: Send + Sync {
    /// The provider lets a person sign in with the browser instead of pasting a key.
    fn browser_sign_in(&self, provider: &str) -> bool;
    /// Sign in with the browser; the key arrives in AI accounts. Returns the plain outcome.
    fn sign_in(&self, provider: &str) -> Result<(), String>;
    /// A model the private lane can download, when none is on the machine.
    fn downloadable(&self) -> Option<LocalModel>;
}

/// STUB(#675 follow-up): no browser sign-in and nothing to download. Every answer here is the
/// honest "not available", so no card offers what cannot happen.
pub struct PendingLane;

impl Lane for PendingLane {
    fn browser_sign_in(&self, _provider: &str) -> bool {
        false
    }
    fn sign_in(&self, _provider: &str) -> Result<(), String> {
        Err("browser sign-in is not available in this build; paste a key instead".into())
    }
    fn downloadable(&self) -> Option<LocalModel> {
        None
    }
}

// ── What the first run remembers ──────────────────────────────────────────────────────────

/// `~/.config/yantrik/first-run.json`: the text size and the sharing choice. No key.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Saved {
    pub text_scale: f32,
    /// "share", "private-lane", "off" or "local", for #675 to read when it routes.
    pub sharing: String,
    // Not kept yet: whether the one-time "Hold What really happened" hint was shown. The 3:45
    // "Recorded … Show me" footer and that hint wait on a receipt mechanism that does not exist
    // yet; nothing here pretends to record one.
    /// A provider was chosen and answered through these screens (in the installer or at first
    /// boot): the first boot does not ask again.
    pub provider_chosen: bool,
}

pub fn saved_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/first-run.json")
}

pub fn load_saved(path: &Path) -> Saved {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The text size in percent, and keeping one: Settings, Appearance writes what the first run wrote.
pub fn text_percent() -> i32 {
    (load_saved(&saved_path()).text_scale.max(1.0) * 100.0).round() as i32
}

pub fn keep_text_percent(percent: i32) {
    update_saved(&saved_path(), |s| s.text_scale = percent as f32 / 100.0);
}

fn update_saved(path: &Path, f: impl FnOnce(&mut Saved)) {
    let mut s = load_saved(path);
    f(&mut s);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        if std::fs::write(path, text + "\n").is_err() {
            tracing::warn!("first run: could not save the choice");
        }
    }
}

// ── The wiring ─────────────────────────────────────────────────────────────────────────────

fn to_ui(c: &Card) -> FirstRunProvider {
    FirstRunProvider {
        id: c.id.clone().into(),
        name: c.name.clone().into(),
        line: c.line.clone().into(),
        needs: c.needs.clone().into(),
        group: c.group.clone().into(),
        key_placeholder: c.key_placeholder.clone().into(),
        browser_sign_in: c.browser_sign_in,
        key_help: c.key_help,
        recommended: c.recommended.clone().into(),
        caution: c.caution.clone().into(),
    }
}

fn model_of<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// Save `entry` as the one primary provider. An earlier primary steps aside but is kept: merely
/// looking at a card (a runtime the person hosts connects at once) or a refused key must not
/// delete an account that worked, key and all.
fn save_primary(entry: ProviderStoreEntry) -> Result<(), String> {
    let mut store = ProviderStore::load();
    store.entries.retain(|e| e.id != entry.id);
    for e in &mut store.entries {
        e.is_primary = false;
    }
    store.entries.push(entry);
    store.save()
}

/// The companion's bridge, for putting it on the account just proven.
static BRIDGE: std::sync::OnceLock<Arc<crate::bridge::CompanionBridge>> = std::sync::OnceLock::new();

/// The account being connected, key and all, between "Connect account" and the person choosing
/// its model. In memory only: nothing is saved until the chosen model has answered.
static PENDING: Mutex<Option<ProviderStoreEntry>> = Mutex::new(None);
mod sharing;

static ATTEMPTS: Attempts = Attempts(std::sync::atomic::AtomicU64::new(0));
// Keep slow catalogue rebuilds off the UI thread, and serialize the writes of successive picks.
static SAVING: Mutex<Option<String>> = Mutex::new(None);
static SAVED: std::sync::Condvar = std::sync::Condvar::new();

struct Saving;

impl Saving {
    // Admit only the newest answer. Once the first write begins, finish the
    // account and its pick together even if the person has left the page.
    fn begin(attempt: u64, name: &str, weak: &slint::Weak<App>) -> Option<Self> {
        let say = |words: String| {
            let _ = crate::timer_census::upgrade(weak, concat!(file!(), ":", line!()), move |ui| {
                if ATTEMPTS.current(attempt) { ui.set_fr_connect_words(words.into()); }
            });
        };
        let mut saving = lock(&SAVING);
        while let Some(earlier) = saving.as_ref() {
            if !ATTEMPTS.current(attempt) { return None; }
            say(format!("Finishing {earlier} first."));
            saving = SAVED.wait(saving).unwrap_or_else(|e| e.into_inner());
        }
        if !ATTEMPTS.current(attempt) { return None; }
        *saving = Some(name.into());
        // The chosen model has answered. Sharing can be read and edited while
        // the catalogue is rebuilt. The bundled model goes straight to checks
        // (or installer handover), which really do need the result.
        let _ = crate::timer_census::upgrade(weak, concat!(file!(), ":", line!()), move |ui| {
            if !ATTEMPTS.current(attempt) { return; }
            ui.set_fr_connect_words("Saving your choice…".into());
            if ui.get_fr_step() == 2 && !ui.get_fr_connect_mode().is_empty()
                && ui.get_fr_connect_mode() != "this-computer"
            {
                ui.set_fr_step(3);
            }
        });
        Some(Self)
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        *lock(&SAVING) = None;
        SAVED.notify_all();
    }
}

struct Attempts(std::sync::atomic::AtomicU64);

impl Attempts {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
    }

    fn current(&self, attempt: u64) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == attempt
    }
}

// Only the UI thread begins attempts and publishes a provider's list.
fn reset_connection(ui: &App) -> u64 {
    let attempt = ATTEMPTS.next();
    *lock(&PENDING) = None;
    sharing::reset(ui);
    ui.set_fr_connect_status("".into());
    ui.set_fr_connect_words("".into());
    ui.set_fr_room_note("".into());
    ui.set_fr_models(model_of(Vec::new()));
    ui.set_fr_more_models(model_of(Vec::new()));
    ui.set_fr_chosen_model("".into());
    attempt
}

mod answering;
mod models;
use models::ModelChoice;

/// The models an account offers, from the same source the catalogue lists them from: a hand-kept
/// list for a provider with none of its own, else the provider's own answer. A failed listing is
/// the plain reason. The recommendation is taken only from the models this account lists.
pub(crate) fn model_choices(
    account: &crate::ai_accounts::account::Account,
    listed: Option<Result<Vec<crate::wire::provider_models::ListedModel>, crate::wire::provider_models::ListError>>,
) -> Result<Vec<ModelChoice>, String> {
    use crate::ai_accounts::models::{build, Listing};
    let free = yantrik_ml::provider::pool::tiers::FREE_TIERS;
    let built = build(account, free, listed);
    if let Listing::Failed(why) = &built.listing {
        return Err(why.trim_end_matches('.').to_string());
    }
    if built.models.is_empty() {
        return Err("it answered, but lists no model to talk to".into());
    }
    let rows = models::choices(account, built.models, built.listing);
    if rows.is_empty() {
        return Err("none of the listed models support desktop tools. Choose another account".into());
    }
    Ok(rows)
}

/// Ask the account for its models (off the UI thread).
fn list_choices(entry: &ProviderStoreEntry, attempt: u64) -> Result<Vec<ModelChoice>, String> {
    let account = crate::ai_accounts::account::accounts(std::slice::from_ref(entry), &[], &Default::default(), &Default::default())
        .into_iter()
        .next()
        .ok_or("there is no address for it")?;
    let free = yantrik_ml::provider::pool::tiers::FREE_TIERS;
    let listed = if crate::ai_accounts::models::needs_no_listing(&account, free) {
        None
    } else {
        let key = entry.resolve_key().map_err(|why| why.to_use(&entry.name))?;
        Some(crate::wire::provider_models::list_for(&entry.provider_type, &entry.base_url, key.as_deref(), &entry.auth_type))
    };
    let mut choices = model_choices(&account, listed)?;
    // A newly typed key has no known plan. Check just the recommendation using
    // the same one-token question as the default mind. Never persist a preview.
    if let Some(choice) = choices.iter_mut().find(|m| m.known) {
        models::check_room(&account, choice, |id| {
            if !ATTEMPTS.current(attempt) { return None; }
            let key = entry.resolve_key().ok()?;
            crate::wire::provider_models::ask_account(&entry.base_url, key.as_deref().unwrap_or_default(), id).minute
        });
    }
    Ok(choices)
}

/// Proven with the person's model: keep it on the saved account (so the next start runs on the
/// model they chose) and put the companion on it now, so the first success in the chat is
/// answered by what was just checked rather than "No mind can think yet" until a restart. A
/// companion on Yantrik models (companion-models.json) stays there.
fn adopt(entry: &ProviderStoreEntry) -> Result<(), String> {
    save_primary(entry.clone())?;
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    if !crate::provider_handoff::companion::companion_on_gateway(&home) {
        if let Some(bridge) = BRIDGE.get() {
            // A renamed model may only be recognisable after the catalogue refresh.
            // The proof was a one-token check without anyone's private context.
            bridge.stop_llm();
        }
    }
    Ok(())
}

/// The smallest real answer from the account, with the model the person chose.
fn prove_answer(entry: &ProviderStoreEntry) -> Result<Option<u64>, String> {
    use crate::wire::provider_models::{ask_account, KeyCheck};
    if entry.model.is_empty() {
        return Err("no model is chosen yet".into());
    }
    let key = entry.resolve_key().map_err(|why| why.to_use(&entry.name))?;
    let asked = ask_account(&entry.base_url, key.as_deref().unwrap_or(""), &entry.model);
    match asked.check {
        KeyCheck::Works => Ok(asked.minute),
        KeyCheck::Refused => Err("the key was refused".into()),
        KeyCheck::Unconfirmed(why) => Err(why.trim_end_matches('.').to_string()),
    }
}

/// Two keys can have the same name, endpoint and model. Match only the saved entry.
fn saved_account(accounts: &[crate::ai_accounts::account::Account], entry_id: &str) -> Option<String> {
    accounts.iter().find(|a| a.entry.as_deref() == Some(entry_id)).map(|a| a.id.clone())
}

fn make_the_pick(entry: &ProviderStoreEntry, minute: Option<u64>) -> Result<&'static str, String> {
    if let Some(bridge) = BRIDGE.get() {
        crate::ai_accounts::refresh_now(bridge);
        if !crate::provider_handoff::companion::companion_on_gateway(&crate::wire::harness_provider::home_dir())
            && crate::direct::destination().is_none() {
            crate::wire::provider_panel::reload_primary(bridge, entry);
        }
    }
    let account = saved_account(&crate::ai_accounts::accounts(), &entry.id).ok_or("the account is not listed yet")?;
    if let Some(limit) = minute {
        crate::gateway::accounts::learn_minute(&account, &entry.model, limit);
    }
    let id = crate::ai_accounts::models::gateway_id(&account, &entry.model);
    crate::ai_accounts::onboarding::choose_model(&id)?;
    Ok(models::picked_note(&account, &entry.provider_type, &entry.model))
}

fn display_model(ui: &App, id: &str) -> String {
    use slint::Model;
    ui.get_fr_models().iter().chain(ui.get_fr_more_models().iter())
        .find(|row| row.id == id).map(|row| row.name.to_string()).unwrap_or_else(|| models::readable(id, id))
}

struct State {
    rows: Vec<MindRows>,
    local: Option<LocalModel>,
    /// Model servers found on this computer and, once the person asked, on the network.
    found: Vec<Found>,
}

/// Show the cards again, in their order, after something was found.
fn publish_cards(ui: &App, state: &Mutex<State>, lane: &dyn Lane) {
    let st = lock(state);
    ui.set_fr_featured(model_of(featured_cards(&st.found, st.local.as_ref(), lane).iter().map(to_ui).collect()));
}

/// Keep what was found, one entry per address.
fn add_found(state: &Mutex<State>, more: Vec<Found>) {
    let mut st = lock(state);
    for f in more {
        if !st.found.iter().any(|g| g.base_url == f.base_url) {
            st.found.push(f);
        }
    }
}

/// What the network look says once it is done.
pub fn nearby_words(result: &Result<Vec<Found>, String>) -> (&'static str, String) {
    match result {
        Ok(f) if f.is_empty() => ("none", "Nothing was found on your network. You can choose another below.".into()),
        Ok(f) if f.len() == 1 => ("found", "Found one model server on your network. It is first in the list.".into()),
        Ok(f) => ("found", format!("Found {} model servers on your network. They are first in the list.", f.len())),
        Err(why) => ("none", format!("Could not look on your network: {why}.")),
    }
}

pub fn wire(ui: &App, ctx: &AppContext) {
    let _ = BRIDGE.set(ctx.bridge.clone());
    crate::provider_vault::install_for(&ctx.bridge);
    let proofs: Arc<dyn Proofs> = Arc::new(CompanionProofs);
    let lane: Arc<dyn Lane> = Arc::new(PendingLane);
    let saved = saved_path();

    // The text size the person chose, on every later start too.
    let s = load_saved(&saved).text_scale;
    if s >= 1.0 {
        ui.global::<TextScale>().set_factor(s);
    }

    let local = local_model_in(Path::new(LOCAL_MODEL_DIR)).or_else(|| lane.downloadable());
    let state = Arc::new(Mutex::new(State {
        rows: mind_rows(proofs.as_ref()),
        local: local.clone(),
        found: Vec::new(),
    }));

    publish_cards(ui, &state, lane.as_ref());
    // A model already serving on this computer is looked for at once: it is this machine, and
    // nothing leaves it. The network is looked at only when the person asks (fr_look_nearby).
    {
        let (weak, state, lane) = (ui.as_weak(), state.clone(), lane.clone());
        std::thread::spawn(move || {
            let here = crate::wire::onboarding_nearby::on_this_computer();
            if here.is_empty() {
                return;
            }
            add_found(&state, here);
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                if let Some(ui) = weak.upgrade() {
                    publish_cards(&ui, &state, lane.as_ref());
                }
            });
        });
    }
    ui.set_fr_every_provider(model_of(every_card(lane.as_ref()).iter().map(to_ui).collect()));
    ui.set_fr_shared_items(model_of(SHARED_ITEMS.iter().map(|s| SharedString::from(*s)).collect()));
    let lane_listed = !crate::ai_accounts::onboarding::private_lane_choices().is_empty();
    ui.set_fr_private_lane_words(match (&local, lane_listed) {
        (Some(_), _) => private_lane_words(local.as_ref()),
        (None, true) => "Uses a model on this computer or your network. Answers about you may be slower.".into(),
        (None, false) => String::new(),
    }.into());
    ui.set_fr_minds(model_of(lock(&state).rows.iter().map(MindRows::to_ui).collect()));
    // A first boot the installer did not set up has no name for the person: ask it, once, so
    // the minds do not call them "User". Nothing else (interests, place, the companion's name).
    ui.set_fr_ask_name(asks_name(
        crate::onboarding::after_install_marker_path().exists(),
        &ui.get_settings_user_name(),
    ));
    // Chosen once: a provider already saved (the installer carries the live session's choice
    // into this account's providers.yaml) skips the two AI screens.
    if let Some(p) = ProviderStore::load().primary().filter(|_| load_saved(&saved).provider_chosen) {
        let name = card_name_for(&p.provider_type, &p.name);
        ui.set_fr_installer_chose(true);
        ui.set_fr_chosen_name(name.clone().into());
        ui.set_fr_installer_choice(name.into());
        // The model step was done in the installer, so this first boot is where the default
        // mind's install starts. Once per machine: `default_mind::begin` keeps count.
        if !crate::onboarding::marker_path().exists() {
            crate::default_mind::start(crate::default_mind::When::FirstRun);
        }
    }

    // Back from the provider screens the installer drew: its "Thinking" row says what was chosen
    // (and connected), and the install carries it over (wire/installer.rs).
    ui.on_fr_installer_done({
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let chosen = ui.get_fr_connect_status() == "connected";
            let name = match ProviderStore::load().primary() {
                Some(p) if chosen => card_name_for(&p.provider_type, &p.name),
                _ => String::new(),
            };
            ui.set_fr_installer_choice(name.into());
        }
    });

    ui.on_fr_text_scale_changed({
        let saved = saved.clone();
        move |f| update_saved(&saved, |s| s.text_scale = f)
    });

    ui.on_fr_read_aloud(|text| speak(text.to_string()));

    ui.on_fr_cancel_connect({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                reset_connection(&ui);
            }
        }
    });
    ui.on_fr_choose_provider({
        let weak = ui.as_weak();
        let lane = lane.clone();
        let state = state.clone();
        move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let (local, found) = {
                let st = lock(&state);
                (st.local.clone(), st.found.clone())
            };
            let Some(c) = find_card(&id, &found, local.as_ref(), lane.as_ref()) else { return };
            ui.set_fr_chosen_id(c.id.clone().into());
            ui.set_fr_chosen_name(c.name.clone().into());
            ui.set_fr_chosen_key_placeholder(c.key_placeholder.clone().into());
            ui.set_fr_chosen_browser_sign_in(c.browser_sign_in);
            ui.set_fr_chosen_key_help(c.key_help);
            ui.set_fr_key_input("".into());
            reset_connection(&ui);
            // An address with a part only the person knows (Cloudflare's {account_id}): Advanced,
            // with the address to fill in, rather than a Connect that can only fail.
            if let Some(template) = needs_filling(&c.id) {
                ui.set_fr_custom_url(template.into());
                ui.set_fr_custom_model("".into());
                ui.set_fr_custom_key("".into());
                ui.set_fr_connect_mode("advanced".into());
                return;
            }
            let mode = if c.id == THIS_COMPUTER {
                "this-computer"
            } else if let Some(f) = found.iter().find(|f| f.card_id() == c.id) {
                // Already running, no key: its models are listed at once for the person to pick.
                // Named by its address, so "Connected to 192.168.1.5:8080" says where words go.
                ui.set_fr_chosen_name(f.host.clone().into());
                connect(&ui, ProviderStoreEntry {
                    id: format!("{}-nearby-onboarding", f.runtime),
                    name: f.host.clone(),
                    provider_type: f.runtime.into(),
                    base_url: f.base_url.clone(),
                    api_key: None,
                    api_key_ref: None,
                    unmigrated_key: None,
                    auth_type: "none".into(),
                    is_primary: true,
                    is_fallback: false,
                    model: String::new(),
                });
                "local"
            } else if c.browser_sign_in {
                "browser"
            } else if c.key_placeholder.is_empty() {
                // A runtime the person hosts: no key, so connect straight away.
                connect(&ui, ProviderStoreEntry {
                    id: format!("{}-onboarding", c.id),
                    name: crate::wire::provider_catalogue::provider_preset(&c.id).0.into(),
                    provider_type: c.id.clone(),
                    base_url: crate::wire::provider_catalogue::provider_preset(&c.id).1.into(),
                    api_key: None,
                    api_key_ref: None,
                    unmigrated_key: None,
                    auth_type: auth_type_for(&c.id).into(),
                    is_primary: true,
                    is_fallback: false,
                    model: String::new(),
                });
                "local"
            } else {
                "key"
            };
            ui.set_fr_connect_mode(mode.into());
        }
    });

    // "Look on your network": the person's say-so for the network look, which says when it began
    // and what it found.
    ui.on_fr_look_nearby({
        let (weak, state, lane) = (ui.as_weak(), state.clone(), lane.clone());
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_fr_nearby_status() == "looking" {
                return;
            }
            ui.set_fr_nearby_status("looking".into());
            ui.set_fr_nearby_words(format!("Looking on your network (started {})", clock(chrono::Local::now())).into());
            let (weak, state, lane) = (weak.clone(), state.clone(), lane.clone());
            std::thread::spawn(move || {
                let result = crate::wire::onboarding_nearby::on_the_network();
                if let Ok(f) = &result {
                    add_found(&state, f.clone());
                }
                let (status, words) = nearby_words(&result);
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    let Some(ui) = weak.upgrade() else { return };
                    publish_cards(&ui, &state, lane.as_ref());
                    ui.set_fr_nearby_status(status.into());
                    ui.set_fr_nearby_words(words.into());
                });
            });
        }
    });

    ui.on_fr_show_key_help(|id| {
        if let Some(url) = key_page(&id) {
            // A page where a key is made: the browser apart from the desktop's own.
            if crate::open_url::open_apart(url).is_err() {
                tracing::warn!("first run: could not open the key page");
            }
        }
    });

    ui.on_fr_sign_in_browser({
        let weak = ui.as_weak();
        let lane = lane.clone();
        move |id| {
            let Some(ui) = weak.upgrade() else { return };
            if let Err(why) = lane.sign_in(&id) {
                ui.set_fr_connect_status("attention".into());
                ui.set_fr_connect_words(format!("Needs attention: {why}").into());
                ui.set_fr_connect_mode("key".into());
            }
        }
    });

    ui.on_fr_submit_key({
        let weak = ui.as_weak();
        move |id, key| {
            let Some(ui) = weak.upgrade() else { return };
            let (name, url) = crate::wire::provider_catalogue::provider_preset(&id);
            if url.is_empty() || key.trim().is_empty() {
                return;
            }
            connect(&ui, ProviderStoreEntry {
                id: format!("{id}-onboarding"),
                name: name.into(),
                provider_type: id.to_string(),
                base_url: url.into(),
                api_key: Some(key.trim().to_string()),
                api_key_ref: None,
                unmigrated_key: None,
                auth_type: auth_type_for(&id).into(),
                is_primary: true,
                is_fallback: false,
                model: String::new(),
            });
        }
    });

    ui.on_fr_submit_custom({
        let weak = ui.as_weak();
        move |url, model, key| {
            let Some(ui) = weak.upgrade() else { return };
            let key = key.trim().to_string();
            let url = url.trim().to_string();
            if url.contains('{') {
                ui.set_fr_connect_status("attention".into());
                ui.set_fr_connect_words("Needs attention: fill in the part of the address in braces first".into());
                return;
            }
            // Advanced for a known provider (one whose address needed filling in) keeps its name
            // and how it signs requests; otherwise it is the person's own endpoint.
            let chosen = ui.get_fr_chosen_id().to_string();
            let known = ProviderDescriptor::by_id(&chosen).map(|p| p.id.to_string());
            let (id, name, provider_type, auth) = match &known {
                Some(p) => (format!("{p}-onboarding"), crate::wire::provider_catalogue::provider_preset(p).0.to_string(), p.clone(), auth_type_for(p).to_string()),
                None => ("custom-onboarding".into(), "Custom".into(), "custom".into(), "bearer".into()),
            };
            connect(&ui, ProviderStoreEntry {
                id,
                name,
                provider_type,
                base_url: url,
                auth_type: if key.is_empty() { "none".into() } else { auth },
                api_key: if key.is_empty() { None } else { Some(key) },
                api_key_ref: None,
                unmigrated_key: None,
                is_primary: true,
                is_fallback: false,
                // The person typed it: this one is theirs.
                model: model.trim().to_string(),
            });
        }
    });

    ui.on_fr_pick_model({
        let weak = ui.as_weak();
        move |model| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_fr_connect_status() == "checking" {
                return;
            }
            let Some(entry) = lock(&PENDING).as_mut().map(|e| {
                e.model = model.to_string();
                e.clone()
            }) else {
                return;
            };
            ui.set_fr_chosen_model(entry.model.into());
            prove_and_pick(&ui);
        }
    });

    ui.on_fr_retry_pick({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                retry_pick(&ui);
            }
        }
    });

    ui.on_fr_use_this_computer({
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            // The image's own account for the bundled model, when it wrote one; else a new one.
            // Its model is the one the person chooses from what the runtime lists, not whatever the
            // image wrote down.
            if let Some(mut e) = ProviderStore::load().entries.into_iter().find(|e| e.base_url.trim_end_matches('/') == LOCAL_ENDPOINT) {
                e.is_primary = true;
                e.model.clear();
                connect(&ui, e);
                return;
            }
            connect(&ui, ProviderStoreEntry {
                id: "llamacpp-onboarding".into(),
                name: "On this computer".into(),
                provider_type: "llamacpp".into(),
                base_url: LOCAL_ENDPOINT.into(),
                api_key: None,
                api_key_ref: None,
                unmigrated_key: None,
                auth_type: "none".into(),
                is_primary: true,
                is_fallback: false,
                model: String::new(),
            });
        }
    });

    ui.on_fr_sharing_chosen({
        let weak = ui.as_weak();
        let saved = saved.clone();
        move |mode| {
            if let Some(ui) = weak.upgrade() {
                ui.set_fr_sharing_words("".into());
            }
            let Some(sharing) = Sharing::parse(&mode) else {
                update_saved(&saved, |s| s.sharing = mode.to_string());
                return;
            };
            match sharing::save(sharing) {
                Ok(()) => {
                    update_saved(&saved, |s| s.sharing = mode.to_string());
                    // The Mind's setup began at the model step, before this was asked: until now
                    // sharing counted as off.
                    crate::default_mind::settle_soon();
                }
                Err(e) => {
                    tracing::warn!("first run: the sharing choice was not saved");
                    let words = format!("Your choice could not be saved ({e}). Please try again.");
                    if let Some(ui) = weak.upgrade() {
                        ui.set_fr_sharing_words(words.into());
                    }
                }
            }
        }
    });

    ui.on_fr_start_checks({
        let weak = ui.as_weak();
        let state = state.clone();
        let proofs = proofs.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_fr_checks_running() {
                return;
            }
            start_checks(&ui, state.clone(), proofs.clone());
        }
    });

    ui.on_fr_add_mind({
        let weak = ui.as_weak();
        move || {
            // Settings → Minds, where every mind installs with the model and memory chosen
            // here; the first run is done once a mind can be added there.
            let Some(ui) = weak.upgrade() else { return };
            crate::onboarding::write_marker();
            ui.set_settings_category(HARNESSES_SECTION);
            ui.set_current_screen(SETTINGS_SCREEN);
            ui.invoke_navigate(SETTINGS_SCREEN);
        }
    });

    ui.on_fr_finished({
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            crate::onboarding::write_marker();
            // The first success happens in the chat beside the desktop, opened in chat mode: its
            // first-run state (three first tasks, Type · Talk) and its composer, which takes the
            // cursor (intent_lens.slint, the chat block's `focus-owed`). Opened the way every
            // other opener does, so it comes in front and its suggestions are built.
            ui.set_fr_chat(1);
            ui.set_fr_chat_outcome("".into());
            ui.set_fr_chat_failure("".into());
            hand_over_to_chat(&ui);
            tracing::info!("first run: done, chat opened for the first success");
        }
    });

    ui.on_fr_chat_retry({
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let question = lock(&FIRST_QUESTION).clone();
            if !question.is_empty() {
                ui.invoke_send_message(question.into());
            }
        }
    });

    ui.on_fr_chat_done({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_fr_chat(0);
            }
        }
    });
}

/// The first run's last step: the chat beside the desktop, in chat mode, open. In search mode it
/// showed "Type to search, ask, or command" and its first-run state never drew (13 Oct).
pub fn hand_over_to_chat(ui: &App) {
    ui.set_lens_chat_mode(true);
    ui.set_lens_open(true);
    ui.invoke_open_lens();
}

/// Whether Welcome asks the person's name: not when the installer made the account (it asked
/// already), and not when a name is already kept. "User" is the config's placeholder, not a name.
pub fn asks_name(after_install: bool, kept: &str) -> bool {
    let kept = kept.trim();
    !after_install && (kept.is_empty() || kept == "User")
}

/// The address to fill in, for a provider whose address has a part only the person knows.
pub fn needs_filling(id: &str) -> Option<&'static str> {
    ProviderDescriptor::by_id(id).filter(|p| p.url_needs_filling()).map(|p| p.openai_base_url())
}

fn card_name_for(provider_type: &str, saved_name: &str) -> String {
    match ProviderDescriptor::by_id(provider_type) {
        Some(p) => card_name(p),
        None => saved_name.to_string(),
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn show_choices(ui: &App, models: Vec<ModelChoice>) {
    sharing::listed(&models);
    let (known, more): (Vec<_>, Vec<_>) = models.into_iter().partition(|m| m.known);
    let to_rows = |rows: Vec<ModelChoice>| model_of(rows.into_iter().map(|m| FirstRunModel {
        id: m.id.into(), name: m.name.into()
    }).collect());
    let words = match known.first() {
        Some(m) => {
            ui.set_fr_chosen_model(m.id.clone().into());
            if m.small {
                models::room_note()
            } else {
                "Recommended for chat and desktop tools. Change it later in Settings."
            }
        }
        None => "Tool support is unknown. Choose a model to try, or choose another account.",
    };
    ui.set_fr_models(to_rows(known));
    ui.set_fr_more_models(to_rows(more));
    ui.set_fr_connect_words(words.into());
    ui.set_fr_connect_status("choose-model".into());
}

/// Connect account: ask the account for its models, off the UI thread, and show them for the
/// person to choose from. Nothing is saved yet. A model they
/// typed themselves (Advanced) is theirs already, and goes straight to the proof.
fn connect(ui: &App, entry: ProviderStoreEntry) {
    let attempt = reset_connection(ui);
    if entry.base_url.is_empty() {
        ui.set_fr_connect_status("attention".into());
        ui.set_fr_connect_words("Needs attention: there is no address for it".into());
        return;
    }
    if !entry.model.is_empty() {
        *lock(&PENDING) = Some(entry);
        prove_and_pick(ui);
        return;
    }
    ui.set_fr_connect_status("checking".into());
    ui.set_fr_connect_words(format!("Checking (started {})", clock(chrono::Local::now())).into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let listed = list_choices(&entry, attempt);
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ATTEMPTS.current(attempt) || ui.get_fr_connect_mode().is_empty() || ui.get_fr_connect_status() != "checking" { return; }
            match listed {
                Ok(models) => {
                    *lock(&PENDING) = Some(entry);
                    show_choices(&ui, models);
                }
                Err(why) => {
                    ui.set_fr_connect_status("attention".into());
                    ui.set_fr_connect_words(format!("Needs attention: {why}").into());
                }
            }
        });
    });
}

/// The person chose `model`: prove it answers, save the account with it, put the companion on
/// it, and make it the one pick for every mind. "Connected to Claude." only after all of that;
/// a pick that did not take is said, with Try again.
fn prove_and_pick(ui: &App) {
    let Some(entry) = lock(&PENDING).clone() else { return };
    sharing::prepare(ui, &entry);
    let attempt = ATTEMPTS.next();
    let model = display_model(ui, &entry.model);
    let name = ui.get_fr_chosen_name().to_string();
    ui.set_fr_connect_status("checking".into());
    ui.set_fr_connect_words(format!("Checking (started {})", clock(chrono::Local::now())).into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // Saved only once it has answered: a refused key or a runtime that is not running
        // leaves nothing behind, and the account that worked before stays the primary.
        let answered = prove_answer(&entry);
        let _writing = if answered.is_ok() {
            let Some(guard) = Saving::begin(attempt, &name, &weak) else { return };
            Some(guard)
        } else { None };
        let result = answered.and_then(|minute| {
            adopt(&entry).map_err(|e| format!("it answered, but could not be saved ({e})"))?;
            Ok(minute)
        });
        let picked = match &result {
            Ok(minute) => {
                update_saved(&saved_path(), |s| s.provider_chosen = true);
                make_the_pick(&entry, *minute)
            }
            Err(_) => Ok(""),
        };
        if picked.is_err() {
            tracing::warn!(model = %entry.model, "first run: the model was not made the pick");
        }
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let Some(ui) = weak.upgrade() else { return };
            finish_pick(&ui, result.is_ok(), picked.is_ok());
            if !ATTEMPTS.current(attempt) { return; }
            match (result, picked) {
                (Ok(_), Ok(note)) => {
                    ui.set_fr_connect_status("connected".into());
                    ui.set_fr_room_note(note.into());
                    ui.set_fr_connect_words(format!("Connected to {name}. Yantrik Companion and your Minds that use Yantrik models will use {model}.").into());
                }
                (Ok(_), Err(why)) => {
                    ui.set_fr_connect_status("pick-failed".into());
                    ui.set_fr_connect_words(
                        format!("Needs attention: {model} answered and was saved, but your Minds that use Yantrik models could not be set to use it ({why})").into(),
                    );
                }
                (Err(why), _) => {
                    ui.set_fr_connect_status("attention".into());
                    ui.set_fr_connect_words(format!("Needs attention: {why}").into());
                }
            }
        });
    });
}

/// The saved choice belongs to the desktop even after "Not now". Only the
/// page's words depend on whether this attempt is still on screen.
fn finish_pick(ui: &App, saved: bool, picked: bool) {
    if saved {
        show_new_backend(ui);
        if picked {
            set_up_default_mind(ui);
        }
    }
}

/// The companion was just moved to the account proven here: everything that says what it runs on
/// (the chat composer's line, the AI page, the picker) reads it again from the one place it is
/// resolved (`ai_status::refresh`). Without this the composer said "Where message text goes is
/// not known" beside a companion already answering from the new endpoint (13 Oct).
fn show_new_backend(ui: &App) {
    let store = ProviderStore::load();
    crate::wire::settings::push_providers_to_ui(ui, &store);
    crate::wire::ai_status::refresh(ui, &store);
}

/// The model step is done and the gateway has a pick: set the default mind up in the background,
/// through the job Settings → Minds runs. The first run does not wait on it; the built-in
/// answers until it is proven (`crate::default_mind`). Not from the installer's own screens: what
/// the live image downloads is gone at reboot, and the first boot starts it instead.
fn set_up_default_mind(ui: &App) {
    if ui.get_fr_in_installer() {
        return;
    }
    crate::default_mind::start(crate::default_mind::When::FirstRun);
}

/// Try again after a pick that did not take: the account is saved and answered, so only the
/// pick is made again.
fn retry_pick(ui: &App) {
    let Some(entry) = lock(&PENDING).clone() else { return };
    let attempt = ATTEMPTS.next();
    let model = display_model(ui, &entry.model);
    let name = ui.get_fr_chosen_name().to_string();
    ui.set_fr_connect_status("checking".into());
    ui.set_fr_connect_words(format!("Checking (started {})", clock(chrono::Local::now())).into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let Some(_writing) = Saving::begin(attempt, &name, &weak) else { return };
        let picked = make_the_pick(&entry, None);
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let Some(ui) = weak.upgrade() else { return };
            finish_pick(&ui, true, picked.is_ok());
            if !ATTEMPTS.current(attempt) { return; }
            match picked {
                Ok(note) => {
                    ui.set_fr_connect_status("connected".into());
                    ui.set_fr_room_note(note.into());
                    ui.set_fr_connect_words(format!("Connected to {name}. Yantrik Companion and your Minds that use Yantrik models will use {model}.").into());
                }
                Err(why) => {
                    ui.set_fr_connect_status("pick-failed".into());
                    ui.set_fr_connect_words(
                        format!("Needs attention: {model} answered and was saved, but your Minds that use Yantrik models could not be set to use it ({why})").into(),
                    );
                }
            }
        });
    });
}

/// "Choose a mind", the one button of the calm answer on a machine with no mind (#1989): the first run's "Who should do the
/// thinking?", where "Not now" is still an answer and leads back to the desktop. Only the person's own press gets here (the line's
/// button; `say_lane::wire`), and nothing is chosen for them.
pub fn open_chooser(ui: &App) {
    // The live system's screen 2 is the disk installer: there is no chooser to open, and the button is not offered (`chat.rs`).
    if !yantrik_say::no_mind::button_offered(ui.get_onboard_installer_mode()) {
        return;
    }
    ui.set_fr_step(2);
    ui.set_current_screen(FIRST_RUN_SCREEN);
    ui.invoke_navigate(FIRST_RUN_SCREEN);
}

// ── The first success, in the chat ─────────────────────────────────────────────────────────

/// What the chat says when the first reply came from the desktop, not a model.
pub const NOT_SET_UP_SENTENCE: &str =
    "Yantrik Companion did not answer: it is not set up to think yet. Choose who does the thinking in Settings \u{2192} AI, then try again.";
/// What the chat says when a model is set up and the offline responder answered because it could
/// not be reached: why, not "not set up", which would send the person to choose again.
pub fn unreachable_sentence(why: &str) -> String {
    format!("Yantrik Companion did not answer: it could not reach its model ({}). Try again, or choose another model in Settings \u{2192} AI.", why.trim().trim_end_matches('.'))
}

/// What the chat says when the first reply failed or did not come, naming the mind that was asked.
pub fn no_answer_sentence(mind: &str) -> String {
    format!("{} did not answer this time.", if mind.trim().is_empty() { "Yantrik Companion" } else { mind.trim() })
}

/// The first-run question, for Try again.
static FIRST_QUESTION: Mutex<String> = Mutex::new(String::new());

/// The person asked something in the chat: while the first run's chat is open, it is the question
/// whose answer decides "You're ready.", and anything said about an earlier one is cleared.
/// On the UI thread.
pub fn first_chat_asked(weak: &slint::Weak<App>, text: &str) {
    let Some(ui) = weak.upgrade() else { return };
    if ui.get_fr_chat() == 0 {
        return;
    }
    *lock(&FIRST_QUESTION) = text.to_string();
    ui.set_fr_chat_outcome("".into());
    ui.set_fr_chat_failure("".into());
}

/// A chat turn ended: `Ok` only for a model's words. While the first run's chat is open, this
/// is what lets "You're ready." show, or keeps the person there with the plain sentence and
/// Try again. Any thread.
pub fn first_chat_ended(weak: &slint::Weak<App>, outcome: Result<(), String>) {
    let weak = weak.clone();
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_fr_chat() == 0 {
            return;
        }
        match outcome {
            Ok(()) => {
                ui.set_fr_chat_outcome("answered".into());
                ui.set_fr_chat_failure("".into());
            }
            Err(why) => {
                tracing::info!("first run: the first reply was not an answer");
                ui.set_fr_chat_outcome("failed".into());
                ui.set_fr_chat_failure(why.into());
            }
        }
    });
}

/// One row per mind, with only the checks that run for it.
fn mind_rows(proofs: &dyn Proofs) -> Vec<MindRows> {
    proofs.minds().iter().map(|(id, n)| MindRows::new(id, n, &proofs.checks(id))).collect()
}

fn push_rows(ui: &App, state: &Mutex<State>) {
    let st = lock(state);
    ui.set_fr_minds(model_of(st.rows.iter().map(MindRows::to_ui).collect()));
    let done = st.rows.iter().all(MindRows::done);
    ui.set_fr_checks_done(done);
    ui.set_fr_checks_running(!done);
}

/// Setup can finish during the checks. Refresh completed results when the answerer changes.
pub(super) fn refresh_checks(ui: &App, host: &yantrik_harness::Host) {
    use slint::Model;
    if ui.get_fr_step() == 4 && ui.get_fr_checks_done() && !ui.get_fr_checks_running()
        && ui.get_fr_minds().row_data(0).is_some_and(|row| answering::needs_check(host, &row.id))
    {
        ui.invoke_fr_start_checks();
    }
}

/// Check the mind that answers. Each row says when it started.
fn start_checks(ui: &App, state: Arc<Mutex<State>>, proofs: Arc<dyn Proofs>) {
    ui.set_fr_checks_running(true);
    ui.set_fr_checks_done(false);
    ui.set_fr_minds(model_of(Vec::new()));
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // The active harness can change between picking an account and confirming sharing.
        // Pin one identity for all three rows, including their evidence.
        if let Some(row) = answering::current() {
            let mind = row.id.clone();
            lock(&state).rows = vec![row];
            for kind in CheckKind::ALL {
                set_row(&weak, &state, &mind, kind, CheckState::Checking(clock(chrono::Local::now())));
            }
            for (kind, proof) in CheckKind::ALL.into_iter().zip(answering::check(&mind)) {
                set_row(&weak, &state, &mind, kind, CheckState::Done(proof));
            }
            return;
        }
        lock(&state).rows = mind_rows(proofs.as_ref());
        let minds: Vec<(String, Vec<CheckKind>)> = lock(&state).rows.iter().map(|r| (r.id.clone(), r.checks.iter().map(|(k, _)| *k).collect())).collect();
        for (mind, kinds) in minds {
            for kind in kinds {
                set_row(&weak, &state, &mind, kind, CheckState::Checking(clock(chrono::Local::now())));
                let proof = match kind {
                    CheckKind::Answer => ask_the_mind(&mind),
                    CheckKind::Remember => proofs.remember(&mind),
                    CheckKind::Desktop => proofs.desktop(&mind),
                };
                set_row(&weak, &state, &mind, kind, CheckState::Done(proof));
            }
        }
    });
}

/// "Can it answer?", asked of the mind itself: the companion's own chat path, on whatever it now
/// runs on (the account just connected, or Yantrik models), not the account behind it. Only a
/// model's words pass; the not-set-up reply and a failed turn are the plain reason.
pub(crate) fn ask_the_mind(mind: &str) -> Proof {
    if mind != "companion" {
        return Proof::Attention {
            reason: "this build cannot ask this mind yet".into(),
            details: "only Yantrik Companion can be asked from the first run (the other minds come with #677)".into(),
        };
    }
    let Some(bridge) = BRIDGE.get() else {
        return Proof::Attention { reason: "Yantrik Companion is not running".into(), details: "no companion in this process".into() };
    };
    let started = std::time::Instant::now();
    // A real tool turn, checked for its answer: "Reply with the single word OK." passed on VM 542
    // while the person's first ask came back empty (`CompanionHandle::check_answer`).
    let said = bridge.handle().check_answer(std::time::Duration::from_secs(90));
    answer_proof(said, started.elapsed().as_millis())
}

/// What the mind's reply proves.
pub fn answer_proof(said: Result<String, crate::bridge::AskError>, ms: u128) -> Proof {
    use crate::bridge::AskError;
    match said {
        Ok(words) if !words.trim().is_empty() => {
            let words: String = words.trim().chars().take(60).collect();
            Proof::Passed { details: format!("Yantrik Companion answered in {ms} ms: \u{201c}{words}\u{201d}") }
        }
        Ok(_) => Proof::Attention { reason: "it answered with nothing".into(), details: format!("an empty reply after {ms} ms") },
        // Only when no model is set up at all.
        Err(AskError::NoModel) => Proof::Attention {
            reason: "it is not set up to think yet".into(),
            details: "the reply came from the desktop, not from a model".into(),
        },
        Err(AskError::Unreachable(why)) => Proof::Attention {
            reason: "it could not reach its model".into(),
            details: format!("the reply came from the desktop, because the model did not answer: {}", why.trim().trim_end_matches('.')),
        },
        Err(AskError::Failed(why)) => {
            let why = why.trim().trim_end_matches('.').to_string();
            Proof::Attention { reason: if why.is_empty() { "it did not answer".into() } else { why.clone() }, details: why }
        }
    }
}

fn set_row(weak: &slint::Weak<App>, state: &Arc<Mutex<State>>, mind: &str, kind: CheckKind, s: CheckState) {
    if let Some(r) = lock(state).rows.iter_mut().find(|r| r.id == mind) {
        r.set(kind, s);
    }
    let weak = weak.clone();
    let state = state.clone();
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = weak.upgrade() {
            push_rows(&ui, &state);
        }
    });
}

/// Read this to me: the screen's words through the same voices the voice runtime uses (Piper,
/// else the system's), on a thread of its own so the screen never waits on it.
pub(crate) fn speak(text: String) {
    std::thread::spawn(move || {
        let piper = yantrik_ml::PiperTTS::from_dir(Path::new("/opt/yantrik/models/tts"));
        let result = match piper {
            Ok(p) => p.speak(&text, None),
            Err(_) => yantrik_ml::TTSEngine::new().and_then(|t| t.speak(&text, None)),
        };
        if result.is_err() {
            tracing::warn!("first run: could not read the screen aloud");
        }
    });
}

/// The base slug for an account. Actual saved ids can carry a suffix for a second key.
#[cfg(test)]
pub fn account_id(entry: &ProviderStoreEntry) -> String {
    let s = crate::ai_accounts::account::slug(&entry.name);
    if s.is_empty() { crate::ai_accounts::account::slug(&entry.provider_type) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Signs;
    impl Lane for Signs {
        fn browser_sign_in(&self, p: &str) -> bool {
            p == "openrouter"
        }
        fn sign_in(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn downloadable(&self) -> Option<LocalModel> {
            Some(LocalModel { bytes: 2_500_000_000, present: false })
        }
    }

    #[test]
    fn the_full_provider_list_stays_behind_the_cards() {
        let every = every_card(&PendingLane);
        let known = KNOWN_PROVIDERS.iter().filter(|p| !p.id.is_empty()).count();
        assert_eq!(every.len(), known, "every provider the catalogue knows, expert tier included");
        for id in ["anthropic", "openai", "ollama", "llamacpp", "nvidia-nim", "cloudflare", "litellm"] {
            assert!(every.iter().any(|c| c.id == id), "{id}");
        }
    }

    #[test]
    fn named_cards_say_one_plain_line_and_an_honest_need() {
        let cards = featured_cards(&[], None, &PendingLane);
        let claude = cards.iter().find(|c| c.id == "anthropic").unwrap();
        assert_eq!(claude.name, "Claude");
        assert_eq!(claude.line, "online, careful with words");
        assert_eq!(claude.needs, "needs an Anthropic account");
        assert!(cards.iter().all(|c| !c.needs.is_empty() && !c.line.is_empty()));
        assert_eq!(cards.iter().find(|c| c.id == "openai").unwrap().needs, "needs an OpenAI account");
        assert!(every_card(&PendingLane).iter().find(|c| c.id == "ollama").unwrap().needs.contains("running"));
    }

    fn found(host: &str, models: &[&str]) -> Found {
        Found {
            base_url: format!("http://{host}/v1"),
            host: host.into(),
            runtime: "llamacpp",
            models: models.iter().map(|m| m.to_string()).collect(),
            on_this_computer: false,
        }
    }

    /// 13 Oct: the six cards a person with no account saw were all paid accounts. What works for
    /// them leads: a model found running, then this computer's, then the free one, then accounts.
    #[test]
    fn the_cards_lead_with_what_works_without_an_account() {
        let here = LocalModel { bytes: 2_740_000_000, present: true };
        let cards = featured_cards(&[found("192.168.1.5:8080", &["qwen3.8-flash"])], Some(&here), &PendingLane);
        let ids: Vec<&str> = cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["nearby:http://192.168.1.5:8080/v1", THIS_COMPUTER, FREE, "anthropic", "openai", "gemini", "deepseek", "openrouter", "nvidia-nim"]
        );
        assert_eq!(
            (cards[0].name.as_str(), cards[0].line.as_str()),
            ("On 192.168.1.5, another computer on this network", "qwen3.8-flash on 192.168.1.5:8080")
        );
        assert!(cards[2].needs.starts_with("needs a free Groq account"), "{}", cards[2].needs);
        let paid = cards.iter().filter(|c| c.group == "cloud" || c.group == "aggregator").count();
        assert_eq!(paid, FEATURED.len(), "the accounts are still all there, after");
    }

    #[test]
    fn exactly_one_card_is_recommended_with_its_reason() {
        let here = Found { on_this_computer: true, ..found("127.0.0.1:11434", &["a", "b"]) };
        let with_found = featured_cards(&[found("10.0.0.7:11434", &["c"]), here], None, &PendingLane);
        let marked: Vec<&Card> = with_found.iter().filter(|c| !c.recommended.is_empty()).collect();
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0].id, "nearby:http://127.0.0.1:11434/v1", "a model already running here is the one to choose");
        assert!(marked[0].recommended.starts_with("Recommended: ") && marked[0].recommended.contains("nothing to sign up for"));
        assert!(marked[0].caution.is_empty(), "nothing it says leaves this computer");
        // Nothing found: the free one, for its reason.
        let without = featured_cards(&[], None, &PendingLane);
        let marked: Vec<&Card> = without.iter().filter(|c| !c.recommended.is_empty()).collect();
        assert_eq!((marked.len(), marked[0].id.as_str()), (1, FREE));
        assert!(marked[0].recommended.contains("free"), "{}", marked[0].recommended);
        assert_eq!(without[0].id, FREE, "and it leads");
    }

    /// Review of #801: on a shared network anyone can answer the look. A model on another computer
    /// is never Recommended, and its card says the conversations go to that computer.
    #[test]
    fn a_model_on_another_computer_is_never_recommended_and_says_where_conversations_go() {
        let cards = featured_cards(&[found("192.168.1.5:8080", &["qwen3.8-flash"])], None, &PendingLane);
        let network = &cards[0];
        assert_eq!(network.group, NETWORK);
        assert!(network.recommended.is_empty(), "{}", network.recommended);
        assert_eq!(network.caution, "Your conversations go to that computer. Choose it only if it's yours.");
        assert_eq!(network.name, "On 192.168.1.5, another computer on this network");
        let marked: Vec<&Card> = cards.iter().filter(|c| !c.recommended.is_empty()).collect();
        assert_eq!((marked.len(), marked[0].id.as_str()), (1, FREE), "the free one keeps it, as with nothing found");
        assert!(cards.iter().filter(|c| c.id != network.id).all(|c| c.caution.is_empty()));
    }

    #[test]
    fn a_found_card_is_found_again_by_its_id() {
        let f = [found("192.168.1.5:8080", &["m"])];
        let c = find_card(&f[0].card_id(), &f, None, &PendingLane).unwrap();
        assert_eq!(c.name, "On 192.168.1.5, another computer on this network");
        assert_eq!(c.caution, NETWORK_CAUTION, "found again, it still says where conversations go");
        assert!(find_card("nearby:http://elsewhere/v1", &f, None, &PendingLane).is_none());
        let here = Found { on_this_computer: true, ..f[0].clone() };
        assert_eq!(found_card(&here).name, "Found on this computer");
    }

    #[test]
    fn the_network_look_says_what_it_found_or_why_not() {
        assert_eq!(nearby_words(&Ok(vec![])).0, "none");
        let (status, words) = nearby_words(&Ok(vec![found("a:1", &["m"])]));
        assert_eq!(status, "found");
        assert!(words.contains("first in the list"), "{words}");
        assert!(nearby_words(&Ok(vec![found("a:1", &["m"]), found("b:2", &["n"])])).1.starts_with("Found 2"));
        assert!(nearby_words(&Err("this computer is not on a network".into())).1.contains("not on a network"));
    }

    #[test]
    fn this_computer_is_offered_only_when_a_model_is_here_or_downloadable_with_its_size() {
        assert!(!featured_cards(&[], None, &PendingLane).iter().any(|c| c.id == THIS_COMPUTER));
        let here = LocalModel { bytes: 2_740_000_000, present: true };
        let cards = featured_cards(&[], Some(&here), &PendingLane);
        let c = cards.iter().find(|c| c.id == THIS_COMPUTER).unwrap();
        assert_eq!((c.name.as_str(), c.line.as_str(), c.needs.as_str()), ("On this computer", "private, slower", "already here (2.7 GB)"));
        let fetch = Signs.downloadable().unwrap();
        assert_eq!(this_computer_card(&fetch).needs, "downloads 2.5 GB");
    }

    #[test]
    fn a_model_on_disk_is_found_by_its_size_and_an_empty_dir_offers_none() {
        let dir = std::env::temp_dir().join(format!("fr-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(local_model_in(&dir), None);
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert_eq!(local_model_in(&dir), None);
        std::fs::write(dir.join("yantrik-4b.gguf"), vec![0u8; 4096]).unwrap();
        assert_eq!(local_model_in(&dir), Some(LocalModel { bytes: 4096, present: true }));
        assert_eq!(local_model_in(&dir.join("missing")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn browser_sign_in_is_offered_only_where_the_backend_has_it() {
        assert!(every_card(&PendingLane).iter().all(|c| !c.browser_sign_in), "the stub offers none");
        let with = every_card(&Signs);
        assert!(with.iter().find(|c| c.id == "openrouter").unwrap().browser_sign_in);
        assert!(!with.iter().find(|c| c.id == "anthropic").unwrap().browser_sign_in);
        assert!(PendingLane.sign_in("openrouter").is_err());
    }

    #[test]
    fn show_me_where_is_offered_only_for_a_known_key_page() {
        assert!(key_page("anthropic").unwrap().starts_with("https://"));
        assert_eq!(key_page("custom"), None);
        let every = every_card(&PendingLane);
        assert!(every.iter().find(|c| c.id == "anthropic").unwrap().key_help);
        assert!(!every.iter().find(|c| c.id == "ollama").unwrap().key_help);
    }

    #[test]
    fn a_row_goes_not_checked_then_checking_with_its_start_then_passed_or_the_reason() {
        let mut m = MindRows::new("companion", "Yantrik Companion", &CheckKind::ALL);
        assert_eq!(m.checks[0].1.words(), "Not checked yet");
        assert_eq!(m.words(), "Not checked yet");
        m.set(CheckKind::Answer, CheckState::Checking("2:16".into()));
        assert_eq!(m.checks[0].1.words(), "Checking (started 2:16)");
        assert_eq!(m.checks[0].1.state(), "checking");
        m.set(CheckKind::Answer, CheckState::Done(Proof::Passed { details: "x".into() }));
        assert_eq!(m.checks[0].1.words(), "Passed");
        m.set(CheckKind::Remember, CheckState::Done(Proof::Attention { reason: "the note did not come back".into(), details: "".into() }));
        assert_eq!(m.checks[1].1.words(), "Needs attention: the note did not come back");
        assert!(!m.done());
        m.set(CheckKind::Desktop, CheckState::Done(Proof::Passed { details: "".into() }));
        assert!(m.done() && !m.ok());
        assert_eq!(m.words(), "Needs attention: the note did not come back");
        m.set(CheckKind::Remember, CheckState::Done(Proof::Passed { details: "".into() }));
        assert_eq!(m.words(), "Ready");
    }

    #[test]
    fn no_row_words_are_a_percentage_or_a_spinner() {
        let states = [
            CheckState::NotChecked,
            CheckState::Checking("9:05".into()),
            CheckState::Done(Proof::Passed { details: String::new() }),
            CheckState::Done(Proof::Attention { reason: "r".into(), details: String::new() }),
        ];
        for s in states {
            let w = s.words();
            assert!(!w.contains('%') && !w.contains("...") && !w.contains('…'), "{w}");
        }
    }

    #[test]
    fn the_clock_reads_like_a_person_says_it() {
        use chrono::TimeZone;
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 11, 14, 16, 42).unwrap();
        assert_eq!(clock(t), "2:16");
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 11, 9, 5, 0).unwrap();
        assert_eq!(clock(t), "9:05");
    }

    /// 13 Oct: "Needs attention: this build cannot check memory yet" on a fresh VM read as a
    /// broken system. Every row drawn is a check that runs; none is a stub.
    #[test]
    fn no_check_row_is_a_stub() {
        let p = CompanionProofs;
        assert_eq!(p.checks("companion"), CheckKind::ALL.to_vec(), "the built-in companion's three checks are real");
        assert_eq!(p.checks("hermes"), vec![CheckKind::Answer], "a mind without a real proof shows only the check that runs");
        let rows = mind_rows(&p);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].checks.len(), 3);
        let src = include_str!("onboarding.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for stub in ["cannot check memory yet", "cannot check the desktop link yet", "PendingProofs"] {
            assert!(!body.contains(stub), "the first run still carries {stub}");
        }
        // With no companion in this process, the checks say so; they never pass unseen.
        assert!(matches!(p.remember("companion"), Proof::Attention { .. }));
        assert!(matches!(p.desktop("companion"), Proof::Attention { .. }));
    }

    #[test]
    fn the_private_lane_keeps_personal_things_on_this_computer_first() {
        let lan = ("lan-ollama/llama3".to_string(), "http://192.168.1.5:11434/v1".to_string());
        let here = ("on-this-computer-qwen-3-5-4b/qwen3.5-4b".to_string(), "http://127.0.0.1:8341/v1".to_string());
        assert_eq!(lane_model(&[lan.clone(), here.clone()]).as_deref(), Some(here.0.as_str()));
        assert_eq!(lane_model(&[lan.clone()]).as_deref(), Some(lan.0.as_str()));
        assert_eq!(lane_model(&[]), None, "no lane: refused with the reason, nothing shared");
        assert_eq!(Sharing::parse("share"), Some(Sharing::Share));
        assert_eq!(Sharing::parse("private-lane"), Some(Sharing::PrivateLane));
        assert_eq!(Sharing::parse("off"), Some(Sharing::Off));
        assert_eq!(Sharing::parse("local"), None, "a model on this computer has nothing to share");
    }

    #[test]
    fn the_account_id_is_the_one_ai_accounts_gives_the_saved_provider() {
        let e = ProviderStoreEntry {
            id: "anthropic-onboarding".into(),
            name: "Anthropic".into(),
            provider_type: "anthropic".into(),
            base_url: "https://api.anthropic.com/v1".into(),
            api_key: Some("k".into()),
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "x-api-key".into(),
            is_primary: true,
            is_fallback: false,
            model: String::new(),
        };
        assert_eq!(account_id(&e), "anthropic");
        let ids: Vec<String> = crate::ai_accounts::account::accounts(&[e], &[], &Default::default(), &Default::default())
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, ["anthropic"]);
    }

    fn an_account(provider: &str, model: &str) -> crate::ai_accounts::account::Account {
        let e = ProviderStoreEntry {
            id: format!("{provider}-onboarding"),
            name: provider.into(),
            provider_type: provider.into(),
            base_url: "https://example.com/v1".into(),
            api_key: Some("k".into()),
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "bearer".into(),
            is_primary: true,
            is_fallback: false,
            model: model.into(),
        };
        crate::ai_accounts::account::accounts(&[e], &[], &Default::default(), &Default::default()).remove(0)
    }

    fn listed(ids: &[&str]) -> Vec<crate::wire::provider_models::ListedModel> {
        ids.iter().map(|id| crate::wire::provider_models::ListedModel { id: id.to_string(), name: id.to_string(), size_bytes: 0, remote: false, native: false }).collect()
    }

    #[test]
    fn the_model_step_offers_what_the_account_lists_and_picks_none() {
        let got = model_choices(&an_account("openai", ""), Some(Ok(listed(&["gpt-x", "gpt-y", "gpt-z"])))).unwrap();
        let ids: Vec<&str> = got.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gpt-x", "gpt-y", "gpt-z"], "every listed model, in the account's order, none chosen");
        // A provider with no list of its own offers its hand-kept one, not a guess.
        let curated = model_choices(&an_account("perplexity", ""), None).unwrap();
        assert!(curated.iter().any(|m| m.id == "sonar"));
    }

    #[test]
    fn a_late_list_or_answer_cannot_replace_the_next_account() {
        let attempts = Attempts(std::sync::atomic::AtomicU64::new(0));
        let a = attempts.next();
        let b = attempts.next();
        assert!(!attempts.current(a));
        assert!(attempts.current(b));
        attempts.next(); // Choose another, even without starting a new listing.
        assert!(!attempts.current(b));
    }

    #[test]
    fn limits_follow_the_entry_even_with_two_keys_for_the_same_model() {
        let first = an_account("groq", "same");
        let mut second = first.clone();
        second.entry = Some("second".into());
        second.id = "groq-2".into();
        assert!(saved_account(std::slice::from_ref(&first), "second").is_none());
        assert_eq!(saved_account(&[first, second], "second").as_deref(), Some("groq-2"));
    }

    #[test]
    fn a_failed_or_empty_listing_is_the_plain_reason_not_a_default() {
        use crate::wire::provider_models::ListError;
        let refused = model_choices(&an_account("openai", ""), Some(Err(ListError::KeyRefused))).unwrap_err();
        assert!(refused.contains("refused"), "{refused}");
        let empty = model_choices(&an_account("openai", ""), Some(Ok(Vec::new()))).unwrap_err();
        assert!(empty.contains("no model"), "{empty}");
        let no_tools = model_choices(&an_account("groq", ""), Some(Ok(listed(&["whisper-large-v3"])))).unwrap_err();
        assert!(no_tools.contains("tools"), "{no_tools}");
    }

    /// The owner's release gate: nothing on screen shows, or silently picks, a model the person
    /// did not configure. No catalogue default and no first-in-the-list anywhere in the first run.
    #[test]
    fn the_first_run_never_picks_a_model_for_the_person() {
        let src = include_str!("onboarding.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for banned in ["default_model_for", "pick_model(&", "models.first()", ".first().map(|m| m.id"] {
            assert!(!body.contains(banned), "the first run uses {banned}");
        }
        let slint = include_str!("../../../yantrik-ui-slint/ui/onboarding_first_run.slint");
        assert!(slint.contains("in-out property <string> chosen-model: \"\";"), "no model is chosen before the person chooses");
        assert!(!slint.contains("yantrik-4b") && !body.contains("yantrik-4b"));
    }

    #[test]
    fn can_it_answer_passes_only_on_the_minds_own_words() {
        use crate::bridge::AskError;
        assert!(matches!(answer_proof(Ok("OK".into()), 420), Proof::Passed { .. }));
        match answer_proof(Err(AskError::NoModel), 5) {
            Proof::Attention { reason, .. } => assert_eq!(reason, "it is not set up to think yet"),
            p => panic!("{p:?}"),
        }
        match answer_proof(Err(AskError::Failed("companion timed out".into())), 90_000) {
            Proof::Attention { reason, .. } => assert_eq!(reason, "companion timed out"),
            p => panic!("{p:?}"),
        }
        // VM 542, 16 Oct 2026: Claude refused every turn, and the check said "not set up".
        let refused = yantrik_ml::ProviderRefused::of(
            400,
            "https://api.anthropic.com/v1",
            r#"{"error":{"code":"invalid_request_error","message":"`temperature` is deprecated for this model."}}"#,
            None,
        )
        .unwrap();
        match answer_proof(Err(AskError::Failed(refused.said())), 900) {
            Proof::Attention { reason, .. } => {
                assert!(reason.starts_with("Claude refused the request: `temperature` is deprecated for this model"), "{reason}");
            }
            p => panic!("{p:?}"),
        }
        match answer_proof(Err(AskError::Unreachable("API request failed: connection refused".into())), 900) {
            Proof::Attention { reason, details } => {
                assert_eq!(reason, "it could not reach its model");
                assert!(details.ends_with("API request failed: connection refused"), "{details}");
            }
            p => panic!("{p:?}"),
        }
        assert_eq!(
            unreachable_sentence("connection refused."),
            "Yantrik Companion did not answer: it could not reach its model (connection refused). Try again, or choose another model in Settings \u{2192} AI."
        );
        assert!(matches!(answer_proof(Ok("  ".into()), 1), Proof::Attention { .. }));
        assert!(matches!(ask_the_mind("hermes"), Proof::Attention { .. }), "a mind it cannot ask is not passed");
    }

    #[test]
    fn a_provider_whose_address_needs_filling_goes_to_advanced() {
        let cf = needs_filling("cloudflare").expect("Cloudflare's address has {account_id}");
        assert!(cf.contains('{'), "{cf}");
        assert_eq!(needs_filling("anthropic"), None);
        for p in KNOWN_PROVIDERS.iter().filter(|p| !p.id.is_empty()) {
            assert_eq!(needs_filling(p.id).is_some(), p.url_needs_filling(), "{}", p.id);
        }
    }

    #[test]
    fn a_first_boot_without_the_installer_asks_the_name_and_nothing_else() {
        assert!(asks_name(false, ""), "no installer, no name: ask");
        assert!(asks_name(false, "User"), "the config's placeholder is not a name");
        assert!(!asks_name(true, ""), "the installer asked already");
        assert!(!asks_name(false, "Asha"), "a name already kept is not asked again");
        let slint = include_str!("../../../yantrik-ui-slint/ui/onboarding_first_run.slint");
        assert!(slint.contains("What should your minds call you?") && slint.contains("You can leave this empty."));
        for hidden in ["interests", "Interests", "Where do you live", "companion's name", "Name your companion"] {
            assert!(!slint.contains(hidden), "the first run asks \"{hidden}\"");
        }
    }

    #[test]
    fn the_sharing_sentence_is_the_one_ai_accounts_records() {
        let slint = include_str!("../../../yantrik-ui-slint/ui/onboarding_first_run.slint");
        let line = crate::ai_accounts::onboarding::share_line("Claude");
        let (head, tail) = line.split_once("Claude").unwrap();
        assert!(slint.contains(&format!("\"{head}\"")), "{head}");
        assert!(slint.contains(&format!("\"{tail}\"")), "{tail}");
    }

    #[test]
    fn the_private_lane_offer_states_its_size_or_is_absent() {
        assert_eq!(private_lane_words(None), "");
        let w = private_lane_words(Some(&LocalModel { bytes: 2_500_000_000, present: false }));
        assert!(w.contains("2.5 GB") && w.contains("slower"), "{w}");
    }

    #[test]
    fn what_is_shared_is_listed_plainly() {
        assert!(SHARED_ITEMS.contains(&"Your name") && SHARED_ITEMS.contains(&"Your town"));
        assert!(SHARED_ITEMS.contains(&"The app you're in"));
    }

    #[test]
    fn the_text_size_and_sharing_choice_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("fr-saved-{}", std::process::id()));
        let path = dir.join("first-run.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_saved(&path), Saved::default());
        update_saved(&path, |s| s.text_scale = 1.25);
        update_saved(&path, |s| s.sharing = "private-lane".into());
        let s = load_saved(&path);
        assert_eq!((s.text_scale, s.sharing.as_str()), (1.25, "private-lane"));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("key"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only the experience doc's plain words, on every screen of the first run.
    #[test]
    fn the_screens_use_the_plain_vocabulary() {
        let slint = include_str!("../../../yantrik-ui-slint/ui/onboarding_first_run.slint");
        let shown: String = slint
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter_map(|l| l.split_once("text: \"").or_else(|| l.split_once("label: \"")).map(|(_, r)| r))
            .collect::<Vec<_>>()
            .join("\n");
        for word in ["Lens", "harness", "Witness", "thread", "private lane", "attach", "Decline", "Error", "LLM", "API"] {
            assert!(!shown.contains(word), "a screen says \"{word}\"");
        }
        for want in ["Welcome to Yantrik.", "Make text bigger", "Read this to me", "Get started", "Who should do the thinking?",
                     "Connect account", "Paste a key", "Show me where to find it", "Advanced", "What's shared?",
                     "Use my private model instead", "This choice controls personal details", "Companion still go to ", "Getting your minds ready", "Your minds", "Add another mind"] {
            assert!(slint.contains(want), "{want}");
        }
    }

    /// The default mind's install starts from the model step's success, and from nowhere else in
    /// the first run: not from the installer's live screens, and not before a pick.
    #[test]
    fn the_default_mind_starts_only_once_the_pick_has_taken() {
        let src = include_str!("onboarding.rs");
        let body = &src[src.find("fn prove_and_pick").unwrap()..src.find("// ── The first success").unwrap()];
        assert_eq!(body.matches("set_up_default_mind(ui);").count(), 1);
        assert!(body.contains("if saved {\n        show_new_backend(ui);\n        if picked {\n            set_up_default_mind(ui);"));
        let setup = &src[src.find("fn set_up_default_mind").unwrap()..];
        assert!(setup[..setup.find("\n}\n").unwrap()].contains("get_fr_in_installer()"));
    }

    #[test]
    fn not_now_during_a_save_finishes_setup_without_overwriting_the_next_page() {
        let src = include_str!("onboarding.rs");
        for (start, finish) in [
            ("fn prove_and_pick(", "finish_pick(&ui, result.is_ok(), picked.is_ok());"),
            ("fn retry_pick(", "finish_pick(&ui, true, picked.is_ok());"),
        ] {
            let body = src.split_once(start).unwrap().1.split_once("\n}\n").unwrap().0;
            let posted = body.split_once("timer_census::post(").unwrap().1;
            let guard = posted.find("if !ATTEMPTS.current(attempt) { return; }").unwrap();
            assert!(posted.find(finish).unwrap() < guard, "{start} must complete the saved pick");
            assert!(posted.find("ui.set_fr_connect_status(").unwrap() > guard, "{start} must ignore stale page updates");
        }
    }

    /// The first run asks the built-in companion, never the harness Mind (id `mind`), so it must not
    /// credit the companion's answer, or its failure, to the harness Mind by name (yantrik-mind-3e,
    /// 11 Oct).
    #[test]
    fn the_first_run_never_calls_the_companion_yantrik_mind() {
        let harness_mind = ["Yantrik", " Mind"].concat();
        assert!(!include_str!("onboarding.rs").contains(&harness_mind));
        assert!(NOT_SET_UP_SENTENCE.starts_with("Yantrik Companion"));
        assert_eq!(no_answer_sentence(""), "Yantrik Companion did not answer this time.");
        assert_eq!(no_answer_sentence("Pi"), "Pi did not answer this time.", "whoever was asked");
    }
}
