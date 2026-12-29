//! A mind never searches through an account (#2121). The desktop's own search goes through `POST /v1/search`, for the shell only, with a
//! card, a receipt and a mark on what comes back. The chat route must not be a way round it: a tool that searches, or a model that searches
//! by itself, would send the person's words out without any of them.
//!
//! What may pass is the safe list, not a list of what may not: tools of the type `function`, and nothing that names a search. Whatever else
//! is refused in one sentence of ours, before the account is asked, for every kind of account.

use serde_json::Value;

use crate::policy::Refusal;

/// What the mind is told. It does not say what was found in the request.
const SAID: &str = "A search through an account is not for a mind: the desktop's own web search asks the person first.";

/// Words in a model's name, or in the name of a setting of the request, that make the account search by itself.
const SEARCHING: [&str; 7] = ["search", "online", "compound", "sonar", "research", "browse", "plugin"];

fn refused() -> Refusal {
    Refusal::new(400, "search_by_itself", SAID)
}

fn names_a_search(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    SEARCHING.iter().any(|w| text.contains(w))
}

/// Only a tool that is a function: `{"type": "function", "function": {…}}`, spelled so.
fn is_function(tool: &Value) -> bool {
    tool.get("type").and_then(Value::as_str) == Some("function") && tool.get("function").is_some_and(Value::is_object)
}

/// `Ok` when `body` asks for no search of the account's own.
pub(crate) fn check(body: &Value) -> Result<(), Refusal> {
    let Some(map) = body.as_object() else { return Ok(()) };
    if map.keys().any(|k| names_a_search(k)) {
        return Err(refused());
    }
    if let Some(tools) = map.get("tools") {
        if !tools.as_array().is_some_and(|all| all.iter().all(is_function)) {
            return Err(refused());
        }
    }
    match map.get("tool_choice") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if matches!(s.as_str(), "auto" | "none" | "required") => {}
        Some(choice) if is_function(&serde_json::json!({ "type": choice.get("type"), "function": choice.get("function") })) => {}
        Some(_) => return Err(refused()),
    }
    if map.get("model").and_then(Value::as_str).is_some_and(names_a_search) {
        return Err(refused());
    }
    Ok(())
}
