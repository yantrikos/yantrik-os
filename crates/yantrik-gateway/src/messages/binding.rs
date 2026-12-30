//! What an account has refused of the thinking-binding controls (#2110, round 2), remembered until the restart, by account and model.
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

/// An account as the key and the address make it, and the model asked: a digest, so that nothing of any is held or shown.
pub(crate) fn account(base_url: &str, key: Option<&str>, model: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (base_url, key, model).hash(&mut h);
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

/// What a 400 on a call that carried kept thinking says it is about. The mismatch error itself names `thinking.block_binding` (its words
/// are "The block is bound to a different conversation. Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to
/// "drop_block"."), so the conversation is looked for first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The chat's: something before a kept block changed. Not the account's, never remembered.
    Conversation,
    /// The account or the model does not know the header or the field. Remembered.
    Controls,
    /// A signature that does not verify, or a block that cannot be modified. Not remembered.
    Signature,
}

pub(crate) fn trouble(error_words: &str) -> Option<Trouble> {
    let w = error_words.to_ascii_lowercase();
    if w.contains("different conversation") {
        return Some(Trouble::Conversation);
    }
    if ["block_binding", "prefix_mismatch", "anthropic-beta", "thinking-binding"].iter().any(|k| w.contains(k)) {
        return Some(Trouble::Controls);
    }
    (w.contains("invalid `signature`") || w.contains("invalid signature") || w.contains("cannot be modified")).then_some(Trouble::Signature)
}

impl Trouble {
    /// A word for the log: never any of the content.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Trouble::Conversation => "the chat changed",
            Trouble::Controls => "the account does not take the controls",
            Trouble::Signature => "a signature did not verify",
        }
    }
}

#[cfg(test)]
pub(crate) fn shared_refused_for_tests() -> &'static Refused {
    Box::leak(Box::default())
}
