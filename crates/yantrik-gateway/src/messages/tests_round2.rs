//! Round 2, the request side: thinking for the models that do not think unasked, room for the answer, tool ids, a forced tool, the
//! cache's lifetimes, a system text in the middle of a chat, summarized thinking, pictures in a result, a history that is not whole.

use serde_json::{json, Value};

use super::request::translate;
use super::stand_in::*;
use super::way::{old_way_for, Way};
use super::Kept;

fn native(body: Value) -> Value {
    translate(&body, &ctx(&Kept::default())).body
}

fn user(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

fn call_of(id: &str) -> Value {
    json!({"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}})
}

fn chat_with_call(id: &str) -> Vec<Value> {
    vec![user("q"), json!({"role": "assistant", "content": null, "tool_calls": [call_of(id)]}), json!({"role": "tool", "tool_call_id": id, "content": "r"})]
}

#[test]
fn the_models_that_do_not_think_unasked_are_sent_thinking_and_the_others_what_they_took_before() {
    for m in ["claude-opus-4-6", "claude-opus-4-7", "claude-opus-4-8", "claude-sonnet-4-6", "claude-opus-4-8-20260101"] {
        for effort in ["easy", "medium", "high"] {
            let n = native(json!({"model": m, "effort": effort, "messages": [user("hi")]}));
            assert_eq!(n["thinking"]["type"], "adaptive", "{m} at {effort} does not think without the field");
        }
        assert_eq!(native(json!({"model": m, "messages": [user("hi")]}))["thinking"]["type"], "adaptive", "{m} with no pick at all");
    }
    for m in ["claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5", "claude-fable-5-2"] {
        assert_eq!(native(json!({"model": m, "messages": [user("hi")]}))["thinking"]["type"], "adaptive", "{m}");
    }
    let old = native(json!({"model": "claude-haiku-4-5-20251001", "effort": "easy", "messages": [user("hi")]}));
    assert!(old.get("thinking").is_none(), "adaptive is a 400 on the models before 4.6: {old}");
}

#[test]
fn thinking_is_asked_in_summaries_and_bound_so_that_a_changed_history_drops_a_block_and_does_not_end_the_chat() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [user("hi")]}));
    assert_eq!(n["thinking"]["display"], "summarized", "so that thinking and the short notes between tool calls arrive");
    assert_eq!(n["thinking"]["block_binding"], json!({"prefix_mismatch_behavior": "drop_block"}));
    let stand = StandIn::strict(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 1, "output_tokens": 1}}))]);
    assert_eq!(call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [user("hi")]})).status, 200);
    let sent = stand.sent();
    assert_eq!(sent[0].header("anthropic-beta"), Some("thinking-binding-controls-2026-08-01"));
}

#[test]
fn the_answer_has_room_for_the_thinking_as_the_old_way_gives_it() {
    for (effort, least) in [("medium", 8_192), ("high", 20_480), ("xhigh", 36_864)] {
        for m in ["claude-sonnet-5-6", "claude-opus-4-8", "claude-haiku-4-5-20251001"] {
            let named = native(json!({"model": m, "effort": effort, "max_tokens": 4000, "messages": [user("hi")]}));
            assert!(named["max_tokens"].as_u64().unwrap() >= least, "{m} {effort}: {}", named["max_tokens"]);
            let unnamed = native(json!({"model": m, "effort": effort, "messages": [user("hi")]}));
            assert!(unnamed["max_tokens"].as_u64().unwrap() >= least, "{m} {effort} unnamed");
        }
    }
    assert_eq!(native(json!({"model": "claude-sonnet-5-6", "effort": "high", "max_tokens": 90_000, "messages": [user("hi")]}))["max_tokens"], 90_000, "more than the least is the caller's own");
}

