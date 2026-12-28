//! What a provider reported of itself: context sizes, and the tokens it takes a minute. One account
//! can serve a model under several names, and two accounts with the same model can differ.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::private_file::{write, Publish};

/// A learned size is believed for a day. Then the next call goes out unshortened by it (up to the
/// catalogue's or the default size), so a server restarted with a larger window is learned again.
const MAX_AGE: u64 = 24 * 60 * 60;
/// Never a size under this: it would shorten every chat of every mind.
const FLOOR: u64 = 4096;
/// Nor a minute under this. It is believed for a day as well: a paid plan on the same key takes more, and nothing says so.
pub(super) const MINUTE_FLOOR: u64 = 1000;
const SEP: char = '\u{1f}';

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Entry {
    limit: u64,
    at: u64,
}

struct Windows {
    path: PathBuf,
    floor: u64,
    max_age: u64,
    sizes: Mutex<BTreeMap<String, Entry>>,
}

/// What is remembered is per account, the address it is pointed at, and the model: an account
/// pointed at a new address does not inherit the old one's size.
fn key(account: &str, endpoint: &str, model: &str) -> String {
    format!("{account}{SEP}{}{SEP}{model}", endpoint.trim().trim_end_matches('/'))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Windows {
    fn open(path: PathBuf) -> Self {
        Self::open_as(path, FLOOR, MAX_AGE)
    }

    fn open_as(path: PathBuf, floor: u64, max_age: u64) -> Self {
        // The first format (a bare number, no address) cannot be told apart from a stale size, so it
        // does not parse and is left behind.
        let mut sizes: BTreeMap<String, Entry> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        sizes.retain(|_, e| (floor..=16_777_216).contains(&e.limit));
        Self {
            path,
            floor,
            max_age,
            sizes: Mutex::new(sizes),
        }
    }

    /// The size, while it is fresh. One that has aged out is dropped here, and this call is told
    /// nothing: it goes out unshortened by it.
    fn get(&self, account: &str, endpoint: &str, model: &str, now: u64) -> Option<u64> {
        let mut sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        let k = key(account, endpoint, model);
        let e = *sizes.get(&k)?;
        if now.saturating_sub(e.at) < self.max_age && e.at <= now.saturating_add(self.max_age) {
            return Some(e.limit);
        }
        sizes.remove(&k);
        self.persist(&sizes);
        None
    }

    /// What the server said now wins over whatever was learned before, larger or smaller.
    fn remember(&self, account: &str, endpoint: &str, model: &str, limit: u64, now: u64) -> bool {
        if limit < self.floor {
            return false;
        }
        let mut sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        let was = sizes.insert(key(account, endpoint, model), Entry { limit, at: now });
        self.persist(&sizes);
        was.map(|e| e.limit) != Some(limit)
    }

    /// Keep only what belongs to an account that still exists, at the address it still has.
    fn keep_only(&self, live: &[(String, String)]) {
        // No account at all is a list that is not read yet: at every start of the shell this forgot what was learned.
        if live.is_empty() {
            return;
        }
        let mut sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        let before = sizes.len();
        sizes.retain(|k, _| {
            let mut parts = k.split(SEP);
            let (a, e) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            live.iter().any(|(id, endpoint)| id == a && endpoint.trim().trim_end_matches('/') == e)
        });
        if sizes.len() != before {
            self.persist(&sizes);
        }
    }

    fn persist(&self, sizes: &BTreeMap<String, Entry>) {
        // The observation is kept for this session even when persistence is unavailable.
        if let Err(e) = serde_json::to_vec(sizes)
            .map_err(|e| e.to_string())
            .and_then(|bytes| write(&self.path, &bytes, Publish::Replace, || Ok(())))
        {
            tracing::warn!(error = %e, "could not persist what an account said of its size");
        }
    }
}

fn windows() -> &'static Windows {
    static TABLE: OnceLock<Windows> = OnceLock::new();
    TABLE.get_or_init(|| Windows::open(super::day_path().with_file_name("gateway-context.json")))
}

fn minutes() -> &'static Windows {
    static TABLE: OnceLock<Windows> = OnceLock::new();
    TABLE.get_or_init(|| Windows::open_as(super::day_path().with_file_name("gateway-minute.json"), MINUTE_FLOOR, MAX_AGE))
}

/// The tokens a minute the account itself said it takes for this model.
pub(super) fn minute(account: &str, endpoint: &str, model: &str) -> Option<u64> {
    minutes().get(account, endpoint, model, now())
}

