//! A history the API would refuse is mended, never sent as it is (#2110, round 2): a call without its result, a result without its
//! call, a conversation that does not begin with the person or ends with the assistant. The other accounts get the same: a call stays
//! only where its result stands right after it, and a result only where its call stands right before it.

use serde_json::{json, Value};

pub(crate) type Turns = Vec<(&'static str, Vec<Value>)>;

const GO_ON: &str = "[from the desktop, not the person] Go on.";
const SO_FAR: &str = "(The conversation so far.)";

fn ids_of(blocks: &[Value], kind: &str, key: &str) -> Vec<String> {
    blocks.iter().filter(|b| b["type"] == kind).filter_map(|b| b[key].as_str().map(str::to_string)).collect()
}

fn thinking(b: &Value) -> bool {
    matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking"))
}

/// Calls and results that have no partner next to them are left out; what is left of a message is kept if it says anything.
fn pairs(out: &mut Turns) {
    for i in 0..out.len() {
        if out[i].0 != "assistant" {
            continue;
        }
        let calls = ids_of(&out[i].1, "tool_use", "id");
        let answered = out.get(i + 1).filter(|n| n.0 == "user").map(|n| ids_of(&n.1, "tool_result", "tool_use_id")).unwrap_or_default();
        let both: Vec<&String> = calls.iter().filter(|c| answered.contains(c)).collect();
        out[i].1.retain(|b| b["type"] != "tool_use" || b["id"].as_str().is_some_and(|id| both.iter().any(|c| *c == id)));
        if let Some(next) = out.get_mut(i + 1).filter(|n| n.0 == "user") {
            next.1.retain(|b| b["type"] != "tool_result" || b["tool_use_id"].as_str().is_some_and(|id| both.iter().any(|c| *c == id)));
        }
    }
    // A result whose call is not in the message before it.
    for i in 0..out.len() {
        if out[i].0 != "user" {
            continue;
        }
        let before = i.checked_sub(1).filter(|p| out[*p].0 == "assistant").map(|p| ids_of(&out[p].1, "tool_use", "id")).unwrap_or_default();
        out[i].1.retain(|b| b["type"] != "tool_result" || b["tool_use_id"].as_str().is_some_and(|id| before.iter().any(|c| c == id)));
    }
    out.retain(|(role, blocks)| !blocks.is_empty() && (*role != "assistant" || !blocks.iter().all(thinking)));
}

fn merge(out: &mut Turns) {
    let mut merged: Turns = Vec::new();
    for (role, blocks) in out.drain(..) {
        match merged.last_mut() {
            Some((last, b)) if *last == role => b.extend(blocks),
            _ => merged.push((role, blocks)),
        }
    }
    *out = merged;
}

pub(crate) fn whole(out: &mut Turns) {
    // Mending one fault can leave another (two messages of one role side by side), so twice.
    for _ in 0..2 {
        pairs(out);
        merge(out);
    }
    if out.first().is_some_and(|(r, _)| *r == "assistant") {
        out.insert(0, ("user", vec![json!({"type": "text", "text": SO_FAR})]));
    }
    if out.last().is_some_and(|(r, _)| *r == "assistant") {
        out.push(("user", vec![json!({"type": "text", "text": GO_ON})]));
    }
}
