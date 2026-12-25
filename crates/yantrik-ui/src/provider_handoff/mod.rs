//! Giving a harness one of the person's saved providers, through that harness's own config.
//!
//! The rule this keeps (Pranab, 2026-09-15): each harness keeps its own settings — the Mind, Hermes,
//! Pi, OpenClaw, DeepSeek — and the OS provides the interface to reach them, not a copy of their
//! configuration. The harness protocol still carries no endpoint, model or key. What this adds is
//! one explicit action a person takes on one harness at a time: "use this provider", which writes
//! into that harness's own file the way the person would by hand, after a card that names the
//! provider, the address its key goes to, every file it will touch and whether the harness restarts.
//!
//! What it guarantees:
//! - **Nothing without a click.** No write at boot, on attach, or when a provider changes.
//! - **Keys go only where the person pointed them**, in a file at mode 600 that the harness
//!   already reads, written through `crate::private_file` (a fresh 600 temp file, no link
//!   followed, published in one step). Any address may be given, and the card names it — and
//!   says when it is not the provider's own (`address`); a saved key does not follow an edited
//!   address to a new host (`provider_panel::key_follows`). The card, the marker and every log
//!   line carry the provider's name, the address and the file's path, never the key.
//! - **The person's own file is kept.** The first time a file is written it is copied aside, and
//!   that copy is never replaced — not by a second assignment, not after an attempt that failed
//!   halfway. Revert puts it back, or removes the written file when there was none.
//! - **Revert touches only the adapter's own files**, whatever the marker says, and restarts only
//!   the adapter's own unit.
//!
//! One module per harness under this one; each knows only its own file format.
//!
//! **Yantrik models** (#673) is the same action with the local model gateway as the provider:
//! [`GATEWAY_ID`]. The harness is written the gateway's address, a model as `<account>/<model>`,
//! and a token of its own ([`Token`]) — never a key — and the token is registered with the
//! gateway when the plan is applied and revoked by Revert. A harness that is never given it keeps
//! its own models, and the picker says "uses its own models".

pub(crate) mod companion;
pub(crate) mod reload;
mod apply;
mod deepseek;
mod hermes;

/// Same test as the updater: a personal installation with no root-owned move marker.
pub(crate) fn hermes_needs_move() -> bool {
    let dir = crate::wire::harness_provider::home_dir().join(".hermes");
    !hermes::moved()
        && std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
        && dir.join("config.yaml").is_file()
}
mod mind;
mod openclaw;
mod pi;
mod pi_room;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod keep;
mod progress;
mod replaced;
pub(crate) use apply::{apply, backup_path, revert};
#[cfg(test)]
pub(crate) use pi_room::plan_for_new_pick as pi_plan_for_new_pick;
pub(crate) use pi_room::{refresh as pi_refresh, Outcome as PiRefresh};
use crate::private_file::{self, Publish};
use crate::wire::settings::ProviderStoreEntry;

/// One file a plan writes.
pub(crate) struct Write {
    pub path: PathBuf,
    /// The whole new file. It can hold a key, so it is never printed: see the Debug below.
    pub content: String,
    /// What this file is, for the card: "its address, model and key".
    pub what: String,
}

impl std::fmt::Debug for Write {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Write").field("path", &self.path).field("what", &self.what).finish_non_exhaustive()
    }
}

/// The provider id that means the local model gateway ("Use Yantrik models").
pub(crate) const GATEWAY_ID: &str = "yantrik-models";
/// How the gateway is named on a card and a row.
pub(crate) const GATEWAY_NAME: &str = "Yantrik models";

/// A gateway token, or a body that carries one. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Token(pub String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<redacted>")
    }
}

/// What "Use Yantrik models" gives a harness: the gateway's address, a token of its own, the model
/// to start on, and every model the catalogue has (for a harness that keeps a list, as Pi does).
#[derive(Debug)]
pub(crate) struct Offer {
    pub token: Token,
    /// `<account>/<model>`.
    pub model: String,
    pub models: Vec<crate::ai_accounts::models::CatalogueModel>,
    /// What each model of `models` takes in one request, by its id (`<account>/<model>`), for a
    /// harness that is told its models' room (Pi). A model left out has an unknown room.
    pub rooms: std::collections::HashMap<String, yantrik_gateway::Room>,
}

