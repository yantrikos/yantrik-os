//! "Give it the desktop's tools" for the CLI coding agents the person runs (#1791). The logic is
//! `yantrik-cli-attach` (built and tested without the shell); this is the shell's one registry of
//! who is attached, the two presses, and the resolver that believes an attached agent's token.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use yantrik_agent_terminal::{AgentId, AgentResolver};
use yantrik_cli_attach::{Agent, PressGate, Registry, Spec};

static REGISTRY: OnceLock<Registry> = OnceLock::new();
static DB: OnceLock<String> = OnceLock::new();
static GATE: PressGate = PressGate::new();

/// A pointer went down on the Give / Take back button (the Slint `PressEvidence` global).
pub fn note_pointer_down() {
    GATE.pointer_down(std::time::Instant::now());
}

/// Whether the press now being handled has a pointer behind it: a fresh pointer-down from the
/// toolkit's own event dispatch, spent by this press, not over the control socket, and not a click
/// meant for another window landing as the shell comes forward (the same guard Allow has). Read on
/// the UI thread, where `typed()` can tell a program on the socket from the person.
pub fn admit_press() -> Result<(), &'static str> {
    if crate::card_watch::just_raised() {
        return Err(yantrik_cli_attach::press::REFUSED);
    }
    GATE.admit(std::time::Instant::now(), !crate::turn_source::typed())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/"))
}

/// The shell's record of attached agents: digests only, 0600, under its own state dir.
pub fn registry() -> &'static Registry {
    REGISTRY.get_or_init(|| Registry::open(home().join(".local/state/yantrik/cli-attached.json")))
}

/// Told once, when the shell starts, which memory the person's other harnesses use.
pub fn set_memory_db(path: &str) {
    let _ = DB.set(path.to_string());
}

/// The CLI agent a call's token names, when it names one the shell attached.
pub fn calling() -> Option<Agent> {
    registry().resolve(&yantrik_app_runtime::control::agent_token()?)
}

/// The press. Called only from the Minds panel's callback, which has already refused a program on
/// the control socket (`turn_source::typed`, read on the UI thread).
pub fn press(id: &str) -> Result<String, String> {
    let agent = Agent::from_id(id.split(':').next().unwrap_or_default()).ok_or("not an agent the desktop can attach")?;
    let home = home();
    let db = DB.get().cloned().unwrap_or_default();
    let done = yantrik_cli_attach::attach(agent, registry(), &Spec { home: &home, db: &db })?;
    // A `yantrikdb` the person set up by hand is left as it is; say so rather than claim it was replaced.
    let kept: Vec<&str> = done.servers.iter().filter(|(_, how)| *how == yantrik_cli_attach::config::Added::Kept).map(|(n, _)| *n).collect();
    let note = if kept.is_empty() { String::new() } else { format!(" Your own `{}` entry was left as it is.", kept.join("`, `")) };
    Ok(format!("{} has the desktop's tools. Its acts carry the name {}.{note}", agent.name(), agent.name()))
}

pub fn take_back(id: &str) -> Result<String, String> {
    let agent = Agent::from_id(id.split(':').next().unwrap_or_default()).ok_or("not an agent the desktop can attach")?;
    let home = home();
    let db = DB.get().cloned().unwrap_or_default();
    yantrik_cli_attach::take_back(agent, registry(), &Spec { home: &home, db: &db })?;
    Ok(format!("{} has been taken back: its next act is refused.", agent.name()))
}

/// What the account row's second button says for the vendor of `account_id`: "give", "back", or
/// "" for a vendor that is no CLI agent.
pub fn button_for(account_id: &str) -> &'static str {
    match Agent::from_id(account_id.split(':').next().unwrap_or_default()) {
        Some(a) if registry().is_attached(a) => "back",
        Some(_) => "give",
        None => "",
    }
}

/// An attached agent's token is believed as that agent; any other goes to `inner`.
pub struct WithCli(pub Arc<dyn AgentResolver>);

impl AgentResolver for WithCli {
    fn resolve(&self, token: &str, caller_pid: Option<u32>) -> Result<AgentId, String> {
        match registry().resolve(token) {
            Some(agent) => Ok(AgentId(agent.name().to_string())),
            None => self.0.resolve(token, caller_pid),
        }
    }
}
