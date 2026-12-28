//! The person's answer to "may your minds send what they know about you to a model that runs
//! somewhere else, though it is reached at home?" (#1938).
//!
//! `~/.config/yantrik/ai-forwarded.json`, a file of its own: an older version rewrites
//! `ai-accounts.json` and would drop what it does not know. While an older version runs it sends
//! without asking, as it always did.
//!
//! An answer is for one account **and the address it was given for**. Unreadable, no entry, or
//! another address means not asked. Nothing in `ai-accounts.json` answers it (not a choice, not
//! its `default`, not the address): those were given for a computer at home. "Not asked" is a
//! state of the gateway's target, never a word in this file.

use std::path::{Path, PathBuf};

use yantrik_gateway::Sharing;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub account: String,
    /// The base URL the answer was given for.
    pub address: String,
    pub sharing: Sharing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Forwarded {
    /// A damaged file may hold the only indication that a custom server forwards.
    #[serde(skip)]
    pub unreadable: bool,
    pub answers: Vec<Answer>,
    /// Accounts at home whose server the person marked "passes requests on to other services"
    /// (Settings → AI accounts), for a LiteLLM on another machine saved as custom.
    pub passes_on: Vec<String>,
    /// An unreadable file may have identified a proxy. Ask until reviewed,
    /// without treating that precaution as proof to move an assignment.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<String>,
}

impl Forwarded {
    /// What was answered for this account at this address; `None` is not asked.
    pub fn answer(&self, account: &str, address: &str) -> Option<Sharing> {
        self.answers.iter().find(|a| a.account == account && a.address == address).map(|a| a.sharing)
    }

    pub fn marked_passing_on(&self, account: &str) -> bool {
        self.passes_on.iter().any(|a| a == account)
    }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/ai-forwarded.json")
}

/// The file; unreadable is nothing answered.
pub fn load(path: &Path) -> Forwarded {
    let failed = || Forwarded { unreadable: true, ..Forwarded::default() };
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| failed()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) => Forwarded::default(),
        Err(_) => failed(),
    }
}

pub const UNREADABLE: &str = "Yantrik cannot read ai-forwarded.json. Sharing through home servers is paused.";

static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn save(path: &Path, f: &Forwarded) -> Result<(), String> {
    if f.unreadable { return Err(UNREADABLE.into()); }
    let text = serde_json::to_string_pretty(f).map_err(|e| e.to_string())?;
    crate::private_file::write(path, format!("{text}\n").as_bytes(), crate::private_file::Publish::Replace, || Ok(()))
}

/// Called only after the second press in Settings. Publish the backup first,
/// then replace the damaged file atomically, with no "file missing" interval.
pub fn start_again(path: &Path, review: Vec<String>) -> Result<String, String> {
    use crate::private_file::{check_target, write, Publish};
    let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    check_target(path)?;
    let changed = "The answers changed. Check them again.";
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if serde_json::from_slice::<Forwarded>(&bytes).is_ok() { return Err(changed.into()); }
    let name = format!("ai-forwarded.{}.bak", chrono::Utc::now().timestamp_micros());
    let backup = path.with_file_name(&name);
    write(&backup, &bytes, Publish::CreateOnly, || Ok(()))?;
    let fresh = Forwarded { review, ..Forwarded::default() };
    let text = serde_json::to_vec_pretty(&fresh).map_err(|e| e.to_string())?;
    write(path, &text, Publish::Replace, || {
        if std::fs::read(path).as_deref().ok() != Some(bytes.as_slice()) { return Err(changed.into()); }
        Ok(())
    })?;
    Ok(name)
}

/// Write the answer for `account` at `address`, replacing an earlier one for the account.
pub fn set_answer(path: &Path, account: &str, address: &str, sharing: Sharing) -> Result<(), String> {
    let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = load(path);
    f.answers.retain(|a| a.account != account);
    f.answers.push(Answer { account: account.into(), address: address.into(), sharing });
    save(path, &f)?;
    drop(_writer);
    // Also protect calls that do not pass through the desktop composer.
    if sharing != Sharing::Share && path == self::path() {
        crate::wire::harness_provider::protect_assignments();
    }
    Ok(())
}