impl Offer {
    /// The room of the model `id`, unknown when the account does not say.
    pub fn room_of(&self, id: &str) -> yantrik_gateway::Room {
        self.rooms.get(id).copied().unwrap_or_default()
    }

    pub fn base_url(&self) -> String {
        yantrik_gateway::base_url()
    }
}

/// What assigning a provider to a harness will do, before anything is done.
#[derive(Debug)]
pub(crate) struct Plan {
    pub harness: String,
    pub harness_name: String,
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    /// The address the harness will send requests — and the key — to.
    pub destination: String,
    /// The provider's own address, when `destination` is another one.
    pub own_address: Option<String>,
    pub writes: Vec<Write>,
    /// The user unit to restart so the harness reads its new settings, when it is running.
    pub restart: Option<String>,
    /// The gateway token this plan writes, registered with the gateway once it is applied.
    pub token: Option<Token>,
    /// The harness keeps a memory of the person, so its requests carry private context.
    pub private_context: bool,
    /// For the Mind, which keeps its settings itself: the body sent to its own `POST /provider`
    /// (yantrik-mind E.PROV1) in place of a file. It holds the token.
    pub mind_post: Option<Token>,
    /// For a harness that has moved to the mind account (Hermes, #411): its config is in that
    /// account's home, so the settings go to the updater's root-side helper (`hermes::post_model`)
    /// in place of a file. It holds the token.
    pub moved_post: Option<Token>,
    /// The plan writes some of the adapter's files, not all (Pi's room refresh, #1402): the record
    /// of the others is kept, so Revert still puts them back.
    pub partial: bool,
}

impl Plan {
    /// The card's text: provider, address and model, every file by path and what it is, and the
    /// restart. Never the key.
    pub fn card(&self, home: &Path) -> String {
        let mut lines = vec![format!(
            "{} will use {} at {} with {}.",
            self.harness_name,
            self.provider_name,
            self.where_to(),
            self.model
        )];
        if self.destination.starts_with("http://") && !is_local(&self.destination) {
            lines.push("This address is plain http: the key would cross the network unencrypted.".into());
        }
        if self.token.is_some() {
            lines.push("It is given a token for the desktop's model gateway, never a key: the keys stay with the desktop, and Revert withdraws the token.".into());
            lines.push(format!("It asks for whichever model you pick for it in the ask bar; that is {} now.", self.model));
            if self.private_context {
                lines.push(format!(
                    "{} remembers things about you; where they go is your choice per account (Settings → AI & Intelligence → AI accounts).",
                    self.harness_name
                ));
            }
        }
        if self.mind_post.is_some() {
            lines.push(String::new());
            lines.push(format!("This is sent to {} through its own provider setting, on your memory socket; it keeps it in its own settings.", self.harness_name));
            lines.push("Revert asks it to go back to its own provider.".into());
            return lines.join("\n");
        }
        lines.push(String::new());
        lines.push("This writes:".into());
        for w in &self.writes {
            lines.push(format!("  • {} — {}", display(&w.path, home), w.what));
        }
        lines.push(String::new());
        lines.push("Your current file is kept, and Revert puts it back.".into());
        if let Some(unit) = &self.restart {
            lines.push(format!("{} restarts if it is running.", unit.trim_end_matches(".service")));
        }
        lines.join("\n")
    }

    /// One sentence for an approval card: who gets which provider, where its key goes, which files.
    pub fn sentence(&self, home: &Path) -> String {
        let files: Vec<String> = self.writes.iter().map(|w| display(&w.path, home)).collect();
        if self.token.is_some() {
            return format!(
                "{} will use {} through the desktop's model gateway with {}: writes {} with a gateway token (no key), and keeps your own copy for Revert.",
                self.harness_name,
                self.provider_name,
                self.model,
                if files.is_empty() { format!("{}'s own provider setting", self.harness_name) } else { files.join(", ") }
            );
        }
        format!(
            "{} will use {} at {} with {}: writes {} with the provider's key, and keeps your own copy for Revert.",
            self.harness_name,
            self.provider_name,
            self.where_to(),
            self.model,
            files.join(", ")
        )
    }

