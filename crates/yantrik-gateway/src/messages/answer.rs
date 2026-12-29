//! A JSON answer as an OpenAI completion, and the pieces both it and a stream share.

use serde_json::{json, Value};

use super::{fail, Ctx};

/// `prompt_tokens` = input + cache read + cache write; `cached_tokens` = cache read.
pub(crate) fn usage(u: &Value) -> Value {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let (read, write) = (n("cache_read_input_tokens"), n("cache_creation_input_tokens"));
    let prompt = n("input_tokens") + read + write;
    let out = n("output_tokens");
    json!({ "prompt_tokens": prompt, "completion_tokens": out, "total_tokens": prompt + out, "prompt_tokens_details": { "cached_tokens": read } })
}

/// What a tool turn must give back to the API: the thinking blocks, whole.
pub(crate) fn keep(kept: &super::Kept, grant: &str, tool_ids: &[String], thinking: Vec<Value>) {
    if !tool_ids.is_empty() {
        kept.put(grant, tool_ids, thinking);
    }
}

pub(crate) fn completion(native: &Value, ctx: &Ctx) -> Value {
    let (mut text, mut thought, mut calls, mut thinking, mut ids) = (String::new(), String::new(), Vec::new(), Vec::new(), Vec::new());
    for block in native["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
            Some("thinking") => {
                thought.push_str(block["thinking"].as_str().unwrap_or_default());
                thinking.push(block.clone());
            }
            Some("redacted_thinking") => thinking.push(block.clone()),
            Some("tool_use") => {
                ids.push(block["id"].as_str().unwrap_or_default().to_string());
                calls.push(json!({ "id": block["id"], "type": "function", "function": { "name": block["name"], "arguments": block["input"].to_string() } }));
            }
            _ => {}
        }
    }
    let stop = native["stop_reason"].as_str().unwrap_or("end_turn");
    // A refusal after a whole tool call does not run that call: nothing of the calls (or of their thinking) goes on.
    let refusal = stop == "refusal";
    if refusal {
        calls.clear();
        ids.clear();
        thinking.clear();
    }
    let (finish, said) = fail::finish(stop);
    match said {
        Some(said) if refusal && !text.is_empty() => text = format!("{text}\n\n{said}"),
        Some(said) if text.is_empty() => text = said,
        _ => {}
    }
    ctx.drops.fetch_add(super::binding::dropped(native), std::sync::atomic::Ordering::Relaxed);
    keep(ctx.kept, ctx.grant, &ids, thinking);
    let mut message = json!({ "role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { json!(text) } });
    if !thought.is_empty() {
        message["reasoning_content"] = json!(thought);
    }
    if !calls.is_empty() {
        message["tool_calls"] = json!(calls);
    }
    json!({
        "id": format!("chatcmpl-{}", native["id"].as_str().unwrap_or("native")),
        "object": "chat.completion",
        "model": native["model"],
        "choices": [{ "index": 0, "message": message, "finish_reason": finish }],
        "usage": usage(&native["usage"]),
    })
}
