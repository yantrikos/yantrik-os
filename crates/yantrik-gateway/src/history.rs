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
const LIMIT: usize = 4096;
const FIELDS: [&str; 3] = ["reasoning", "reasoning_content", "reasoning_text"];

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
    origin: Origin,
}

// A single Ollama account can serve local models and forward others to its cloud.
#[derive(Clone, PartialEq)]
struct Origin {
    account: Arc<str>,
    home: bool,
}

#[derive(Default)]
pub(crate) struct History(Mutex<VecDeque<Entry>>);

pub(crate) struct Writer {
    history: Arc<History>,
    question: Option<Fingerprint>,
    origin: Origin,
}

impl Writer {
    fn remember(&self, piece: Fingerprint) {
        let mut entries = self.history.0.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() == LIMIT {
            entries.pop_front();
        }
        entries.push_back(Entry { piece, question: self.question, origin: self.origin.clone() });
    }

    fn allows(&self, piece: &Value, allow_unknown: bool) -> bool {
        let key = fingerprint(piece);
        let entries = self.history.0.lock().unwrap_or_else(|e| e.into_inner());
        let matches = || entries.iter().filter(|e| e.piece == key);
        // Two chats can produce the same text. Prefer the preceding question when available.
        // With no way to distinguish conflicting authors, neither gets it. A single author
        // still works when the harness trims the question from the start of the chat.
        let specific = matches().any(|e| e.question == self.question);
        let mut known = false;
        for entry in matches().filter(|e| !specific || e.question == self.question) {
            if entry.origin != self.origin {
                return false;
            }
            known = true;
        }
        known || allow_unknown
    }
}

impl Gateway {
    /// Even on a second fallback, only return known thinking to its writer. Unknown
    /// history stays only on a direct request to an unforwarded home model.
    pub(crate) fn account_history(&self, body: &mut Value, from: &str, to: &Target) -> Writer {
        let home = to.local && !self.accounts.forwards_elsewhere(to);
        let origin = Origin { account: to.account.as_str().into(), home };
        let mut writer = Writer { history: self.holds.history.clone(), question: None, origin };
        let family = yantrik_ml::model_caps::family(&to.model);
        let needs_slot = (family.starts_with("deepseek") || family.starts_with("kimi"))
            && !matches!(to.provider.to_ascii_lowercase().as_str(), "groq" | "mistral" | "cerebras");
        let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return writer };
        for message in messages.iter_mut().filter_map(Value::as_object_mut) {
            if message.get("role").and_then(Value::as_str) == Some("user") {
                writer.question = message.get("content").map(fingerprint);
            }
            let keep = |piece: &Value| writer.allows(piece, home && from == to.account);
            // Hermes uses whitespace to keep a tool turn valid. Preserve caller placeholders,
            // and supply one when a DeepSeek or Kimi assistant loses its private field.
            let had_slot = message.contains_key("reasoning_content");
            for key in FIELDS {
                if message.get(key).is_some_and(|piece| !piece.as_str().is_some_and(|s| s.trim().is_empty()) && !keep(piece)) {
                    message.remove(key);
                }
            }
            if needs_slot
                && message.get("role").and_then(Value::as_str) == Some("assistant")
                && (had_slot || message.contains_key("tool_calls"))
                && !message.contains_key("reasoning_content")
            {
                message.insert("reasoning_content".into(), Value::String(" ".into()));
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
                let had_parts = !parts.is_empty();
                parts.retain(|part| !thinking(part) || keep(part));
                if had_parts && parts.is_empty() {
                    message.insert("content".into(), Value::String(String::new()));
                }
            }
        }
        writer
    }
}