    /// The address, and when it is not the provider's own, whose it is not. The host is the
    /// drawable one (`shown_host`, the one rule): for `https://user:p/w@aig.example/v1` the raw
    /// `host` is "user:p", part of the key (review of #856, finding 1). Whether the key may cross
    /// plain http is still decided on the address as it is (`card`).
    fn where_to(&self) -> String {
        let at = match crate::runs_on::identity::shown_host(&self.destination) {
            h if h.is_empty() => "an address not shown, as it may hold sign-in details".to_string(),
            h => h,
        };
        match &self.own_address {
            Some(own) => format!("{at} (not {}'s own address, {own})", self.provider_name),
            None => at,
        }
    }
}

/// What the row reads: which provider a harness was given, and what to undo. No key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Marker {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub at: String,
    pub files: Vec<Touched>,
    /// Words for the person from this apply that are not in a file (moved Hermes: where its own
    /// account's tool kept their model settings). Not stored.
    #[serde(skip)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Touched {
    pub path: PathBuf,
    /// The person's own file, kept aside the first time; `None` when there was none.
    pub backup: Option<PathBuf>,
    /// The backup was found, not made: no marker named it. Revert puts its content back, then sets it
    /// aside (`.found-*`) and never deletes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
    /// Copies (`.yantrik-replaced-*`) of the person's live file, made before it was written over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced: Vec<PathBuf>,
    /// sha256 of what was written to `path`: a live file that differs has been edited since, and is
    /// copied before anything writes over it. `None` in a marker from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    /// Revert has put this file back; a retry of Revert skips it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restored: bool,
}

impl Marker {
    /// What Apply kept of the person's own config, in words, if it kept anything.
    pub(crate) fn replaced_note(&self) -> Option<String> {
        let mut notes: Vec<String> = self.files.iter().filter(|t| !t.replaced.is_empty()).map(replaced::apply_sentence).collect();
        notes.extend(self.note.clone());
        (!notes.is_empty()).then(|| notes.join(" "))
    }
}

