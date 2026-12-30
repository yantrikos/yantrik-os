//! Cache points (documentation: build-with-claude/prompt-caching): after the last tool, after the last system block and on the last
//! block of the newest message, so that the next step of a turn reads everything before it. Three of the four allowed; nothing else in
//! the request may change between two steps of a turn. The tools and the system text, which a chat keeps for good, are held for an
//! hour; the newest message for the default five minutes (a longer lifetime may not come after a shorter one).

use serde_json::{json, Value};

fn ephemeral() -> Value {
    json!({ "type": "ephemeral" })
}

fn for_an_hour() -> Value {
    json!({ "type": "ephemeral", "ttl": "1h" })
}

/// A point may not stand on thinking or on an empty text.
fn takes(block: &Value) -> bool {
    let thinking = matches!(block["type"].as_str(), Some("thinking" | "redacted_thinking"));
    let empty = block["type"] == "text" && block["text"].as_str().is_none_or(|t| t.trim().is_empty());
    !(thinking || empty)
}

pub(crate) fn mark(body: &mut Value) {
    // `get_mut`, not an index: an index would make the missing key.
    for part in ["tools", "system"] {
        if let Some(last) = body.get_mut(part).and_then(Value::as_array_mut).and_then(|t| t.last_mut()) {
            last["cache_control"] = for_an_hour();
        }
    }
    let newest = body.get_mut("messages").and_then(Value::as_array_mut).and_then(|m| m.last_mut()).and_then(|m| m.get_mut("content")).and_then(Value::as_array_mut);
    if let Some(block) = newest.and_then(|c| c.iter_mut().rev().find(|b| takes(b))) {
        block["cache_control"] = ephemeral();
    }
}
