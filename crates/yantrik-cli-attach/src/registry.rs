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

/// What a failed revocation says.
pub const NOT_REVOKED: &str = "The desktop's record of attached agents could not be updated, so this agent's token would be believed again after a restart. Remove ~/.local/state/yantrik/cli-attached.json by hand.";
const SAVE_FAILED: &str = "the desktop's record of attached agents could not be written";

/// The file in the agent's config dir, read by `yos-mcp` at start and before each act.
pub const TOKEN_FILE: &str = "yantrik-agent-token";

pub fn token_path(agent: Agent, home: &Path) -> PathBuf {
    agent.dir(home).join(TOKEN_FILE)
}

pub fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A fresh token. Never a clock or a counter: a guessable one would name somebody else's agent.
pub fn mint() -> Result<String, String> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf)
        .map_err(|e| format!("this machine would not give the desktop random bytes: {e}"))?;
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
    /// Tests only: make the next writes (1) or writes and the fallback delete (2) fail.
    #[cfg(test)]
    fail: std::sync::atomic::AtomicU8,
}

impl Registry {
    /// In memory only (tests).
    pub fn memory() -> Registry {
        Registry {
            path: None,
            live: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            fail: Default::default(),
        }
    }

    /// Backed by `path`; a file that is missing or unreadable means nobody is attached, which is
    /// the safe reading.
    pub fn open(path: PathBuf) -> Registry {
        let live = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<File>(&t).ok())
            .map(|f| f.agents)
            .unwrap_or_default();
        Registry {
            path: Some(path),
            live: Mutex::new(live),
            #[cfg(test)]
            fail: Default::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, live: &BTreeMap<String, String>) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(&File {
            agents: live.clone(),
        })
        .map_err(|e| e.to_string())?;
        #[cfg(test)]
        if self.fail.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            return Err(SAVE_FAILED.to_string());
        }
        crate::config::write_private(path, &text).map_err(|_| SAVE_FAILED.to_string())
    }

    /// The record could not be rewritten, so it may still hold a digest that was dropped. Remove
    /// the whole file: a restart then believes nobody, which is the safe reading, and the
    /// agents still attached must be pressed again. Only if even that fails is the error kept.
    fn forget_everything_on_disk(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        #[cfg(test)]
        if self.fail.load(std::sync::atomic::Ordering::Relaxed) > 1 {
            return Err(NOT_REVOKED.to_string());
        }
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(NOT_REVOKED.to_string()),
        }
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

    /// Drop `agent`'s token. `Ok(true)` when one was held.
    ///
    /// Dropped in memory first, so a failed write cannot leave it believed by this shell. Then it
    /// is made durable: if the record cannot be rewritten, it is deleted whole (see
    /// `forget_everything_on_disk`). If that fails too the answer is an `Err` that says the old
    /// token would be believed again after a restart, and the caller must tell the person.
    pub fn revoke(&self, agent: Agent) -> Result<bool, String> {
        let mut live = self.lock();
        let had = live.remove(agent.id()).is_some();
        if self.save(&live).is_err() {
            self.forget_everything_on_disk()?;
        }
        Ok(had)
    }

    pub fn is_attached(&self, agent: Agent) -> bool {
        self.lock().contains_key(agent.id())
    }

    /// The agent a token names, or `None` (never granted, replaced, or taken back).
    pub fn resolve(&self, token: &str) -> Option<Agent> {
        let token = token.trim();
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

    /// The unique identity of the attachment a token belongs to (see [`attachment_name`]), or
    /// `None` for a token that is not a live attachment's. One resolution for every path.
    pub fn identity(&self, token: &str) -> Option<String> {
        // Trimmed as the doors outside the shell digest it (`reach::token_digest`).
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        self.identity_by_digest(&digest(token))
    }

    /// The same, asked by the token's SHA-256 (hex), as the doors outside the shell ask.
    pub fn identity_by_digest(&self, hex: &str) -> Option<String> {
        let want = hex.to_ascii_lowercase();
        let live = self.lock();
        let mut found = None;
        for (id, d) in live.iter() {
            if same(d, &want) {
                found = Agent::from_id(id).map(|a| attachment_name(a, d));
            }
        }
        found
    }
}

/// The name an attachment's acts carry inside the shell: `codex:cli-<8 hex of the token's
/// digest>`. A fresh grant mints a fresh token, so the name changes with every attachment: an
/// approval, a grant or a session rule recorded for one attachment cannot be spent by the next,
/// even for the same agent, app and arguments. (The person-facing name stays [`Agent::name`].)
pub fn attachment_name(agent: Agent, digest: &str) -> String {
    format!("{}:cli-{}", agent.id(), &digest[..digest.len().min(8)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn file(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-cli-reg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("cli-attached.json")
    }

    #[test]
    fn a_failed_write_cannot_bring_a_revoked_token_back_after_a_restart() {
        let path = file("failed-write");
        let reg = Registry::open(path.clone());
        reg.grant(Agent::Codex, "tok").unwrap();
        reg.grant(Agent::Gemini, "other").unwrap();
        reg.fail.store(1, Ordering::Relaxed);
        assert_eq!(reg.revoke(Agent::Codex), Ok(true));
        assert_eq!(reg.resolve("tok"), None, "refused at once");
        // Reopened, the revoked token is not believed.
        assert_eq!(Registry::open(path).resolve("tok"), None);
    }

    #[test]
    fn a_revocation_that_cannot_be_made_durable_says_so() {
        let path = file("undurable");
        let reg = Registry::open(path.clone());
        reg.grant(Agent::Codex, "tok").unwrap();
        reg.fail.store(2, Ordering::Relaxed);
        let err = reg.revoke(Agent::Codex).unwrap_err();
        assert_eq!(err, NOT_REVOKED);
        assert_eq!(reg.resolve("tok"), None, "this shell still refuses it");
        assert_eq!(
            Registry::open(path).resolve("tok"),
            Some(Agent::Codex),
            "the on-disk record is the failure the error reports"
        );
    }

    #[test]
    fn each_attachment_has_its_own_identity_by_token_and_by_digest() {
        let reg = Registry::memory();
        reg.grant(Agent::Codex, "first").unwrap();
        let one = reg.identity("first").unwrap();
        assert!(one.starts_with("codex:cli-"));
        assert_eq!(
            reg.identity_by_digest(&digest("first")),
            Some(one.clone()),
            "both paths agree"
        );
        assert_eq!(
            reg.identity_by_digest(&digest("first").to_ascii_uppercase()),
            Some(one.clone())
        );
        reg.revoke(Agent::Codex).unwrap();
        assert_eq!(
            reg.identity("first"),
            None,
            "the old token is nobody after Take back"
        );
        assert_eq!(reg.identity_by_digest(&digest("first")), None);
        reg.grant(Agent::Codex, "second").unwrap();
        let two = reg.identity("second").unwrap();
        assert_ne!(
            one, two,
            "a reattachment is a new identity for the same agent"
        );
        assert_eq!(reg.identity("first"), None);
        assert_eq!(reg.identity("nope"), None);
        assert_eq!(reg.identity(""), None);
    }

    #[test]
    fn a_revoke_that_wrote_fine_persists() {
        let path = file("fine");
        let reg = Registry::open(path.clone());
        reg.grant(Agent::Claude, "tok").unwrap();
        assert_eq!(reg.revoke(Agent::Claude), Ok(true));
        assert_eq!(reg.revoke(Agent::Claude), Ok(false));
        assert_eq!(Registry::open(path).resolve("tok"), None);
    }
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}
