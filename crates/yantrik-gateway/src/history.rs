//! Return private thinking only to the account that wrote it. The resolved pick describes
//! this request, not earlier answers. No text, fingerprints or associations go to the log,
//! the day ledger or the harness.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::policy::Target;
use crate::server::Gateway;

mod response;
#[cfg(test)]
mod tests;

type Fingerprint = [u8; 16];
const LIMIT: usize = 512;
const FIELDS: [&str; 2] = ["reasoning", "reasoning_content"];

fn fingerprint(piece: &Value) -> Fingerprint {
    let mut hash = Sha256::new();
    if let Some(text) = piece.as_str() {
        hash.update(text.as_bytes());
    } else {
        // Include every field of a signed or encrypted block, not just its displayed text.
        hash.update([0xff]);
        serde_json::to_writer(&mut hash, piece).expect("JSON value into a digest");
    }
    short(hash)
}

fn short(hash: Sha256) -> Fingerprint {
    hash.finalize()[..16].try_into().unwrap()
}

fn thinking(part: &Value) -> bool {
    matches!(part["type"].as_str(), Some("thinking" | "redacted_thinking"))
}

struct Entry {
    piece: Fingerprint,
    question: Option<Fingerprint>,
    account: String,
}

#[derive(Default)]
pub(crate) struct History(Mutex<VecDeque<Entry>>);

pub(crate) struct Writer {
    history: Arc<History>,
    question: Option<Fingerprint>,
    account: String,
}

impl Writer {
    fn remember(&self, piece: Fingerprint) {
        let mut entries = self.history.0.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() == LIMIT {
            entries.pop_front();
        }
        entries.push_back(Entry { piece, question: self.question, account: self.account.clone() });
    }

    fn allows(&self, piece: &Value, home: bool) -> bool {
        let key = fingerprint(piece);
        let entries = self.history.0.lock().unwrap_or_else(|e| e.into_inner());
        let matches = || entries.iter().filter(|e| e.piece == key);
        // Two chats can produce the same text. Prefer the preceding question when available.
        // With no way to distinguish conflicting authors, neither gets it. A single author
        // still works when the harness trims the question from the start of the chat.
        let specific = matches().any(|e| e.question == self.question);
        let mut known = false;
        for entry in matches().filter(|e| !specific || e.question == self.question) {
            if entry.account != self.account {
                return false;
            }
            known = true;
        }
        known || home
    }
}

impl Gateway {
    /// A move by the gateway still strips all thinking. Even without a move, check each
    /// piece against actual replies. Only an unforwarded home model gets unknown history.
    pub(crate) fn account_history(&self, body: &mut Value, from: &str, to: &Target) -> Writer {
        let mut writer = Writer { history: self.holds.history.clone(), question: None, account: to.account.clone() };
        let home = to.local && !self.accounts.forwards_elsewhere(to);
        let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return writer };
        for message in messages.iter_mut().filter_map(Value::as_object_mut) {
            if message.get("role").and_then(Value::as_str) == Some("user") {
                writer.question = message.get("content").map(fingerprint);
            }
            let keep = |piece: &Value| from == to.account && writer.allows(piece, home);
            for key in FIELDS {
                if message.get(key).is_some_and(|piece| !keep(piece)) {
                    message.remove(key);
                }
            }
            let details = "reasoning_details";
            if let Some(value) = message.get_mut(details) {
                let remove = if let Some(parts) = value.as_array_mut() {
                    parts.retain(keep);
                    parts.is_empty()
                } else {
                    !keep(value)
                };
                if remove {
                    message.remove(details);
                }
            }
            if let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) {
                parts.retain(|part| !thinking(part) || keep(part));
            }
        }
        writer
    }
}
