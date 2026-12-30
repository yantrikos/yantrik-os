//! Tool ids the API takes (`^[a-zA-Z0-9_-]+$`, at most 64): an id from another provider, kept in a chat that moved here, is renamed
//! in the call and in its result alike, and two different ids never become one. An id the chat used for two calls (a harness that counts
//! from zero in each turn) is made two: the later call and its result take a new one, alike.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::mend::Turns;

const LONGEST: usize = 64;

fn fits(id: &str) -> bool {
    !id.is_empty() && id.len() <= LONGEST && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn each(out: &mut Turns, f: &mut dyn FnMut(&mut Value)) {
    for (_, blocks) in out.iter_mut() {
        for b in blocks.iter_mut() {
            match b["type"].as_str() {
                Some("tool_use") => f(&mut b["id"]),
                Some("tool_result") => f(&mut b["tool_use_id"]),
                _ => {}
            }
        }
    }
}

/// The same request gives the same names; an id that is fine is never touched.
pub(crate) fn fit(out: &mut Turns) {
    let (mut taken, mut wrong): (HashSet<String>, Vec<String>) = Default::default();
    each(out, &mut |v| {
        if let Some(id) = v.as_str() {
            if fits(id) {
                taken.insert(id.to_string());
            } else if !wrong.iter().any(|w| w == id) {
                wrong.push(id.to_string());
            }
        }
    });
    if wrong.is_empty() {
        return;
    }
    let mut renamed: HashMap<String, String> = HashMap::new();
    for own in wrong {
        let plain: String = own.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(LONGEST).collect();
        let plain = if plain.is_empty() { "tool".to_string() } else { plain };
        let (mut sent, mut n) = (plain.clone(), 1);
        while !taken.insert(sent.clone()) {
            n += 1;
            let end = format!("_{n}");
            sent = plain.chars().take(LONGEST - end.len()).collect::<String>() + &end;
        }
        renamed.insert(own, sent);
    }
    each(out, &mut |v| {
        if let Some(new) = v.as_str().and_then(|id| renamed.get(id)) {
            *v = Value::String(new.clone());
        }
    });
}

/// An id one call already used is never used by a later call: the later call, and the result right after it, get a new id, alike. Two
/// calls with one id in one message take their results in order.
pub(crate) fn unique(out: &mut Turns) {
    let mut taken: HashSet<String> = HashSet::new();
    each(out, &mut |v| {
        if let Some(id) = v.as_str() {
            taken.insert(id.to_string());
        }
    });
    let mut used: HashSet<String> = HashSet::new();
    for i in 0..out.len() {
        if out[i].0 != "assistant" {
            continue;
        }
        // Results wait in the next message, in order; the nth result of an id goes with the nth call of it in this message.
        let mut renamed: Vec<(String, String)> = Vec::new();
        for b in out[i].1.iter_mut().filter(|b| b["type"] == "tool_use") {
            let Some(id) = b["id"].as_str().map(str::to_string) else { continue };
            if used.insert(id.clone()) {
                continue;
            }
            let mut n = 1;
            let new = loop {
                n += 1;
                let tail = format!("_{n}");
                let candidate = id.chars().take(LONGEST - tail.len()).collect::<String>() + &tail;
                if taken.insert(candidate.clone()) {
                    break candidate;
                }
            };
            used.insert(new.clone());
            b["id"] = Value::String(new.clone());
            renamed.push((id, new));
        }
        if let Some(next) = out.get_mut(i + 1).filter(|n| n.0 == "user") {
            for (old, new) in renamed {
                if let Some(r) = next.1.iter_mut().find(|b| b["type"] == "tool_result" && b["tool_use_id"].as_str() == Some(old.as_str())) {
                    r["tool_use_id"] = Value::String(new);
                }
            }
        }
    }
}
