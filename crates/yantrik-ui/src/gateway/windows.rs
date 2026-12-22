//! Provider-reported context sizes. One account can serve a model under
//! several names, and two accounts with the same model can differ.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::private_file::{write, Publish};

struct Windows {
    path: PathBuf,
    sizes: Mutex<BTreeMap<String, u64>>,
}

impl Windows {
    fn open(path: PathBuf) -> Self {
        let mut sizes: BTreeMap<String, u64> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        sizes.retain(|_, n| (1024..=16_777_216).contains(n));
        Self {
            path,
            sizes: Mutex::new(sizes),
        }
    }

    fn get(&self, account: &str, model: &str) -> Option<u64> {
        self.sizes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&format!("{account}/{model}"))
            .copied()
    }

    fn remember(&self, account: &str, model: &str, limit: u64) -> bool {
        let mut sizes = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        if sizes.insert(format!("{account}/{model}"), limit) == Some(limit) {
            return false;
        }
        // Keep the observation for this session even when persistence is unavailable.
        if let Err(e) = serde_json::to_vec(&*sizes)
            .map_err(|e| e.to_string())
            .and_then(|bytes| write(&self.path, &bytes, Publish::Replace, || Ok(())))
        {
            tracing::warn!(error = %e, "could not persist the model context size");
        }
        true
    }
}

fn windows() -> &'static Windows {
    static TABLE: OnceLock<Windows> = OnceLock::new();
    TABLE.get_or_init(|| Windows::open(super::day_path().with_file_name("gateway-context.json")))
}

pub(super) fn get(account: &str, model: &str) -> Option<u64> {
    windows().get(account, model)
}

pub(super) fn learn(account: &str, model: &str, limit: u64) {
    if windows().remember(account, model, limit) {
        // This also refreshes the picked alias. The adapter reloads the
        // files between prompts. Hand edits still have priority.
        crate::wire::harness_provider::pick_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learned_windows_survive_restart_and_are_scoped() {
        let path = std::env::temp_dir().join(format!("yos-room-{}.json", yantrik_gateway::log::new_rid()));
        let table = Windows::open(path.clone());
        assert!(table.remember("one", "model/v1", 32768));
        assert!(!table.remember("one", "model/v1", 32768));
        let again = Windows::open(path.clone());
        assert_eq!(again.get("one", "model/v1"), Some(32768));
        assert_eq!(again.get("two", "model/v1"), None);
        assert_eq!(again.get("one", "model"), None);
        std::fs::remove_file(path).unwrap();
    }
}
