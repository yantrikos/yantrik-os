//! What an account's own answers taught the gateway about it, kept across a restart (#2066): the
//! requests its day allows, from `x-ratelimit-limit-requests`, per `<account>/<model>`, for an
//! account whose address is a known tier's ([`yantrik_ml::provider::pool::tiers::tier_at`]).
//!
//! It is tied to the sign-in it was learned with (a short fingerprint of the address and the key,
//! never the key), so a new key or a new address forgets it. Numbers only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use yantrik_ml::provider::pool::tiers::{self, RequestsHeader};

use crate::policy::Target;

/// The most `<account>/<model>` entries kept.
const MOST: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    per_day: u64,
    who: String,
}

/// What was learned, in memory and (when it has a path) in a file next to the day's.
#[derive(Default)]
pub struct Learned {
    map: Mutex<HashMap<String, Entry>>,
    path: Option<PathBuf>,
}

impl Learned {
    /// Starts from the file at `path` (empty when missing or unreadable) and writes it back on every change.
    pub fn with_state(path: PathBuf) -> Learned {
        Learned { map: Mutex::new(load(&path)), path: Some(path) }
    }

    /// The account said it takes `per_day` requests a day for `key` (`<account>/<model>`), signed in as `who`.
    pub fn note(&self, key: &str, who: &str, per_day: u64) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let entry = Entry { per_day, who: who.to_string() };
        if map.get(key) == Some(&entry) || (map.len() >= MOST && !map.contains_key(key)) {
            return;
        }
        // A new sign-in speaks: what the old one said of any model of this account is not its own.
        let account = key.split('/').next().unwrap_or(key);
        map.retain(|k, e| e.who == who || k.split('/').next() != Some(account));
        map.insert(key.to_string(), entry);
        self.save(&map);
    }

    /// Keep only what belongs to an account that still exists.
    pub fn keep_only(&self, accounts: &[&str]) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let before = map.len();
        map.retain(|k, _| k.split('/').next().is_some_and(|a| accounts.contains(&a)));
        if map.len() != before {
            self.save(&map);
        }
    }

    /// What `key` last said of its day, if it was said to this sign-in `who`; a number learned with
    /// another sign-in is forgotten.
    pub fn per_day(&self, key: &str, who: &str) -> Option<u64> {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get(key)?;
        if entry.who == who {
            return Some(entry.per_day);
        }
        map.remove(key);
        self.save(&map);
        None
    }

    /// What `key` last said of its day, to whatever sign-in: for the shell, which has no key in hand. A new sign-in's first
    /// answer takes the old one's words away ([`Self::note`]).
    pub fn said(&self, key: &str) -> Option<u64> {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|e| e.per_day)
    }

    /// The most any model of `account` said: for words about an account of which no model is named.
    pub fn most_said(&self, account: &str) -> Option<u64> {
        let map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.iter().filter(|(k, _)| k.split('/').next() == Some(account)).map(|(_, e)| e.per_day).max()
    }

    /// Written whole and renamed into place, readable by the person alone.
    fn save(&self, map: &HashMap<String, Entry>) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            use std::io::Write as _;
            use std::os::unix::fs::OpenOptionsExt as _;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let text = serde_json::to_vec(map).map_err(std::io::Error::other)?;
            let tmp = path.with_extension("tmp");
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
            f.write_all(&text)?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            tracing::warn!(error = %e, "what the gateway learned of its accounts was not written");
        }
    }
}

fn load(path: &Path) -> HashMap<String, Entry> {
    let Ok(text) = std::fs::read(path) else { return HashMap::new() };
    serde_json::from_slice::<HashMap<String, Entry>>(&text).map(|m| m.into_iter().take(MOST).collect()).unwrap_or_default()
}

/// The fingerprint of the sign-in a call goes with: its address and its key, shortened so it
/// cannot give the key back.
pub fn who(target: &Target) -> String {
    let mut hash = Sha256::new();
    hash.update(target.base_url.as_bytes());
    hash.update([0]);
    hash.update(target.key.as_deref().map_or(&[0u8][..], str::as_bytes));
    hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The tier a call's address is, when its row says what its requests header counts: the only
/// address whose `x-ratelimit-limit-requests` is read.
fn day_tier(target: &Target) -> bool {
    tiers::tier_at(&target.base_url).is_some_and(|t| t.requests_header == RequestsHeader::Day)
}

impl crate::server::Gateway {
    /// What the account's answer says of its day is kept ([`Learned::note`]) when its address is a
    /// tier whose row says what that number counts.
    pub(crate) fn learn_day(&self, target: &Target, said: &yantrik_ml::provider::pool::headers::Observed) {
        if let Some(per_day) = said.limit_requests.filter(|n| *n > 0).filter(|_| day_tier(target)) {
            self.holds.learned.note(&format!("{}/{}", target.account, target.model), &who(target), per_day);
        }
    }

    /// Whether the account has said its day is a tight one. Only ever makes an account tight for what
    /// the companion starts by itself; never routes or lifts anything.
    pub(crate) fn learned_tight(&self, target: &Target) -> bool {
        day_tier(target)
            && self.holds.learned.per_day(&format!("{}/{}", target.account, target.model), &who(target)).is_some_and(tiers::tight_day)
    }
}
