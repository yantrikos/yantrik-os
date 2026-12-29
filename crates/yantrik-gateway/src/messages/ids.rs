//! Tool ids the API takes (`^[a-zA-Z0-9_-]+$`, at most 64): an id from another provider, kept in a chat that moved here, is renamed
//! in the call and in its result alike, and two different ids never become one.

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
