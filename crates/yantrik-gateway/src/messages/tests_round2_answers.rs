//! Round 2, the answer side and the account's memory: a refusal, an account that does not know the binding controls, the count of
//! what the API left out.

use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use super::binding::Refused;
use super::stand_in::*;
use super::{chat, Kept};

fn user(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

fn ask(stand: &StandIn, ctx: &super::Ctx, body: Value) -> crate::upstream::Reply {
    chat(stand, ctx, BASE, Some(KEY), body.to_string().as_bytes()).unwrap().unwrap()
}

fn json_answer(content: Value, stop: &str) -> Say {
    Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "claude-sonnet-5-6", "stop_reason": stop, "content": content, "usage": {"input_tokens": 5, "output_tokens": 2}}))
}

#[test]
fn a_refusal_after_a_whole_tool_call_does_not_run_that_call_in_a_whole_answer() {
    let stand = StandIn::saying(vec![json_answer(json!([{"type": "tool_use", "id": "toolu_1", "name": "delete_all", "input": {"sure": true}}]), "refusal")]);
    let out: Value = serde_json::from_str(&text_of(call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [user("go")]})))).unwrap();
    let choice = &out["choices"][0];
    assert!(choice["message"].get("tool_calls").is_none(), "{out}");
    assert_eq!(choice["finish_reason"], "content_filter");
    assert!(choice["message"]["content"].as_str().unwrap().contains("declined"), "a sentence says why nothing was done");
}

#[test]
fn a_refusal_after_a_whole_tool_call_does_not_run_that_call_in_a_stream() {
    let mut p = start(10, 0, 0);
    p.extend(tool_block(0, "toolu_1", "delete_all", &["{\"sure\":", "true}"]).into_iter().flatten());
    p.extend(end("refusal", 4).into_iter().flatten());
    let stand = StandIn::saying(vec![Say::Events(vec![p])]);
    let out = text_of(call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("go")]})));
    let cs = chunks(&out);
    assert!(cs.iter().all(|c| c["choices"][0]["delta"].get("tool_calls").is_none()), "nothing of the call reaches the mind: {out}");
    let finish: Vec<&Value> = cs.iter().map(|c| &c["choices"][0]["finish_reason"]).filter(|f| f.is_string()).collect();
    assert_eq!(finish, vec!["content_filter"]);
    let said: String = cs.iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect();
    assert!(said.contains("declined"), "{said}");
}

#[test]
fn a_refusal_after_some_words_keeps_the_words_and_ends_with_a_sentence() {
    let mut p = start(10, 0, 0);
    p.extend(text_block(0, "Sure, first I will").into_iter().flatten());
    p.extend(end("refusal", 4).into_iter().flatten());
    let stand = StandIn::saying(vec![Say::Events(vec![p]), json_answer(json!([{"type": "text", "text": "Sure, first I will"}]), "refusal")]);
    let out = text_of(call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("go")]})));
    let said: String = chunks(&out).iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect();
    assert!(said.starts_with("Sure, first I will") && said.contains("declined"), "{said}");
    let whole: Value = serde_json::from_str(&text_of(call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [user("go")]})))).unwrap();
    let said = whole["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(said.starts_with("Sure, first I will") && said.contains("declined"), "{said}");
}

fn tool_step() -> Say {
    let mut p = start(10, 0, 0);
    p.extend(thinking_block(0, "I should read it", "SIG-A").into_iter().flatten());
    p.extend(tool_block(1, "toolu_a", "read", &["{}"]).into_iter().flatten());
    p.extend(end("tool_use", 4).into_iter().flatten());
    Say::Events(vec![p])
}

