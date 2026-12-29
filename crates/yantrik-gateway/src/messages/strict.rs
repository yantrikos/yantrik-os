//! The stand-in's refusals: what the real Messages API answers 400 to (current pages: preserved thinking and prefix checks,
//! thinking configuration, thinking with tool use, effort, define tools, errors; read 29 Dec 2026). A stand-in that takes everything
//! cannot show the faults of a chat as the minds really lead it.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::binding::BETA;

/// Models that refuse a forced tool (`any`, `tool`) while thinking is on (Anthropic's thinking-with-tool-use page, as the spec names them).
const NO_FORCED: [&str; 6] = ["claude-sonnet-5-5", "claude-sonnet-5-6", "claude-opus-5-5", "claude-opus-5-6", "claude-fable-5-1", "claude-fable-5-2"];

#[derive(Default)]
pub(crate) struct Rules {
    /// What each thinking signature was made in: a fingerprint of `system`, `tools` and the messages before the block.
    pub(crate) bound: Mutex<HashMap<String, String>>,
    /// The account refuses the beta header (a model that does not know it).
    pub refuses_binding: bool,
}

pub(crate) struct Verdict {
    /// The messages as the API reads them: blocks it dropped are gone.
    pub messages: Vec<Value>,
    pub drops: usize,
}

fn bad(message: impl Into<String>) -> (u16, Value) {
    (400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": message.into()}}))
}

fn plain(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| *k != "cache_control").map(|(k, v)| (k.clone(), plain(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        other => other.clone(),
    }
}

fn blocks(m: &Value) -> Vec<Value> {
    match &m["content"] {
        Value::Array(a) => a.clone(),
        Value::String(s) => vec![json!({"type": "text", "text": s})],
        _ => Vec::new(),
    }
}

impl Rules {
    /// Thinking is not compared as content: only what stands around it.
    fn prefix(body: &Value, messages: &[Value]) -> String {
        let without: Vec<Value> = messages
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m["content"] = json!(blocks(&m).into_iter().filter(|b| !matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking"))).collect::<Vec<_>>());
                m
            })
            .filter(|m| m["content"].as_array().is_some_and(|c| !c.is_empty()))
            .collect();
        plain(&json!([body["system"], body["tools"], without])).to_string()
    }

    /// Judge a request: `Err` is the 400 the API answers.
    pub(crate) fn judge(&self, headers: &[(String, String)], body: &Value) -> Result<Verdict, (u16, Value)> {
        let model = body["model"].as_str().unwrap_or_default();
        let beta = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("anthropic-beta") && v.split(',').any(|b| b.trim() == BETA));
        let any_beta = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("anthropic-beta"));
        if any_beta && !beta || (beta && self.refuses_binding) {
            return Err(bad("anthropic-beta: unexpected value; this beta is not available"));
        }
        for k in ["temperature", "top_p", "top_k"] {
            if body.get(k).is_some() {
                return Err(bad(format!("{k}: this field is not accepted")));
            }
        }
        let thinking = &body["thinking"];
        if thinking.get("block_binding").is_some() && !beta {
            return Err(bad("thinking.block_binding: Extra inputs are not permitted (needs the beta header)"));
        }
        if thinking["type"] == "disabled" {
            return Err(bad("thinking.type: disabled is not accepted by this model"));
        }
        let messages = body["messages"].as_array().cloned().unwrap_or_default();
        if messages.first().is_none_or(|m| m["role"] != "user") {
            return Err(bad("messages: the first message must use the user role"));
        }
        if messages.last().is_some_and(|m| m["role"] == "assistant") {
            return Err(bad("This model does not support assistant message prefill. The conversation must end with a user message."));
        }
        let forced = matches!(body["tool_choice"]["type"].as_str(), Some("any" | "tool"));
        if forced && NO_FORCED.iter().any(|m| model.starts_with(m)) {
            return Err(bad("Thinking may not be enabled when tool_choice forces tool use."));
        }
        // Tool ids, and calls with their results.
        let id_ok = |id: &str| !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        for (i, m) in messages.iter().enumerate() {
            let calls: Vec<String> = blocks(m).iter().filter(|b| b["type"] == "tool_use").filter_map(|b| b["id"].as_str().map(str::to_string)).collect();
            let results: Vec<String> = blocks(m).iter().filter(|b| b["type"] == "tool_result").filter_map(|b| b["tool_use_id"].as_str().map(str::to_string)).collect();
            if let Some(id) = calls.iter().chain(results.iter()).find(|id| !id_ok(id)) {
                return Err(bad(format!("messages.{i}.content: tool id `{id}` must match ^[a-zA-Z0-9_-]+$")));
            }
            let next: Vec<String> = messages.get(i + 1).map(|n| blocks(n).iter().filter(|b| b["type"] == "tool_result").filter_map(|b| b["tool_use_id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
            if let Some(id) = calls.iter().find(|id| !next.contains(id)) {
                return Err(bad(format!("messages.{i}: `tool_use` ids were found without `tool_result` blocks immediately after: {id}")));
            }
            let before: Vec<String> = i.checked_sub(1).and_then(|p| messages.get(p)).map(|p| blocks(p).iter().filter(|b| b["type"] == "tool_use").filter_map(|b| b["id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
            if let Some(id) = results.iter().find(|id| !before.contains(id)) {
                return Err(bad(format!("messages.{i}: unexpected `tool_use_id` found in `tool_result` blocks: {id}")));
            }
        }
        // The prefix check of the models since 5.
        let drop_block = thinking["block_binding"]["prefix_mismatch_behavior"] == "drop_block";
        let since_five = model.contains("-5-");
        let mut kept = Vec::new();
        let mut drops = 0;
        for (i, m) in messages.iter().enumerate() {
            let mut keep = Vec::new();
            for b in blocks(m) {
                let signature = b["signature"].as_str();
                if b["type"] == "thinking" && since_five {
                    let made_in = signature.and_then(|s| self.bound.lock().unwrap().get(s).cloned());
                    // What stands before it: the messages as they were kept so far.
                    if made_in.as_deref() != Some(&Self::prefix(body, &kept)) {
                        if drop_block {
                            drops += 1;
                            continue;
                        }
                        return Err(bad(format!("messages.{i}.content.0: thinking block is bound to a different conversation")));
                    }
                }
                keep.push(b);
            }
            if keep.is_empty() {
                continue;
            }
            let mut m = m.clone();
            m["content"] = json!(keep);
            kept.push(m);
        }
        Ok(Verdict { messages: kept, drops })
    }

    /// What the answer's thinking blocks are bound to: the request as the API read it.
    pub(crate) fn bind(&self, body: &Value, verdict: &Verdict, signatures: Vec<String>) {
        let prefix = Self::prefix(body, &verdict.messages);
        let mut bound = self.bound.lock().unwrap();
        for s in signatures {
            bound.insert(s, prefix.clone());
        }
    }
}