/// A harness that can be given a provider.
pub(crate) trait Handoff: Send + Sync {
    fn harness(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// Every file this adapter ever writes. Revert touches these and nothing else, whatever the
    /// marker says: the marker is a file too, and something else running as the person could
    /// have written it.
    fn files(&self, home: &Path) -> Vec<PathBuf>;
    /// The unit that runs it, restarted after a change. From here, never from the marker.
    fn unit(&self) -> Option<&'static str>;
    fn plan(&self, home: &Path, provider: &ProviderStoreEntry) -> Result<Plan, String>;
    /// "Use Yantrik models": the harness's own config pointed at the gateway with `offer`.
    fn plan_gateway(&self, home: &Path, offer: &Offer) -> Result<Plan, String>;
    /// Whether a provider saved in Settings can be given to it directly ("Use a provider"); the
    /// others take only Yantrik models, and keep their own providers otherwise.
    fn takes_saved_provider(&self) -> bool {
        false
    }
    /// Whether its requests carry private context: every mind's do, since every mind has
    /// YantrikDB memory (design/onboarding-one-model-one-memory-2026-10-10.md). The person's choice
    /// per account (Share, Private lane, Off) then decides where they go, in the gateway.
    fn private_context(&self) -> bool {
        true
    }
    /// The model its own config asks the gateway for now: `picked`, or an `<account>/<model>` set
    /// there since. `None` when that config no longer points at the gateway, or cannot be read:
    /// then the gateway cannot say where its words go, and only what it reports is said. The
    /// Mind keeps its provider itself (no file here), and was given `picked`.
    fn asks_gateway_for(&self, _home: &Path) -> Option<String> {
        Some(yantrik_gateway::PICKED.into())
    }
    /// [`Handoff::asks_gateway_for`] read from the file now. Pi's `asks_gateway_for` keeps what it
    /// read (it is drawn on every refresh); what decides asks this one. The others read fresh already.
    fn asks_gateway_for_fresh(&self, home: &Path) -> Option<String> {
        self.asks_gateway_for(home)
    }
}

/// Whether a mind given Yantrik models is still on them, by what it reports. Only the Mind needs
/// this: it keeps its provider in its own settings, which the desktop does not read, and can be
/// moved off the gateway there while the marker stays. What it reports
/// ("yantrik-gateway:picked", "ollama-cloud:deepseek-v4.1-flash") says which; when it names another
/// provider, its own words are said, never the gateway's. Every other mind's config is read
/// ([`Handoff::asks_gateway_for`]).
pub(crate) fn still_on_gateway(harness: &str, detail: Option<&str>) -> bool {
    if harness != mind::ID {
        return true;
    }
    match detail.map(str::trim).filter(|d| !d.is_empty()) {
        None => true,
        Some(d) => d.contains(mind::SOURCE) || d.contains(yantrik_gateway::PICKED),
    }
}

/// The detail a mind's own rules must read (#1915): for the Mind, the words it sent
/// ("yantrik-gateway:picked"), apart from the line the shell lists in their place
/// ("Yantrik Mind \u{b7} qwen3.8:27b"), which is made for display and says nothing of where its
/// provider is set. `None` when the Mind sent nothing; the listing is never a stand-in for that.
/// Every other mind: what is listed, as before (their configs are what is read).
pub(crate) fn detail_to_judge(harness: &str, announced: Option<String>, listed: Option<String>) -> Option<String> {
    if harness == mind::ID { announced } else { listed }
}

/// Whether an address is this desktop's gateway, as `plan_gateway` writes it.
pub(crate) fn is_gateway(base_url: &str) -> bool {
    base_url.trim().trim_end_matches('/') == yantrik_gateway::base_url().trim_end_matches('/')
}

/// A non-empty string value of a JSON object.
pub(crate) fn text_of(m: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    m.get(key).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The harnesses that know how to take a provider, by id.
pub(crate) fn adapter_for(harness: &str) -> Option<&'static dyn Handoff> {
    match harness {
        "deepseek" => Some(&deepseek::DeepSeek),
        "pi" => Some(&pi::Pi),
        "hermes" => Some(&hermes::Hermes),
        "openclaw" => Some(&openclaw::OpenClaw),
        companion::ID => Some(&companion::Companion),
        mind::ID => Some(&mind::Mind),
        _ => None,
    }
}

/// At start: the companion's bridge for reloads, and its Yantrik models applied if it has them.
pub(crate) fn start_companion(home: &Path, bridge: std::sync::Arc<crate::bridge::CompanionBridge>) {
    companion::set_bridge(bridge);
    if companion::read(home).is_some() {
        companion::reload(home);
    }
}

/// Whether the harness was pointed at the gateway here (and not since reverted).
///
/// Asked about every mind on every pass of the gatherer, so it is a `stat` and a read only when the
/// marker's modification time or length changed: at rest a pass costs one `stat` per mind.
pub(crate) fn uses_gateway(home: &Path, harness: &str) -> bool {
    use std::sync::Mutex;
    type Seen = Option<(std::time::SystemTime, u64)>;
    static KNOWN: Mutex<Vec<(PathBuf, Seen, bool)>> = Mutex::new(Vec::new());
    let path = marker_path(home, harness);
    let seen: Seen = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len())));
    {
        let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, was, answer)) = known.iter().find(|(p, _, _)| *p == path) {
            if *was == seen {
                return *answer;
            }
        }
    }
    let answer = marker(home, harness).is_some_and(|m| m.provider_id == GATEWAY_ID);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    match known.iter_mut().find(|(p, _, _)| *p == path) {
        Some(entry) => *entry = (path, seen, answer),
        None => known.push((path, seen, answer)),
    }
    answer
}

/// Put away what an [`apply`] that failed part-way left of its own: the record of what it was about
/// to write and the gateway token it had already accepted. The live file's bytes are the caller's to
/// put back (it knows what was there). Only for a harness that was not on the gateway before.
pub(crate) fn abandon_attempt(home: &Path, harness: &str) {
    progress::clear(home, harness);
    if let Err(e) = crate::gateway::tokens().revoke(harness) {
        tracing::warn!(harness, error = %e, "the token of an apply that failed was not withdrawn");
    }
}

