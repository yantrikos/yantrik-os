//! The identity an attached agent carries, and the shell's record of who holds one.
//!
//! The token is 32 random bytes from the OS, as hex. The agent's `yos-mcp` reads it from a 0600
//! file in the agent's own config dir ([`TOKEN_FILE`]). The shell keeps only its SHA-256, so its
//! own record (a 0600 file under its state dir) holds nothing that can be presented.
//! [`Registry::resolve`] is what the shell asks when an act arrives carrying a token.
//! [`Registry::revoke`] drops the digest at once: a running agent's next act is refused, whether
//! or not its bridge has noticed that the file is gone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent::Agent;

/// The file in the agent's config dir, read by `yos-mcp` at start and before each act.
pub const TOKEN_FILE: &str = "yantrik-agent-token";

pub fn token_path(agent: Agent, home: &Path) -> PathBuf {
    agent.dir(home).join(TOKEN_FILE)
}

pub fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh token. Never a clock or a counter: a guessable one would name somebody else's agent.
pub fn mint() -> Result<String, String> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).map_err(|e| format!("this machine would not give the desktop random bytes: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    /// agent id → token digest
    agents: BTreeMap<String, String>,
}

/// Who is attached. `AttachedMind{name}` is what [`Registry::resolve`] answers.
pub struct Registry {
    path: Option<PathBuf>,
    live: Mutex<BTreeMap<String, String>>,
}

impl Registry {
    /// In memory only (tests).
    pub fn memory() -> Registry {
        Registry { path: None, live: Mutex::new(BTreeMap::new()) }
    }

    /// Backed by `path`; a file that is missing or unreadable means nobody is attached, which is
    /// the safe reading.
    pub fn open(path: PathBuf) -> Registry {
        let live = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<File>(&t).ok())
            .map(|f| f.agents)
            .unwrap_or_default();
        Registry { path: Some(path), live: Mutex::new(live) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, live: &BTreeMap<String, String>) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(&File { agents: live.clone() }).map_err(|e| e.to_string())?;
        crate::config::write_private(path, &text).map_err(|_| "the desktop's record of attached agents could not be written".to_string())
    }

    /// Record `token` as `agent`'s, replacing any earlier one (which stops working).
    pub fn grant(&self, agent: Agent, token: &str) -> Result<(), String> {
        let mut live = self.lock();
        let old = live.insert(agent.id().to_string(), digest(token));
        self.save(&live).inspect_err(|_| {
            // Not recorded on disk, so not believed in memory either.
            match old {
                Some(d) => live.insert(agent.id().to_string(), d),
                None => live.remove(agent.id()),
            };
        })
    }

    /// Drop `agent`'s token. The denial is immediate (in memory) whatever happens next; an `Err`
    /// says the record on disk could not be rewritten, so the token would be believed again after a
    /// restart, and the caller must say so.
    pub fn revoke(&self, agent: Agent) -> Result<bool, String> {
        let mut live = self.lock();
        let had = live.remove(agent.id()).is_some();
        self.save(&live)?;
        Ok(had)
    }

    pub fn is_attached(&self, agent: Agent) -> bool {
        self.lock().contains_key(agent.id())
    }

    /// The agent a token names, or `None` (never granted, replaced, or taken back).
    pub fn resolve(&self, token: &str) -> Option<Agent> {
        if token.is_empty() {
            return None;
        }
        let want = digest(token);
        let live = self.lock();
        // Every entry is compared, so the time does not say which one matched.
        let mut found = None;
        for (id, d) in live.iter() {
            if same(d, &want) {
                found = Agent::from_id(id);
            }
        }
        found
    }
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}
