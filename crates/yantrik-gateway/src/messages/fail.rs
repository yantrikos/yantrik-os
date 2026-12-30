//! Errors and stop reasons in the words the rest of the gateway knows (`carry_on`, `fall`, `wait`, `health`, `context`).
//! Documentation: api/errors (400 invalid_request_error, 401 authentication_error, 403 permission_error, 404 not_found_error,
//! 413 request_too_large, 429 rate_limit_error with `retry-after`, 500 api_error, 529 overloaded_error); an `error` event inside a stream.

use serde_json::{json, Value};

fn kind_of(status: u16) -> &'static str {
    match status {
        400 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    }
}

fn sentence_of(status: u16) -> String {
    match status {
        401 => "Anthropic did not accept the account's key.".into(),
        403 => "Anthropic says this account may not do that.".into(),
        404 => "Anthropic does not know that model or address.".into(),
        413 => "The request is too large for Anthropic.".into(),
        429 => "Anthropic is limiting this account for now.".into(),
        529 => "Anthropic is overloaded.".into(),
        s => format!("Anthropic answered with an error ({s})."),
    }
}

/// Only letters, digits and `_ -`: a word of the provider's is shown as a word.
fn word(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(64).collect()
}

/// The provider's error as an OpenAI one: `{"error": {"message", "type", "code"}}`. The message is the provider's own when it sent one
/// (the context window sentence is read from it); a body that is not an error is not echoed.
pub(crate) fn error_body(status: u16, native: &[u8]) -> Value {
    let v = serde_json::from_slice::<Value>(native).ok();
    let e = v.as_ref().map(|v| &v["error"]).filter(|e| e.is_object());
    let kind = e.and_then(|e| e["type"].as_str()).map(word).filter(|k| !k.is_empty()).unwrap_or_else(|| kind_of(status).to_string());
    let message = e.and_then(|e| e["message"].as_str()).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| sentence_of(status));
    json!({ "error": { "message": message, "type": kind, "code": kind } })
}

/// `(finish_reason, a plain sentence to add when the answer has no text)` for a stop reason
/// (documentation: build-with-claude/handling-stop-reasons).
pub(crate) fn finish(stop_reason: &str) -> (&'static str, Option<String>) {
    match stop_reason {
        "end_turn" | "stop_sequence" => ("stop", None),
        "tool_use" => ("tool_calls", None),
        "max_tokens" | "model_context_window_exceeded" => ("length", None),
        "refusal" => ("content_filter", Some("Claude declined to answer this request.".into())),
        "pause_turn" => ("stop", Some("Claude paused before finishing; ask it to go on.".into())),
        other => ("stop", Some(format!("Claude stopped for a reason this gateway does not know: {}.", word(other)))),
    }
}