/// What wiring a harness at install did ([`wire_at_install`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wired {
    /// Pointed at the gateway now: its own file was kept for Revert.
    Now,
    /// It already was.
    Already,
    /// The person chose "Use its own models" for it: left alone.
    OwnModels,
    /// The person gave it one of their saved providers: left alone.
    SavedProvider(String),
    /// The Yantrik Mind: never wired by an install. Its model and where its private context may go
    /// are the person's pick on the "Use Yantrik models" card (the person picks, Pranab 28 Sep;
    /// yantrik-mind E.PROV2), so an install leaves it on its own provider.
    AsksFirst,
}

/// The mark "Use its own models" leaves: `~/.config/yantrik/handoff/<harness>.own-models`.
pub(crate) fn own_models_path(home: &Path, harness: &str) -> PathBuf {
    home.join(".config/yantrik/handoff").join(format!("{harness}.own-models"))
}

/// The person chose "Use its own models" for this harness: it is never wired at install.
pub(crate) fn uses_own_models(home: &Path, harness: &str) -> bool {
    std::fs::symlink_metadata(own_models_path(home, harness)).is_ok()
}

/// "Use its own models" (`on`), or back to Yantrik models' default (`!on`). On: a harness on the
/// gateway is reverted (its own file back, its token withdrawn) and the mark left so no install
/// wires it again. Off: the mark removed; the caller wires it.
pub(crate) fn set_own_models(home: &Path, harness: &str, on: bool) -> Result<(), String> {
    adapter_for(harness).ok_or_else(|| format!("{harness} cannot be given a provider here"))?;
    let mark = own_models_path(home, harness);
    if !on {
        return match std::fs::remove_file(&mark) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not remove {}: {e}", mark.display())),
            _ => Ok(()),
        };
    }
    if uses_gateway(home, harness) {
        revert(home, harness)?;
    }
    private_file::write(&mark, b"The person chose: use its own models.\n", Publish::Replace, || Ok(()))
}

/// The install-time default (design/onboarding-one-model-one-memory-2026-10-10.md, "The flow"):
/// a harness installed by the ISO, the installer or Settings is pointed at the gateway with no
/// question, through its own adapter, keeping its own file for Revert. Idempotent: one already
/// on the gateway, one the person gave a saved provider, and one marked "Use its own models" are
/// left as they are. `offer` is asked for only when a write is due.
pub(crate) fn wire_at_install(
    home: &Path,
    harness: &str,
    mind_needs_model: bool,
    offer: impl FnOnce() -> Result<Offer, String>,
) -> Result<Wired, String> {
    let adapter = adapter_for(harness).ok_or_else(|| format!("{harness} has no model step: it keeps its own settings"))?;
    // The Mind keeps a provider it already has until the person chooses Use Yantrik models on its
    // card. One that booted with none (`needs_model`, as it attached) is given the person's pick
    // like every other mind, which is what the first run told them ("Your minds will use …").
    if harness == mind::ID && !mind_needs_model {
        return Ok(Wired::AsksFirst);
    }
    if uses_own_models(home, harness) {
        return Ok(Wired::OwnModels);
    }
    match marker(home, harness) {
        Some(m) if m.provider_id == GATEWAY_ID => return Ok(Wired::Already),
        Some(m) => return Ok(Wired::SavedProvider(m.provider_name)),
        None => {}
    }
    let plan = adapter.plan_gateway(home, &offer()?)?;
    apply(home, &plan)?;
    Ok(Wired::Now)
}

/// A plan with every field a plan for the gateway shares: the adapter fills in its files.
pub(crate) fn gateway_plan(adapter: &dyn Handoff, offer: &Offer, writes: Vec<Write>) -> Plan {
    Plan {
        harness: adapter.harness().into(),
        harness_name: adapter.name().into(),
        provider_id: GATEWAY_ID.into(),
        provider_name: GATEWAY_NAME.into(),
        model: offer.model.clone(),
        destination: offer.base_url(),
        own_address: None,
        writes,
        restart: adapter.unit().map(str::to_string),
        token: Some(offer.token.clone()),
        private_context: adapter.private_context(),
        mind_post: None,
        moved_post: None,
        partial: false,
    }
}

/// A harness's own config as text, `None` when there is no file. Any other failure to read it — not
/// UTF-8, a directory, no permission — is an error, never an empty file: a config that cannot be
/// read is left alone, not replaced with one holding only what this writes.
pub(crate) fn read_config(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} could not be read ({e}), so it is left alone", path.display())),
    }
}

