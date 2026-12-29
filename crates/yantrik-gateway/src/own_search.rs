//! A mind never searches through an account (#2121). The desktop's own search goes through `POST /v1/search`, for the shell only, with a
//! card, a receipt and a mark on what comes back. The chat route must not be a way round it: a tool that searches, or a model that searches
//! by itself, would send the person's words out without any of them.
//!
//! Two rules, both the safe list and not a list of what may not be:
//! - **What a request may carry** ([`admit`]): the fields of [`SAFE`] by name, tools of the type `function` and nothing else. Any other field is
//!   left out, not refused, and named once in the log without its value.
//! - **Which model** ([`searches_alone_at`], [`Gateway::may_be_sent_to`]): decided on the resolved target, directly before every send, by a short
//!   exact list per kind of account (`own_search_models`). Such a model is sent only when the person picked it for the mind or as its default; a name is never guessed.

use serde_json::Value;

use crate::own_search_models::searches_alone_at;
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
/// The fields that are left out and named in the log: the ones a mind or an SDK is known to send. A mind chooses the names of its fields and a
/// name can carry text, so any other is only counted ("and 3 unknown"). `n` and `store` are here for the values that are left out.
const KNOWN_LEFT_OUT: [&str; 38] = [
    "models", "preset", "plugins", "web_search_options", "extra_body", "search_parameters", "enable_search", "service_tier", "prediction", "provider", "route", "transforms", "n",
    "store", "web_search", "search", "citations", "modalities", "audio", "verbosity", "safety_identifier", "repetition_penalty", "min_p", "top_a", "best_of", "suffix", "echo",
    "max_output_tokens", "previous_response_id", "stop_sequences", "tool_config", "options", "keep_alive", "cache_prompt", "repeat_penalty", "prompt_cache_retention",
    "functions", "function_call",
];

/// What a mind that still writes the old way is told.
const OLD_STYLE: &str = "`functions` and `function_call` are the old way and are not passed on. Send `tools` (each `{\"type\": \"function\", \"function\": {…}}`) and `tool_choice`.";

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

/// `body` cut to the safe list. `Err` when it asks for a search of the account's own (a tool of another type); else the names of the fields left
/// out, once each, without their values.
pub(crate) fn admit(body: &mut Value) -> Result<Vec<String>, Refusal> {
    let Some(map) = body.as_object_mut() else { return Ok(Vec::new()) };
    let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
    if ["functions", "function_call"].iter().any(|old| map.get(*old).is_some_and(|v| !empty(v))) {
        return Err(Refusal::new(400, "use_tools", OLD_STYLE));
    }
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
    // Without tools there is nothing to choose among or to call at once: an account refuses either.
    if map.get("tools").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        for gone in ["tools", "tool_choice", "parallel_tool_calls"] {
            map.remove(gone);
        }
    }
    let (mut left_out, mut unknown): (Vec<String>, usize) = (Vec::new(), 0);
    map.retain(|name, value| {
        let keep = SAFE.contains(&name.as_str())
            && match name.as_str() {
                "n" => value.as_u64() == Some(1),
                "store" => value == &Value::Bool(false),
                _ => true,
            };
        if !keep {
            match KNOWN_LEFT_OUT.contains(&name.as_str()) {
                true => left_out.push(name.clone()),
                false => unknown += 1,
            }
        }
        keep
    });
    if unknown > 0 {
        left_out.push(format!("and {unknown} unknown"));
    }
    Ok(left_out)
}

impl Gateway {
    /// `Ok` when `target` may be sent this call: a model that does not search by itself, or one that does and that the person themselves
    /// picked for this mind or as its default. Asked of the resolved target directly before every send: after `picked`, a move or a fall to
    /// another model. Not "the model `picked` gives": that is also the first usable one when nothing is picked or the pick is too small.
    pub(crate) fn may_be_sent_to(&self, grant: &Grant, target: &Target) -> Result<(), Refusal> {
        if !searches_alone_at(&target.base_url, &target.model) {
            return Ok(());
        }
        let is = |id: &String| crate::route::parse(id).is_some_and(|p| p.account == target.account && p.model == target.model);
        if self.accounts.picked_by_person(&grant.harness).iter().any(is) {
            Ok(())
        } else {
            Err(Refusal::new(400, "search_by_itself", SAID_MODEL))
        }
    }

    /// Whether a mind is offered this model: not one that would be refused by name, unless it is the person's own pick (`picks`).
    pub(crate) fn offers(&self, account: &str, model: &str, picks: &[String]) -> bool {
        let alone = self.accounts.address(account).is_some_and(|address| searches_alone_at(&address, model));
        !alone || picks.iter().any(|id| crate::route::parse(id).is_some_and(|p| p.account == account && p.model == model))
    }
}