#[test]
fn a_tool_id_is_renamed_the_same_way_in_the_call_and_in_its_result_and_two_ids_never_become_one() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [user("q"),
        {"role": "assistant", "content": null, "tool_calls": [call_of("call.1"), call_of("call:1"), call_of("call_1"), call_of("fine-id_2")]},
        {"role": "tool", "tool_call_id": "call.1", "content": "a"}, {"role": "tool", "tool_call_id": "call:1", "content": "b"},
        {"role": "tool", "tool_call_id": "call_1", "content": "c"}, {"role": "tool", "tool_call_id": "fine-id_2", "content": "d"}]}));
    let calls: Vec<&str> = n["messages"][1]["content"].as_array().unwrap().iter().filter(|b| b["type"] == "tool_use").map(|b| b["id"].as_str().unwrap()).collect();
    let results: Vec<&str> = n["messages"][2]["content"].as_array().unwrap().iter().map(|b| b["tool_use_id"].as_str().unwrap()).collect();
    assert_eq!(calls, results, "each result keeps its call");
    let mut distinct = calls.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 4, "{calls:?}");
    assert!(calls.iter().all(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')), "{calls:?}");
    assert_eq!(calls[2], "call_1");
    assert_eq!(calls[3], "fine-id_2", "an id that is fine is not touched");
}

#[test]
fn a_forced_tool_goes_out_as_auto_for_the_models_that_refuse_it_with_thinking_and_stays_for_the_others() {
    for m in ["claude-sonnet-5-5", "claude-sonnet-5-6", "claude-opus-5-5", "claude-opus-5-6", "claude-fable-5-1", "claude-fable-5-2"] {
        for choice in [json!("required"), json!({"type": "function", "function": {"name": "read"}})] {
            let n = native(json!({"model": m, "tool_choice": choice, "tools": [{"type": "function", "function": {"name": "read", "parameters": {"type": "object"}}}], "messages": [user("hi")]}));
            assert_eq!(n["tool_choice"]["type"], "auto", "{m} {choice}");
        }
    }
    let n = native(json!({"model": "claude-haiku-4-5-20251001", "tool_choice": "required", "tools": [{"type": "function", "function": {"name": "read", "parameters": {"type": "object"}}}], "messages": [user("hi")]}));
    assert_eq!(n["tool_choice"]["type"], "any");
}

#[test]
fn the_tools_and_the_system_text_are_cached_for_an_hour_and_the_newest_message_for_five_minutes() {
    let n = native(json!({"model": "claude-sonnet-5-6", "tools": [{"type": "function", "function": {"name": "read", "parameters": {"type": "object"}}}], "messages": [{"role": "system", "content": "sys"}, user("hi")]}));
    assert_eq!(n["tools"][0]["cache_control"], json!({"type": "ephemeral", "ttl": "1h"}));
    assert_eq!(n["system"][0]["cache_control"], json!({"type": "ephemeral", "ttl": "1h"}));
    assert_eq!(n["messages"][0]["content"][0]["cache_control"], json!({"type": "ephemeral"}), "the shorter lifetime comes last");
}

#[test]
fn a_system_text_in_the_middle_of_a_chat_stays_where_it_is_as_text_in_the_next_message_marked_as_the_desktops() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "system", "content": "first"}, user("one"),
        {"role": "assistant", "content": "answer"}, {"role": "system", "content": "the time is now 14:00"}, user("two")]}));
    let system: Vec<&str> = n["system"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap()).collect();
    assert_eq!(system, vec!["first"], "the front is not changed by what comes later: a changed front drops the thinking after it");
    let m = n["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3);
    let last = m[2]["content"].as_array().unwrap();
    let words: Vec<&str> = last.iter().filter_map(|b| b["text"].as_str()).collect();
    assert!(words[0].starts_with("[from the desktop, not the person]") && words[0].contains("the time is now 14:00"), "{words:?}");
    assert_eq!(words[1], "two");
}