/// [`read_json_object`] for what is shown or answered, not rewritten: the text is kept and read
/// again only when the file's modification time or length changes (`file_cache`, #1615).
pub(crate) fn read_json_object_cached(path: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    match crate::file_cache::read(path) {
        Some(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            _ => read_json_object(path),
        },
        None => Ok(serde_json::Map::new()),
    }
}

/// A JSON file of the harness's own, read as an object (a missing file is an empty one). A file
/// that is not plain JSON — comments, JSON5 — is left alone and said to be.
pub(crate) fn read_json_object(path: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    match read_config(path)? {
        Some(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            _ => Err(format!(
                "{} is not plain JSON (it may have comments), so it is left alone; set it by hand as its README says",
                path.display()
            )),
        },
        None => Ok(serde_json::Map::new()),
    }
}

/// Where a harness given this provider will send its requests and key, and — when that is not
/// the address the catalogue gives the provider — which address is the provider's own.
///
/// Any address may be used: a self-hosted NIM, a regional endpoint, a gateway in front of a cloud.
/// What keeps a key from going somewhere its person did not mean is elsewhere: a saved key does
/// not follow an edited address to a new host (`provider_panel::key_follows`), and the card names
/// the address and says when it is not the provider's own.
pub(crate) fn address(provider: &ProviderStoreEntry) -> (String, Option<String>) {
    let base = crate::wire::provider_models::openai_base(&provider.base_url);
    let own = yantrik_ml::ProviderDescriptor::by_id(&provider.provider_type)
        .filter(|known| known.kind != yantrik_ml::ProviderKind::Local && !known.default_base_url.is_empty())
        .map(|known| host(known.openai_base_url()))
        .filter(|own| !own.eq_ignore_ascii_case(&host(&base)));
    (base, own)
}

// An address's host, and whether it is local: the shell's one answer (runs_on::identity), which
// also names providers everywhere a provider is named.
pub(crate) use crate::runs_on::identity::{host, is_local};

pub(crate) fn marker_path(home: &Path, harness: &str) -> PathBuf {
    home.join(".config/yantrik/handoff").join(format!("{harness}.json"))
}

/// The marker, read from the file now. What decides, writes or sends reads it this way.
pub(crate) fn marker(home: &Path, harness: &str) -> Option<Marker> {
    let text = std::fs::read_to_string(marker_path(home, harness)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The marker as last kept: read again only when the file's modification time or length changes
/// (#1615). For drawing a row only. Nothing that decides, writes or sends may call it: a rewrite
/// of the same length within one timestamp tick is not seen.
pub(crate) fn marker_shown(home: &Path, harness: &str) -> Option<Marker> {
    let text = crate::file_cache::read(&marker_path(home, harness))?;
    serde_json::from_str(&text).ok()
}

/// The row's line: "Provider: NVIDIA NIM · nvidia/nemotron-…" once assigned, else its own.
pub(crate) fn row_line(home: &Path, harness: &str) -> String {
    match (adapter_for(harness), marker_shown(home, harness)) {
        // A mind on the gateway asks for "picked": whatever the person picks in the ask bar.
        (_, Some(m)) if m.provider_id == GATEWAY_ID && m.model.trim() == "picked" => {
            format!("Provider: {}, the model you pick in the ask bar", m.provider_name)
        }
        // The marker's model is the one the handoff started with; the one answering now is the
        // person's pick, which `answering` reads from the persisted choice, so the panel and
        // `describe shell` say the same (#1519).
        (_, Some(m)) if m.provider_id == GATEWAY_ID => {
            let now = crate::answering::answering(harness).ok().map(|a| a.model).filter(|x| !x.is_empty());
            format!("Provider: {} · {}", m.provider_name, now.unwrap_or_else(|| m.model.clone()))
        }
        (_, Some(m)) => format!("Provider: {} · {} (from your saved providers)", m.provider_name, m.model),
        (Some(_), None) if uses_own_models(home, harness) => "Provider: its own models (your choice)".into(),
        (Some(_), None) => "Provider: its own settings".into(),
        (None, None) => String::new(),
    }
}

fn display(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod pi_room_tests;
#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod replaced_tests;
#[cfg(test)]
mod retry_tests;
#[cfg(test)]
mod rule_table_tests;
