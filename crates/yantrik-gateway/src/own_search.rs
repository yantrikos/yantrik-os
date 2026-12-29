//! A mind never searches through an account (#2121). The desktop's own search goes through `POST /v1/search`, for the shell only, with a
//! card, a receipt and a mark on what comes back. The chat route must not be a way round it: a tool that searches, or a model that searches
//! by itself, would send the person's words out without any of them.
//!
//! Two rules, both the safe list and not a list of what may not be:
//! - **What a request may carry** ([`admit`]): the fields of [`SAFE`] by name, tools of the type `function` and nothing else. Any other field is
//!   left out, not refused, and named once in the log without its value.
//! - **Which model** ([`searches_alone`], [`Gateway::may_be_sent_to`]): decided on the resolved target, directly before every send, by a short
//!   exact list per kind of account. Such a model is sent only when the person picked it for the mind or as its default; a name is never guessed.

use serde_json::Value;

use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;

/// What the mind is told of a tool or a setting. It does not say what was found in the request.
const SAID: &str = "A search through an account is not for a mind: the desktop's own web search asks the person first.";
/// What the mind is told of a model.
const SAID_MODEL: &str = "A model that searches the web by itself is used only when the person picked it for this mind.";

/// The fields of a chat request that go on: those our own minds send and the usual ones of the chat interface. `n` and `store` go on only
/// as `1` and `false`.
pub(crate) const SAFE: [&str; 35] = [
    "model", "messages", "tools", "tool_choice", "stream", "stream_options", "temperature", "top_p", "top_k", "max_tokens", "max_completion_tokens", "stop", "seed",
    "presence_penalty", "frequency_penalty", "response_format", "parallel_tool_calls", "reasoning", "reasoning_effort", "effort", "thinking", "think", "enable_thinking",
    "chat_template_kwargs", "thinking_budget_tokens", "n", "user", "store", "metadata", "logit_bias", "prompt_cache_key", "logprobs", "top_logprobs", "reasoning_format",
    "include_reasoning",
];
/// The most names of left-out fields kept for one call, and the longest.
const MOST_NAMES: usize = 8;
const LONGEST_NAME: usize = 40;

fn refused() -> Refusal {
    Refusal::new(400, "search_by_itself", SAID)
}

/// `{"type": "function", "function": {…}}`, spelled so.
fn is_function(tool: &Value) -> bool {
    tool.get("type").and_then(Value::as_str) == Some("function") && tool.get("function").is_some_and(Value::is_object)
}

/// A tool as it goes on: its type and its function, nothing else.
fn bare(tool: &Value) -> Value {
    serde_json::json!({ "type": "function", "function": tool["function"] })
}

/// A name for the log: letters, digits and `_-.` only (the rest `_`), cut short.
fn loggable(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).take(LONGEST_NAME).collect()
}

/// `body` cut to the safe list. `Err` when it asks for a search of the account's own (a tool of another type); else the names of the fields left
/// out, once each, without their values.
pub(crate) fn admit(body: &mut Value) -> Result<Vec<String>, Refusal> {
    let Some(map) = body.as_object_mut() else { return Ok(Vec::new()) };
    match map.get("tools") {
        None | Some(Value::Null) => {
            map.remove("tools");
        }
        Some(tools) if tools.as_array().is_some_and(|all| all.iter().all(is_function)) => {
            let bare: Vec<Value> = tools.as_array().into_iter().flatten().map(bare).collect();
            map.insert("tools".into(), Value::Array(bare));
        }
        Some(_) => return Err(refused()),
    }
    match map.get("tool_choice") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if matches!(s.as_str(), "auto" | "none" | "required") => {}
        Some(Value::String(s)) if s == "any" => {
            map.insert("tool_choice".into(), Value::String("required".into()));
        }
        Some(choice) if is_function(&serde_json::json!({ "type": choice.get("type"), "function": choice.get("function") })) => {
            let choice = bare(choice);
            map.insert("tool_choice".into(), choice);
        }
        Some(_) => return Err(refused()),
    }
    let mut left_out: Vec<String> = Vec::new();
    map.retain(|name, value| {
        let keep = SAFE.contains(&name.as_str())
            && match name.as_str() {
                "n" => value.as_u64() == Some(1),
                "store" => value == &Value::Bool(false),
                _ => true,
            };
        if !keep {
            let name = loggable(name);
            if !name.is_empty() && left_out.len() < MOST_NAMES && !left_out.contains(&name) {
                left_out.push(name);
            }
        }
        keep
    });
    Ok(left_out)
}

/// Whether this target, as resolved, is a model that searches by itself: the whole list, by the kind of account (its address) and the model.
/// A model at home never is.
pub(crate) fn searches_alone(target: &Target) -> bool {
    let Some(rest) = target.base_url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', ':']).next().unwrap_or("").to_ascii_lowercase();
    let model = target.model.to_ascii_lowercase();
    match host.as_str() {
        // Groq's compound systems search and run code on their own.
        "api.groq.com" => model.strip_prefix("groq/").unwrap_or(&model).starts_with("compound"),
        "openrouter.ai" | "nano-gpt.com" => model.ends_with(":online"),
        // Every Perplexity model answers from a search.
        "api.perplexity.ai" => true,
        _ => false,
    }
}

impl Gateway {
    /// `Ok` when `target` may be sent this call: a model that does not search by itself, or one that does and that the person picked for this
    /// mind or as its default. Asked of the resolved target directly before every send: after `picked`, a move or a fall to another model.
    pub(crate) fn may_be_sent_to(&self, grant: &Grant, target: &Target) -> Result<(), Refusal> {
        if !searches_alone(target) {
            return Ok(());
        }
        let picked = self.accounts.picked_model(&grant.harness).ok().and_then(|id| crate::route::parse(&id));
        match picked {
            Some(p) if p.account == target.account && p.model == target.model => Ok(()),
            _ => Err(Refusal::new(400, "search_by_itself", SAID_MODEL)),
        }
    }
}