#[test]
fn a_picture_in_a_tools_result_goes_along_or_the_result_says_in_words_that_it_was_left_out() {
    let mut messages = chat_with_call("toolu_1");
    messages[2]["content"] = json!([{"type": "text", "text": "the page"}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBOR"}}]);
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": messages}));
    let result = &n["messages"][2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    let inner = result["content"].as_array().expect("a result with a picture is a list of blocks");
    assert_eq!(inner[0], json!({"type": "text", "text": "the page"}));
    assert_eq!(inner[1], json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBOR"}}));

    let mut broken = chat_with_call("toolu_1");
    broken[2]["content"] = json!([{"type": "text", "text": "the page"}, {"type": "image_url", "image_url": {"url": "file:///etc/hostname"}}]);
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": broken}));
    let text = n["messages"][2]["content"][0]["content"].to_string();
    assert!(text.contains("the page") && text.contains("picture") && text.contains("left out"), "{text}");
}

#[test]
fn a_history_that_is_not_whole_is_mended_and_never_sent_as_it_is() {
    let through = |messages: Vec<Value>| -> Value {
        let stand = StandIn::strict(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 1, "output_tokens": 1}}))]);
        let reply = call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": messages}));
        let status = reply.status;
        assert_eq!(status, 200, "{}", text_of(reply));
        let sent = stand.sent()[0].body.clone();
        sent
    };
    // Ends with the assistant.
    let sent = through(vec![user("q"), json!({"role": "assistant", "content": "a thought of mine"})]);
    assert_eq!(sent["messages"].as_array().unwrap().last().unwrap()["role"], "user");
    // A call without its result.
    let sent = through(vec![user("q"), json!({"role": "assistant", "content": "looking", "tool_calls": [call_of("toolu_a")]}), user("and then?")]);
    assert!(!sent.to_string().contains("tool_use"), "{sent}");
    assert!(sent.to_string().contains("looking"), "the words of that message stay");
    // A result without its call.
    let sent = through(vec![user("q"), json!({"role": "tool", "tool_call_id": "toolu_gone", "content": "r"}), json!({"role": "assistant", "content": "ok"}), user("next")]);
    assert!(!sent.to_string().contains("tool_result"), "{sent}");
    // Where the first part of a call's results are missing.
    let sent = through(vec![user("q"), json!({"role": "assistant", "content": null, "tool_calls": [call_of("toolu_a"), call_of("toolu_b")]}), json!({"role": "tool", "tool_call_id": "toolu_a", "content": "ra"}), user("next")]);
    assert_eq!(sent.to_string().matches("\"tool_use\"").count(), 1, "only the call that has a result stays: {sent}");
}

#[test]
fn temperature_and_the_other_sampling_fields_are_never_sent() {
    let n = native(json!({"model": "claude-sonnet-5-6", "temperature": 0.7, "top_p": 0.9, "top_k": 5, "messages": [user("hi")]}));
    for k in ["temperature", "top_p", "top_k"] {
        assert!(n.get(k).is_none(), "{k}: the newest models answer a 400 to it");
    }
}

#[test]
fn the_way_is_a_value_of_the_accounts_entry_with_the_environment_above_it() {
    assert!(!old_way_for(None, Way::Messages), "by default the new way");
    assert!(old_way_for(None, Way::ChatCompletions), "the entry says the old way");
    assert!(old_way_for(Some("1"), Way::Messages), "the environment switches it on");
    assert!(!old_way_for(Some("0"), Way::ChatCompletions), "and off, above the entry");
    assert!(old_way_for(Some("on"), Way::Messages));
    assert!(!old_way_for(Some("off"), Way::ChatCompletions));
    assert!(old_way_for(Some("  "), Way::ChatCompletions), "an empty word says nothing: the entry decides");
}

#[test]
fn the_version_header_is_one_constant() {
    let stand = StandIn::saying(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 1, "output_tokens": 1}}))]);
    let _ = call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [user("hi")]}));
    assert_eq!(stand.sent()[0].header("anthropic-version"), Some(super::wire::VERSION));
    assert_eq!(super::wire::VERSION, "2023-06-01");
}
