//! A JSON answer as the minds read it.

use serde_json::{json, Value};

use super::stand_in::*;
use super::Kept;

fn answered(native: Value) -> Value {
    let stand = StandIn::saying(vec![Say::Json(200, vec![], native)]);
    let reply = call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "q"}]}));
    assert_eq!(reply.status, 200);
    assert!(reply.content_type.contains("json"));
    serde_json::from_str(&text_of(reply)).expect("JSON")
}

#[test]
fn text_thinking_and_tool_calls_come_back_in_the_shape_the_other_accounts_use() {
    let v = answered(json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-5-6", "stop_reason": "tool_use",
        "content": [{"type": "thinking", "thinking": "let me see", "signature": "sig=="}, {"type": "text", "text": "Looking."},
            {"type": "tool_use", "id": "toolu_1", "name": "weather", "input": {"city": "Oslo"}}, {"type": "tool_use", "id": "toolu_2", "name": "weather", "input": {"city": "Rome"}}],
        "usage": {"input_tokens": 10, "output_tokens": 20}}));
    let m = &v["choices"][0]["message"];
    assert_eq!(m["role"], "assistant");
    assert_eq!(m["content"], "Looking.");
    assert_eq!(m["reasoning_content"], "let me see");
    let calls = m["tool_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!((calls[0]["id"].as_str(), calls[0]["type"].as_str(), calls[0]["function"]["name"].as_str()), (Some("toolu_1"), Some("function"), Some("weather")));
    assert_eq!(serde_json::from_str::<Value>(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap(), json!({"city": "Oslo"}));
    assert_eq!(v["choices"][0]["finish_reason"], "tool_calls");
}

#[test]
fn usage_counts_the_cache_in_the_prompt_and_says_what_was_read_from_it() {
    let v = answered(json!({"id": "m", "type": "message", "role": "assistant", "model": "claude-sonnet-5-6", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}],
        "usage": {"input_tokens": 50, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 200, "output_tokens": 7}}));
    assert_eq!(v["usage"]["prompt_tokens"], 1250);
    assert_eq!(v["usage"]["completion_tokens"], 7);
    assert_eq!(v["usage"]["total_tokens"], 1257);
    assert_eq!(v["usage"]["prompt_tokens_details"]["cached_tokens"], 1000);
    // The gateway's own readers see the same.
    let text = v.to_string();
    assert_eq!(crate::usage::usage(text.as_bytes()), Some((1250, 7)));
    assert_eq!(crate::usage::cached(text.as_bytes()), 1000);
}

#[test]
fn a_refusal_and_a_cut_answer_say_so() {
    let v = answered(json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "refusal", "content": [], "usage": {"input_tokens": 1, "output_tokens": 0}}));
    assert_eq!(v["choices"][0]["finish_reason"], "content_filter");
    assert!(!v["choices"][0]["message"]["content"].as_str().unwrap().is_empty(), "the person reads a sentence, not an empty answer");
    let v = answered(json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "max_tokens", "content": [{"type": "text", "text": "partial"}], "usage": {"input_tokens": 1, "output_tokens": 9}}));
    assert_eq!(v["choices"][0]["finish_reason"], "length");
    assert_eq!(v["choices"][0]["message"]["content"], "partial");
}

#[test]
fn an_answer_with_no_text_has_null_content_when_it_has_tool_calls() {
    let v = answered(json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "tool_use", "content": [{"type": "tool_use", "id": "t", "name": "f", "input": {}}], "usage": {"input_tokens": 1, "output_tokens": 1}}));
    assert!(v["choices"][0]["message"]["content"].is_null());
}

#[test]
fn the_thinking_of_a_tool_turn_is_kept_for_the_next_step_by_the_call_id() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "tool_use",
        "content": [{"type": "thinking", "thinking": "hm", "signature": "SIG"}, {"type": "redacted_thinking", "data": "ENC"}, {"type": "tool_use", "id": "toolu_k", "name": "f", "input": {}}],
        "usage": {"input_tokens": 1, "output_tokens": 1}}))]);
    let _ = text_of(call(&stand, &kept, json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "q"}]})));
    let got = kept.get("pi", "toolu_k").expect("kept");
    assert_eq!(got, vec![json!({"type": "thinking", "thinking": "hm", "signature": "SIG"}), json!({"type": "redacted_thinking", "data": "ENC"})]);
    assert!(kept.get("someone-else", "toolu_k").is_none(), "per grant");
}