fn steps(stand: &StandIn, kept: &Kept, refused: &Refused) -> Vec<String> {
    let c = ctx_sharing(kept, refused);
    let first = text_of(ask(stand, &c, json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("q")]})));
    let second = text_of(ask(stand, &c, json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("q"),
        {"role": "assistant", "content": null, "tool_calls": [{"id": "toolu_a", "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "toolu_a", "content": "r"}]})));
    vec![first, second]
}

#[test]
fn an_account_that_refuses_the_binding_controls_gets_the_call_once_more_without_them_and_is_not_asked_again() {
    let stand = StandIn::strict_without_binding(vec![tool_step(), json_answer(json!([{"type": "text", "text": "done"}]), "end_turn")]);
    let (kept, refused) = (Kept::default(), Refused::default());
    let c = ctx_sharing(&kept, &refused);
    let first = ask(&stand, &c, json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("q")]}));
    assert_eq!(first.status, 200, "the person sees no error");
    let _ = text_of(first);
    let second = ask(&stand, &c, json!({"model": "claude-sonnet-5-6", "messages": [user("q"),
        {"role": "assistant", "content": null, "tool_calls": [{"id": "toolu_a", "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "toolu_a", "content": "r"}]}));
    assert_eq!(second.status, 200);
    assert!(text_of(second).contains("done"));
    assert_eq!(*stand.statuses.lock().unwrap(), vec![400, 200, 200], "one refusal, then the account is remembered: no second try for the next call");
    let sent = stand.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0].header("anthropic-beta"), Some(super::binding::BETA));
    assert!(sent[0].body["thinking"].get("block_binding").is_some());
    for s in &sent[1..] {
        assert!(s.header("anthropic-beta").is_none(), "no header once refused");
        assert!(s.body["thinking"].get("block_binding").is_none());
        assert_eq!(s.body["thinking"]["type"], "adaptive", "it still thinks");
    }
    assert!(!sent[2].text.contains("\"type\":\"thinking\""), "without the kept blocks: {}", sent[2].text);
    assert!(!sent[1].text.contains(super::stand_in::KEY) && !sent[2].text.contains(super::stand_in::KEY));
}

#[test]
fn the_memory_of_a_refusal_is_for_that_account_alone() {
    let stand = StandIn::strict_without_binding(vec![tool_step()]);
    let (kept, refused) = (Kept::default(), Refused::default());
    let _ = steps_first(&stand, &kept, &refused);
    assert!(refused.has(super::binding::account(BASE, Some(KEY))));
    assert!(!refused.has(super::binding::account(BASE, Some("another-key"))));
}

fn steps_first(stand: &StandIn, kept: &Kept, refused: &Refused) -> String {
    let c = ctx_sharing(kept, refused);
    text_of(ask(stand, &c, json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [user("q")]})))
}

#[test]
fn what_the_api_left_out_of_a_whole_answer_is_counted() {
    let stand = StandIn::strict(vec![json_answer(json!([{"type": "thinking", "thinking": "hm", "signature": "SIG-J"}, {"type": "tool_use", "id": "toolu_j", "name": "read", "input": {}}]), "tool_use"), json_answer(json!([{"type": "text", "text": "fine"}]), "end_turn")]);
    let (kept, refused) = (Kept::default(), Refused::default());
    let c = ctx_sharing(&kept, &refused);
    let _ = text_of(ask(&stand, &c, json!({"model": "claude-sonnet-5-6", "messages": [{"role": "system", "content": "one"}, user("q")]})));
    let again = |system: &str| json!({"model": "claude-sonnet-5-6", "messages": [{"role": "system", "content": system}, user("q"),
        {"role": "assistant", "content": null, "tool_calls": [{"id": "toolu_j", "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "toolu_j", "content": "r"}]});
    let reply = ask(&stand, &c, again("two"));
    assert_eq!(reply.status, 200);
    assert_eq!(c.drops.load(Ordering::Relaxed), 1, "the system text changed, so the kept block was left out");
    let _ = text_of(reply);
}

#[test]
fn nothing_of_the_content_or_the_key_is_in_what_the_api_is_told_besides_the_header() {
    let stand = StandIn::strict_without_binding(vec![tool_step()]);
    let _ = steps_first(&stand, &Kept::default(), &Refused::default());
    for s in stand.sent().iter() {
        assert!(!s.text.contains(KEY));
        assert!(s.headers.iter().filter(|(_, v)| v.contains(KEY)).all(|(k, _)| k.eq_ignore_ascii_case("x-api-key")));
    }
}

#[test]
fn the_stand_in_refuses_as_the_real_api_does() {
    let stand = StandIn::strict(vec![json_answer(json!([{"type": "text", "text": "ok"}]), "end_turn"), json_answer(json!([{"type": "text", "text": "ok"}]), "end_turn")]);
    let post = |body: Value, beta: bool| {
        let headers: Vec<(&str, String)> = if beta { vec![("anthropic-beta", super::binding::BETA.to_string())] } else { vec![] };
        let raw = super::Wire::post(&stand, "https://x/v1/messages", &headers, body.to_string().as_bytes()).unwrap();
        raw.status
    };
    let m = |extra: Value| {
        let mut b = json!({"model": "claude-sonnet-5-6", "max_tokens": 100, "messages": [{"role": "user", "content": "q"}]});
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    assert_eq!(post(m(json!({})), false), 200);
    for k in ["temperature", "top_p", "top_k"] {
        assert_eq!(post(m(json!({ k: 1 })), false), 400, "{k}");
    }
    assert_eq!(post(m(json!({"messages": [{"role": "user", "content": "q"}, {"role": "assistant", "content": "a"}]})), false), 400, "ends with the assistant");
    let call_msg = json!({"role": "assistant", "content": [{"type": "tool_use", "id": "bad.id", "name": "f", "input": {}}]});
    let result = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "bad.id", "content": "r"}]});
    assert_eq!(post(m(json!({"messages": [{"role": "user", "content": "q"}, call_msg, result]})), false), 400, "a tool id outside the letters, digits, _ and -");
    let lone = json!({"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "f", "input": {}}]});
    assert_eq!(post(m(json!({"messages": [{"role": "user", "content": "q"}, lone, {"role": "user", "content": "go"}]})), false), 400, "a call without its result");
    let orphan = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t9", "content": "r"}]});
    assert_eq!(post(m(json!({"messages": [{"role": "user", "content": "q"}, {"role": "assistant", "content": "a"}, orphan]})), false), 400, "a result without its call");
    assert_eq!(post(m(json!({"tool_choice": {"type": "any"}, "tools": [{"name": "f", "input_schema": {"type": "object"}}]})), false), 400, "a forced tool with thinking on, for Sonnet 5.6");
    assert_eq!(post(m(json!({"thinking": {"type": "adaptive", "block_binding": {"prefix_mismatch_behavior": "drop_block"}}})), false), 400, "the field needs the beta header");
    assert_eq!(post(m(json!({"thinking": {"type": "adaptive", "block_binding": {"prefix_mismatch_behavior": "drop_block"}}})), true), 200);
}