/// Roll back a failed picker handoff only if this is still the same grant.
pub(crate) fn undo_share(id: &str, address: &str, old: Option<Sharing>) -> Result<(), String> {
    let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let path = path();
    let mut f = load(&path);
    if f.answer(id, address) == Some(Sharing::Share) {
        f.answers.retain(|a| a.account != id);
        if let Some(sharing) = old {
            f.answers.push(Answer { account: id.into(), address: address.into(), sharing });
        }
        save(&path, &f)?;
    }
    Ok(())
}

/// Settings: "This server passes requests on to other services".
pub fn set_passes_on(path: &Path, account: &str, on: bool) -> Result<(), String> {
    let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = load(path);
    if on && !f.marked_passing_on(account) {
        // The answer for individual cloud models did not cover the entire server.
        f.answers.retain(|a| a.account != account || a.sharing != Sharing::Share);
    }
    f.review.retain(|a| a != account);
    f.passes_on.retain(|a| a != account);
    if on {
        f.passes_on.push(account.into());
    }
    save(path, &f)
}

/// What the gateway's target says for a model that passes requests on: the sharing it follows and
/// whether the person was not asked. Only a forwarding model of an account at home is judged here;
/// every other model follows `ai-accounts.json` as before.
pub fn state(f: &Forwarded, account: &str, address: &str) -> (Sharing, bool) {
    match f.answer(account, address) {
        Some(sharing) => (sharing, false),
        None => (Sharing::Off, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_for_the_account_and_the_address_it_was_given_for() {
        let dir = std::env::temp_dir().join(format!("forwarded-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ai-forwarded.json");
        assert_eq!(state(&load(&path), "ollama", "http://127.0.0.1:11434/v1"), (Sharing::Off, true), "no file: not asked");
        set_answer(&path, "ollama", "http://127.0.0.1:11434/v1", Sharing::Share).unwrap();
        assert_eq!(state(&load(&path), "ollama", "http://127.0.0.1:11434/v1"), (Sharing::Share, false));
        assert_eq!(state(&load(&path), "ollama", "http://192.168.1.9:11434/v1"), (Sharing::Off, true), "a new address under the old name asks again");
        assert_eq!(state(&load(&path), "other", "http://127.0.0.1:11434/v1"), (Sharing::Off, true));
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(state(&load(&path), "ollama", "http://127.0.0.1:11434/v1"), (Sharing::Off, true), "unreadable: not asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_ai_accounts_json_says_does_not_answer_it_and_an_older_rewrite_does_not_drop_it() {
        let dir = std::env::temp_dir().join(format!("forwarded-b-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (accounts, answers) = (dir.join("ai-accounts.json"), dir.join("ai-forwarded.json"));
        super::super::consent::set(&accounts, "ollama", Sharing::Share).unwrap();
        assert_eq!(state(&load(&answers), "ollama", "http://127.0.0.1:11434/v1"), (Sharing::Off, true), "a choice given for a computer at home is no answer");
        set_answer(&answers, "ollama", "http://127.0.0.1:11434/v1", Sharing::Lane).unwrap();
        // An older version rewrites its own file, without knowing ours.
        std::fs::write(&accounts, "{\"sharing\":{}}").unwrap();
        assert_eq!(load(&answers).answer("ollama", "http://127.0.0.1:11434/v1"), Some(Sharing::Lane));
        set_passes_on(&answers, "litellm-box", true).unwrap();
        assert!(load(&answers).marked_passing_on("litellm-box") && load(&answers).answer("ollama", "http://127.0.0.1:11434/v1").is_some());
        set_passes_on(&answers, "litellm-box", false).unwrap();
        assert!(!load(&answers).marked_passing_on("litellm-box"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