pub(super) fn learn_minute(account: &str, endpoint: &str, model: &str, limit: u64) {
    if minutes().remember(account, endpoint, model, limit, now()) {
        crate::wire::harness_provider::pick_changed();
    }
}

pub(super) fn get(account: &str, endpoint: &str, model: &str) -> Option<u64> {
    windows().get(account, endpoint, model, now())
}

pub(super) fn learn(account: &str, endpoint: &str, model: &str, limit: u64) {
    if windows().remember(account, endpoint, model, limit, now()) {
        // This also refreshes the picked alias. The adapter reloads the
        // files between prompts. Hand edits still have priority.
        crate::wire::harness_provider::pick_changed();
    }
}

/// An account that was changed (another address) or removed forgets what was learned of it.
pub(super) fn keep_only(live: &[(String, String)]) {
    windows().keep_only(live);
    minutes().keep_only(live);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> (Windows, PathBuf) {
        let path = std::env::temp_dir().join(format!("yos-room-{name}-{}.json", yantrik_gateway::log::new_rid()));
        (Windows::open(path.clone()), path)
    }

    const A: &str = "http://localhost:8080/v1";

    #[test]
    fn what_an_account_takes_a_minute_is_believed_for_a_day() {
        let path = std::env::temp_dir().join(format!("yos-minute-{}.json", yantrik_gateway::log::new_rid()));
        let t = Windows::open_as(path.clone(), MINUTE_FLOOR, MAX_AGE);
        assert!(!t.remember("groq", A, "m", 10, 100), "nonsense is not kept");
        assert!(t.remember("groq", A, "m", 1200, 100) && t.remember("groq", A, "m", 8000, 200));
        assert_eq!(Windows::open_as(path.clone(), MINUTE_FLOOR, MAX_AGE).get("groq", A, "m", 300), Some(8000), "after a restart too");
        assert_eq!(t.get("groq", A, "m", 200 + MAX_AGE), None, "a plan can change: asked again");
        assert!(t.remember("groq", A, "m", 250_000, 300 + MAX_AGE));
        assert_eq!(t.get("groq", A, "m", 400 + MAX_AGE), Some(250_000));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn learned_windows_survive_restart_and_are_scoped() {
        let (t, path) = table("scope");
        assert!(t.remember("one", A, "model/v1", 32768, 100));
        assert!(!t.remember("one", A, "model/v1", 32768, 101));
        let again = Windows::open(path.clone());
        assert_eq!(again.get("one", A, "model/v1", 200), Some(32768));
        assert_eq!(again.get("two", A, "model/v1", 200), None);
        assert_eq!(again.get("one", A, "model", 200), None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_new_address_does_not_inherit_the_old_size() {
        let (t, path) = table("endpoint");
        t.remember("local", A, "m", 8192, 100);
        assert_eq!(t.get("local", "http://other:8080/v1", "m", 100), None);
        assert_eq!(t.get("local", &format!("{A}/"), "m", 100), Some(8192), "a slash is the same address");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_changed_or_removed_account_drops_its_sizes() {
        let (t, path) = table("prune");
        t.remember("a", A, "m", 8192, 100);
        t.remember("b", A, "m", 8192, 100);
        t.keep_only(&[]);
        assert_eq!(t.get("a", A, "m", 100), Some(8192), "no list of accounts yet, as at every start: nothing is forgotten");
        t.keep_only(&[("a".into(), "http://moved/v1".into()), ("c".into(), A.into())]);
        assert_eq!((t.get("a", A, "m", 100), t.get("b", A, "m", 100)), (None, None));
        assert_eq!(Windows::open(path.clone()).get("a", A, "m", 100), None, "gone from the file too");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_size_grows_old_and_a_larger_one_replaces_it() {
        let (t, path) = table("age");
        t.remember("a", A, "m", 8192, 1_000);
        assert_eq!(t.get("a", A, "m", 1_000 + MAX_AGE - 1), Some(8192));
        // After a day the call is told nothing, so it goes out unshortened by it; the size is gone.
        assert_eq!(t.get("a", A, "m", 1_000 + MAX_AGE), None);
        assert_eq!(t.get("a", A, "m", 1_000 + MAX_AGE + 1), None);
        // A size the server states wins over the learned one, up as well as down.
        t.remember("a", A, "m", 8192, 5);
        assert!(t.remember("a", A, "m", 131_072, 6));
        assert_eq!(t.get("a", A, "m", 7), Some(131_072));
        assert!(!t.remember("a", A, "m", 1024, 8), "a size under the floor is refused");
        assert_eq!(t.get("a", A, "m", 9), Some(131_072));
        std::fs::remove_file(path).ok();
    }
}
