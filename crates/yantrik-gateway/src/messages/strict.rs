//! The stand-in's refusals: what the real Messages API answers 400 to (current pages: preserved thinking and prefix checks,
//! thinking configuration, thinking with tool use, effort, define tools, errors; read 29 Dec 2026). A stand-in that takes everything
//! cannot show the faults of a chat as the minds really lead it.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::binding::BETA;

/// Models that refuse a forced tool (`any`, `tool`) while thinking is on (Anthropic's thinking-with-tool-use page, as the spec names them).
const NO_FORCED: [&str; 8] = ["claude-sonnet-5-5", "claude-sonnet-5-6", "claude-opus-5-5", "claude-opus-5-6", "claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-1", "claude-mythos-5-2"];

#[derive(Default)]
pub(crate) struct Rules {
    /// What each thinking signature was made in: a fingerprint of `system`, `tools` and the messages before the block.
    pub(crate) bound: Mutex<HashMap<String, String>>,
    /// The account refuses the beta header (a model that does not know it).
    pub refuses_binding: bool,
}

/// The words of the API's 400 for a block bound to another conversation (documentation: preserved-thinking/fix-bound-to-a-different-conversation).
pub(crate) const DIFFERENT_CONVERSATION: &str = "Invalid `signature` in `thinking` block. The block is bound to a different conversation. Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to \"drop_block\".";

/// What the pages say each model takes as `thinking.type`: `(adaptive, enabled, disabled)`, from the table "Thinking types by model".
pub(crate) fn thinking_types(model: &str) -> (bool, bool, bool) {
    let has = |s: &str| model.contains(s);
    if has("fable") || has("mythos") || has("opus-5-5") || has("opus-5-6") || has("sonnet-5-5") || has("sonnet-5-6") {
        return (true, false, false);
    }
    if has("haiku-5-5") || has("opus-5") || has("sonnet-5") || has("opus-4-8") || has("opus-4-7") {
        return (true, false, true);
    }
    if has("opus-4-6") || has("sonnet-4-6") {
        return (true, true, true);
    }
    (false, true, true)
}

const DIFFERENT_CONVERSATION_NO_HEADER: &str = "Extra inputs are not permitted. That setting requires the `thinking-binding-controls-2026-08-01` value in the `anthropic-beta` header.";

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
            return Err(bad("thinking.block_binding: Extra inputs are not permitted"));
        }
        for k in ["temperature", "top_p", "top_k"] {
            if body.get(k).is_some() {
                return Err(bad(format!("{k}: this field is not accepted")));
            }
        }
        let thinking = &body["thinking"];
        if thinking.get("block_binding").is_some() && !beta {
            return Err(bad(format!("thinking.block_binding: {DIFFERENT_CONVERSATION_NO_HEADER}")));
        }
        let (adaptive, enabled, disabled) = thinking_types(model);
        match thinking["type"].as_str() {
            Some("adaptive") if !adaptive => return Err(bad(format!("thinking.type: adaptive is not accepted by {model}"))),
            Some("enabled") if !enabled => return Err(bad(format!("thinking.type: enabled is not accepted by {model}"))),
            Some("disabled") if !disabled => return Err(bad(format!("thinking.type: disabled is not accepted by {model}"))),
            Some("enabled") => {
                let budget = thinking["budget_tokens"].as_u64().unwrap_or(0);
                if budget < 1024 || budget >= body["max_tokens"].as_u64().unwrap_or(0) {
                    return Err(bad("thinking.enabled.budget_tokens: must be at least 1024 and less than max_tokens"));
                }
            }
            Some(other) if other != "adaptive" && other != "disabled" => return Err(bad(format!("thinking.type: {other} is not accepted"))),
            _ => {}
        }
        if thinking["type"] != "disabled" && thinking.get("display").is_some_and(|d| !matches!(d.as_str(), Some("summarized" | "omitted"))) {
            return Err(bad("thinking.display: needs a beta header"));
        }
        let messages = body["messages"].as_array().cloned().unwrap_or_default();
        if messages.first().is_none_or(|m| m["role"] != "user") {
            return Err(bad("messages: the first message must use the user role"));
        }
        if messages.last().is_some_and(|m| m["role"] == "assistant") {
            return Err(bad("This model does not support assistant message prefill. The conversation must end with a user message."));
        }
        let forced = matches!(body["tool_choice"]["type"].as_str(), Some("any" | "tool"));
        if forced && (thinking["type"] == "enabled" || NO_FORCED.iter().any(|m| model.starts_with(m))) {
            return Err(bad("Thinking may not be enabled when tool_choice forces tool use."));
        }
        // Results first in a message; thinking in one unbroken run at the start of an assistant message; cache points: at most four, the longer lifetime first.
        for (i, m) in messages.iter().enumerate() {
            let kinds: Vec<String> = blocks(m).iter().map(|b| b["type"].as_str().unwrap_or("").to_string()).collect();
            if m["role"] == "user" {
                if let Some(other) = kinds.iter().position(|k| k != "tool_result") {
                    if kinds[other..].iter().any(|k| k == "tool_result") {
                        return Err(bad(format!("messages.{i}: `tool_result` blocks must come first in the user message, before any other content")));
                    }
                }
            } else {
                let is_thinking = |k: &String| k == "thinking" || k == "redacted_thinking";
                if let Some(first_other) = kinds.iter().position(|k| !is_thinking(k)) {
                    if kinds[first_other..].iter().any(is_thinking) {
                        return Err(bad(format!("messages.{i}.content: `thinking` blocks must be one unbroken run at the start of the message")));
                    }
                }
            }
        }
        let mut lifetimes: Vec<u64> = Vec::new();
        let mut count = 0;
        let mut walk = |v: &Value| {
            fn go(v: &Value, count: &mut usize, lifetimes: &mut Vec<u64>) {
                match v {
                    Value::Object(m) => {
                        if let Some(c) = m.get("cache_control") {
                            *count += 1;
                            lifetimes.push(if c["ttl"] == "1h" { 3600 } else { 300 });
                        }
                        m.values().for_each(|v| go(v, count, lifetimes));
                    }
                    Value::Array(a) => a.iter().for_each(|v| go(v, count, lifetimes)),
                    _ => {}
                }
            }
            go(v, &mut count, &mut lifetimes);
        };
        walk(&body["tools"]);
        walk(&body["system"]);
        walk(&body["messages"]);
        if count > 4 {
            return Err(bad("A maximum of 4 blocks with cache_control may be provided. Found more."));
        }
        if lifetimes.windows(2).any(|w| w[0] < w[1]) {
            return Err(bad("a ttl of 1h must not come after a ttl of 5m: cache_control entries with the longer lifetime come first"));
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
                        return Err(bad(format!("messages.{i}.content.0: {DIFFERENT_CONVERSATION}")));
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
