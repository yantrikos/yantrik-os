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

/// Display names can be changed. Match the actual endpoint, including subdomains,
/// without treating a lookalike suffix or a path component as the provider.
fn needs_slot(to: &Target) -> bool {
    let Ok(uri) = to.base_url.parse::<ureq::http::Uri>() else { return false };
    let Some(host) = uri.host() else { return false };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let at = |domain: &str| host.strip_suffix(domain).is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'));
    if ["deepseek.com", "moonshot.ai", "moonshot.cn", "kimi.com"].into_iter().any(at) {
        return true;
    }
    !to.local
        && yantrik_ml::model_caps::family(&to.model).starts_with("deepseek")
        && !["groq.com", "mistral.ai", "cerebras.ai", "sambanova.ai"].into_iter().any(at)
}

impl Gateway {
    /// Even on a second fallback, only return known thinking to its writer. Unknown
    /// history stays only on a direct request to an unforwarded home model.
    pub(crate) fn account_history(&self, body: &mut Value, from: &str, to: &Target) -> Writer {
        let home = to.local && !self.accounts.forwards_elsewhere(to);
        let origin = Origin { account: to.account.as_str().into(), home };
        let mut writer = Writer { history: self.holds.history.clone(), question: None, origin };
        let needs_slot = needs_slot(to);
        let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return writer };
        for message in messages.iter_mut().filter_map(Value::as_object_mut) {
            if message.get("role").and_then(Value::as_str) == Some("user") {
                writer.question = message.get("content").map(fingerprint);
            }
            let keep = |piece: &Value| writer.allows(piece, home && from == to.account);
            // Hermes uses whitespace to keep a tool turn valid. Do not carry its
            // placeholder on a move to a provider that does not need the field.
            let had_slot = message.contains_key("reasoning_content");
            for key in FIELDS {
                let Some(piece) = message.get(key) else { continue };
                let filler = piece.as_str().is_some_and(|s| s.trim().is_empty());
                let allowed = if filler { from == to.account || needs_slot } else { keep(piece) };
                if !allowed {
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
                let had_parts = !parts.is_empty();
                parts.retain(|part| !thinking(part) || keep(part));
                if had_parts && parts.is_empty() {
                    message.insert("content".into(), Value::String(String::new()));
                }
            }
            // Decide after filtering every representation. Some endpoints reject
            // reasoning_content alongside an existing reasoning field.
            if needs_slot
                && message.get("role").and_then(Value::as_str) == Some("assistant")
                && (had_slot || message.contains_key("tool_calls"))
                && !FIELDS.iter().any(|key| message.contains_key(*key))
                && !message.contains_key(details)
                && !message.get("content").and_then(Value::as_array).is_some_and(|parts| parts.iter().any(thinking))
            {
                message.insert("reasoning_content".into(), Value::String(" ".into()));
            }
        }
        writer
    }
}
