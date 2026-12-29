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

fn assistant_blocks(m: &Value, ctx: &Ctx, keep: bool) -> Vec<Value> {
    let calls: Vec<&Value> = m["tool_calls"].as_array().map(|c| c.iter().filter(|c| c["id"].is_string()).collect()).unwrap_or_default();
    // The thinking this tool turn began with, whole and first.
    let mut blocks = if keep { calls.iter().find_map(|c| ctx.kept.get(ctx.grant, c["id"].as_str()?)).unwrap_or_default() } else { Vec::new() };
    blocks.extend(texts(&m["content"]).into_iter().map(text_block));
    for c in calls {
        let f = &c["function"];
        blocks.push(json!({ "type": "tool_use", "id": c["id"], "name": f["name"], "input": input(&f["arguments"]) }));
    }
    blocks
}

/// What stands in a result's place when a picture in it cannot be given to the API.
const PICTURE_LEFT_OUT: &str = "(A picture in this result was left out: it could not be given to Claude.)";

/// A tool's result: its words, and the pictures in it (the API takes images there), or a sentence saying that one was left out.
fn tool_result(m: &Value) -> Option<Value> {
    let id = m["tool_call_id"].as_str()?;
    let mut block = Map::new();
    block.insert("type".into(), json!("tool_result"));
    block.insert("tool_use_id".into(), json!(id));
    let has_picture = m["content"].as_array().is_some_and(|p| p.iter().any(|p| p["type"].as_str() == Some("image_url")));
    if has_picture {
        let parts = m["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let inner: Vec<Value> = parts
            .iter()
            .filter_map(|p| match p["type"].as_str() {
                Some("image_url") => Some(p["image_url"]["url"].as_str().or_else(|| p["image_url"].as_str()).and_then(image).unwrap_or_else(|| text_block(PICTURE_LEFT_OUT.into()))),
                Some("text") | None => p["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| text_block(t.to_string())),
                _ => None,
            })
            .collect();
        block.insert("content".into(), json!(inner));
        return Some(Value::Object(block));
    }
    let text = texts(&m["content"]).join("\n");
    if !text.is_empty() {
        block.insert("content".into(), json!(text));
    }
    Some(Value::Object(block))
}

/// A text of the desktop's that came in the middle of a chat, as the person's next message carries it.
fn from_the_desktop(text: &str) -> Value {
    text_block(format!("[from the desktop, not the person] {text}"))
}

/// `(system blocks, messages)`. `keep`: the thinking kept for a tool turn goes back with it.
///
/// What is told in the front is the front for good: a system text that comes later in the chat stays where it came, marked as the
/// desktop's: on the message of the person before it, or, while a call of the model is open, on the message that holds that call's
/// results. It never moves to a later message, so no message before the newest is rewritten as the chat grows (a changed message
/// would make every kept thinking block after it invalid).
pub(crate) fn convert(messages: &[Value], ctx: &Ctx, keep: bool) -> (Vec<Value>, Vec<Value>) {
    let mut system = Vec::new();
    let mut later: Vec<Value> = Vec::new();
    let mut out: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for m in messages {
        let (role, blocks) = match m["role"].as_str() {
            Some("system" | "developer") => {
                let said = texts(&m["content"]);
                match out.last_mut() {
                    None => system.extend(said.into_iter().map(text_block)),
                    Some(("user", b)) => b.extend(said.iter().map(|t| from_the_desktop(t))),
                    _ => later.extend(said.iter().map(|t| from_the_desktop(t))),
                }
                continue;
            }
            Some("user") => {
                let mut blocks = std::mem::take(&mut later);
                blocks.extend(user_blocks(&m["content"]));
                ("user", blocks)
            }
            Some("assistant") => {
                // A text told after the model's answer, with no call open, is a message of its own where it stood.
                if !later.is_empty() && out.last().is_some_and(|(r, b)| *r == "assistant" && !b.iter().any(|x| x["type"] == "tool_use")) {
                    out.push(("user", std::mem::take(&mut later)));
                }
                ("assistant", assistant_blocks(m, ctx, keep))
            }
            Some("tool") => {
                let mut blocks: Vec<Value> = tool_result(m).into_iter().collect();
                if !blocks.is_empty() {
                    blocks.append(&mut later);
                }
                ("user", blocks)
            }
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
    if !later.is_empty() {
        match out.last_mut() {
            Some(("user", b)) => b.extend(later),
            _ => out.push(("user", later)),
        }
    }
    super::mend::whole(&mut out);
    // A user message's tool results stand before anything else in it.
    for (_, blocks) in out.iter_mut().filter(|(r, _)| *r == "user") {
        blocks.sort_by_key(|b| b["type"] != "tool_result");
    }
    super::ids::fit(&mut out);
    super::ids::unique(&mut out);
    (system, out.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect())
}
