//! What an account has refused of the thinking-binding controls (#2110, round 2), remembered until the restart.
//!
//! The documentation (build-with-claude/preserved-thinking/prefix-checks): the beta header [`BETA`] adds
//! `thinking.block_binding.prefix_mismatch_behavior`. With `drop_block` a thinking block kept from an earlier step that no longer
//! fits what stands before it is left out by the API, and the answer says so in `input_transformations`. A model or an account that
//! refuses the header or the field is sent the call once more without the kept blocks, and without the header, and is then sent
//! nothing of the kind until the restart.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

/// The beta that carries `block_binding`.
pub(crate) const BETA: &str = "thinking-binding-controls-2026-08-01";

#[derive(Default)]
pub(crate) struct Refused(Mutex<HashSet<u64>>);

/// An account as the key and the address make it: a digest, so that nothing of either is held or shown.
pub(crate) fn account(base_url: &str, key: Option<&str>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (base_url, key).hash(&mut h);
    h.finish()
}

pub(crate) fn shared_refused() -> &'static Refused {
    static REFUSED: OnceLock<Refused> = OnceLock::new();
    REFUSED.get_or_init(Refused::default)
}

impl Refused {
    pub(crate) fn note(&self, account: u64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(account);
    }

    pub(crate) fn has(&self, account: u64) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).contains(&account)
    }
}

/// Ask the API to leave out a kept thinking block that no longer fits what stands before it, and not to end the chat.
pub(crate) fn ask(body: &mut serde_json::Value) {
    if body["thinking"]["type"] == "adaptive" {
        body["thinking"]["block_binding"] = serde_json::json!({ "prefix_mismatch_behavior": "drop_block" });
    }
}

/// How many blocks the API says it left out: the length of `input_transformations`.
pub(crate) fn dropped(message: &serde_json::Value) -> u32 {
    message["input_transformations"].as_array().map_or(0, |a| a.len() as u32)
}

/// Whether a 400's words are about the header or the field (and not about the conversation).
pub(crate) fn is_about_the_controls(error_words: &str) -> bool {
    let w = error_words.to_ascii_lowercase();
    ["block_binding", "prefix_mismatch", "anthropic-beta", "thinking-binding"].iter().any(|k| w.contains(k))
}

#[cfg(test)]
pub(crate) fn shared_refused_for_tests() -> &'static Refused {
    Box::leak(Box::default())
}
