//! The conversation: system texts, user, assistant and tool messages as Messages API blocks.

use serde_json::{json, Map, Value};

use super::Ctx;

/// The text parts of a message's content, joined; empty parts are left out.
fn texts(content: &Value) -> Vec<String> {
    match content {
        Value::String(s) => vec![s.clone()],
        Value::Array(parts) => parts.iter().filter(|p| p["type"].as_str().is_none_or(|t| t == "text")).filter_map(|p| p["text"].as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|t| !t.trim().is_empty())
    .collect()
}

fn text_block(t: String) -> Value {
    json!({ "type": "text", "text": t })
}

/// `data:image/png;base64,…` as an image block; an address as a url source.
fn image(url: &str) -> Option<Value> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',')?;
        let media = meta.strip_suffix(";base64")?;
        return (!data.is_empty()).then(|| json!({ "type": "image", "source": { "type": "base64", "media_type": media, "data": data } }));
    }
    (url.starts_with("https://") || url.starts_with("http://")).then(|| json!({ "type": "image", "source": { "type": "url", "url": url } }))
}

fn user_blocks(content: &Value) -> Vec<Value> {
    match content {
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| match p["type"].as_str() {
                Some("image_url") => p["image_url"]["url"].as_str().or_else(|| p["image_url"].as_str()).and_then(image),
                Some("text") | None => p["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| text_block(t.to_string())),
                _ => None,
            })
            .collect(),
        other => texts(other).into_iter().map(text_block).collect(),
    }
}

/// A call's arguments as the object the API wants: one that cannot be read is an empty object.
fn input(arguments: &Value) -> Value {
    match arguments {
        Value::String(s) => serde_json::from_str::<Value>(s).ok().filter(Value::is_object).unwrap_or_else(|| json!({})),
        Value::Object(_) => arguments.clone(),
        _ => json!({}),
    }
}

fn assistant_blocks(m: &Value, ctx: &Ctx) -> Vec<Value> {
    let calls: Vec<&Value> = m["tool_calls"].as_array().map(|c| c.iter().filter(|c| c["id"].is_string()).collect()).unwrap_or_default();
    // The thinking this tool turn began with, whole and first.
    let mut blocks = calls.iter().find_map(|c| ctx.kept.get(ctx.grant, c["id"].as_str()?)).unwrap_or_default();
    blocks.extend(texts(&m["content"]).into_iter().map(text_block));
    for c in calls {
        let f = &c["function"];
        blocks.push(json!({ "type": "tool_use", "id": c["id"], "name": f["name"], "input": input(&f["arguments"]) }));
    }
    blocks
}

fn tool_result(m: &Value) -> Option<Value> {
    let id = m["tool_call_id"].as_str()?;
    let mut block = Map::new();
    block.insert("type".into(), json!("tool_result"));
    block.insert("tool_use_id".into(), json!(id));
    let text = texts(&m["content"]).join("\n");
    if !text.is_empty() {
        block.insert("content".into(), json!(text));
    }
    Some(Value::Object(block))
}

/// `(system blocks, messages)`.
pub(crate) fn convert(messages: &[Value], ctx: &Ctx) -> (Vec<Value>, Vec<Value>) {
    let mut system = Vec::new();
    let mut out: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for m in messages {
        let (role, blocks) = match m["role"].as_str() {
            Some("system" | "developer") => {
                system.extend(texts(&m["content"]).into_iter().map(text_block));
                continue;
            }
            Some("user") => ("user", user_blocks(&m["content"])),
            Some("assistant") => ("assistant", assistant_blocks(m, ctx)),
            Some("tool") => ("user", tool_result(m).into_iter().collect()),
            _ => continue,
        };
        if blocks.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some((last, b)) if *last == role => b.extend(blocks),
            _ => out.push((role, blocks)),
        }
    }
    // The conversation begins with the person.
    if out.first().is_some_and(|(r, _)| *r == "assistant") {
        out.insert(0, ("user", vec![text_block("(The conversation so far.)".into())]));
    }
    // A user message's tool results stand before anything else in it.
    for (role, blocks) in out.iter_mut().filter(|(r, _)| *r == "user") {
        let _ = role;
        blocks.sort_by_key(|b| b["type"] != "tool_result");
    }
    (system, out.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect())
}
