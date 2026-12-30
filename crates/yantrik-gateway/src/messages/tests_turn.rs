//! A whole turn through the stand-in, as the shared loop makes it: each step is the one before and something at the end.

use serde_json::{json, Value};

use super::stand_in::*;
use super::Kept;

fn strip(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| *k != "cache_control").map(|(k, v)| (k.clone(), strip(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(strip).collect()),
        other => other.clone(),
    }
}

fn points(v: &Value) -> usize {
    match v {
        Value::Object(m) => m.contains_key("cache_control") as usize + m.values().map(points).sum::<usize>(),
        Value::Array(a) => a.iter().map(points).sum(),
        _ => 0,
    }
}

fn tools() -> Value {
    json!([{"type": "function", "function": {"name": "read", "description": "read a file", "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}},
           {"type": "function", "function": {"name": "search", "description": "search", "parameters": {"type": "object"}}}])
}

fn step_answer(step: u64) -> Say {
    let mut p = start(40 + step, if step == 0 { 0 } else { 900 }, if step == 0 { 900 } else { 30 });
    if step < 4 {
        p.extend(thinking_block(0, &format!("thought {step}"), &format!("SIG{step}")).into_iter().flatten());
        p.extend(tool_block(1, &format!("toolu_{step}a"), "read", &["{\"path\":\"a", &format!("{step}\"}}")]).into_iter().flatten());
        p.extend(tool_block(2, &format!("toolu_{step}b"), "search", &["{}"]).into_iter().flatten());
        p.extend(end("tool_use", 20).into_iter().flatten());
    } else {
        p.extend(text_block(0, "Done.").into_iter().flatten());
        p.extend(end("end_turn", 3).into_iter().flatten());
    }
    Say::Events(vec![p])
}

/// The five requests of a turn as the loop makes them: what the model said is appended as an assistant message, then the tools' results.
fn run_turn(kept: &Kept, stand: &StandIn) -> Vec<Value> {
    let mut messages = vec![json!({"role": "system", "content": "You are a mind."}), json!({"role": "user", "content": "Find the thing."})];
    for step in 0..5u64 {
        let body = json!({"model": "claude-sonnet-5-6", "stream": true, "effort": "medium", "max_tokens": 4000, "tools": tools(), "messages": messages});
        let out = text_of(call(stand, kept, body));
        let cs = chunks(&out);
        let calls: Vec<&Value> = cs.iter().flat_map(|c| c["choices"][0]["delta"]["tool_calls"].as_array().into_iter().flatten()).filter(|c| c["id"].is_string()).collect();
        if calls.is_empty() {
            break;
        }
        let ids: Vec<String> = calls.iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        let args = |i: usize| -> String { cs.iter().flat_map(|c| c["choices"][0]["delta"]["tool_calls"].as_array().into_iter().flatten()).filter(|c| c["index"] == i).filter_map(|c| c["function"]["arguments"].as_str()).collect() };
        messages.push(json!({"role": "assistant", "content": null, "tool_calls": ids.iter().enumerate().map(|(i, id)| json!({"id": id, "type": "function", "function": {"name": calls[i]["function"]["name"], "arguments": args(i)}})).collect::<Vec<_>>()}));
        for id in &ids {
            messages.push(json!({"role": "tool", "tool_call_id": id, "content": format!("result of {id} at step {step}")}));
        }
    }
    stand.sent().iter().map(|s| s.body.clone()).collect()
}

#[test]
fn the_five_requests_of_a_turn_are_each_the_one_before_and_something_at_the_end() {
    let (kept, stand) = (Kept::default(), StandIn::saying((0..5).map(step_answer).collect()));
    let reqs = run_turn(&kept, &stand);
    assert_eq!(reqs.len(), 5);
    for (i, r) in reqs.iter().enumerate() {
        assert!(points(r) <= 4, "step {i}: {} cache points", points(r));
        assert!(points(r) >= 3, "step {i}");
        let last = r["messages"].as_array().unwrap().last().unwrap();
        assert!(last["content"].as_array().unwrap().last().unwrap().get("cache_control").is_some(), "step {i}: the newest message carries a point, so that the next step reads all before it");
        if i == 0 {
            continue;
        }
        let before = &reqs[i - 1];
        for field in ["model", "max_tokens", "tools", "system", "output_config", "stream", "tool_choice", "thinking"] {
            assert_eq!(strip(&r[field]), strip(&before[field]), "step {i}: {field} changed between two steps of a turn");
        }
        assert_eq!(r["tools"][1]["cache_control"], json!({"type": "ephemeral", "ttl": "1h"}));
        let (now, then) = (strip(&r["messages"]), strip(&before["messages"]));
        let (now, then) = (now.as_array().unwrap(), then.as_array().unwrap());
        assert!(now.len() > then.len(), "step {i}");
        assert_eq!(&now[..then.len()], then, "step {i}: what the step before sent is the beginning of this one");
    }
}

#[test]
fn the_thinking_of_each_tool_step_goes_back_unchanged_with_its_signature_first_in_its_assistant_message() {
    let (kept, stand) = (Kept::default(), StandIn::saying((0..5).map(step_answer).collect()));
    let reqs = run_turn(&kept, &stand);
    let last = &reqs[4]["messages"];
    let assistants: Vec<&Value> = last.as_array().unwrap().iter().filter(|m| m["role"] == "assistant").collect();
    assert_eq!(assistants.len(), 4);
    for (step, a) in assistants.iter().enumerate() {
        let c = a["content"].as_array().unwrap();
        assert_eq!(strip(&c[0]), json!({"type": "thinking", "thinking": format!("thought {step}"), "signature": format!("SIG{step}")}));
        assert_eq!(c[1]["type"], "tool_use");
        assert_eq!(c[1]["id"], format!("toolu_{step}a"));
        assert_eq!(c[2]["id"], format!("toolu_{step}b"));
    }
}

#[test]
fn the_two_results_of_a_step_are_one_user_message() {
    let (kept, stand) = (Kept::default(), StandIn::saying((0..5).map(step_answer).collect()));
    let reqs = run_turn(&kept, &stand);
    let users_with_results: Vec<_> = reqs[4]["messages"].as_array().unwrap().iter().filter(|m| m["content"][0]["type"] == "tool_result").collect();
    assert_eq!(users_with_results.len(), 4);
    assert!(users_with_results.iter().all(|m| m["content"].as_array().unwrap().len() == 2));
}

#[test]
fn thinking_lost_by_a_restart_goes_on_without_it_and_the_person_sees_no_error() {
    let (kept, stand) = (Kept::default(), StandIn::saying(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "claude-sonnet-5-6", "stop_reason": "end_turn", "content": [{"type": "text", "text": "fine"}], "usage": {"input_tokens": 5, "output_tokens": 1}}))]));
    let reply = call(&stand, &kept, json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "q"},
        {"role": "assistant", "tool_calls": [{"id": "toolu_lost", "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "toolu_lost", "content": "r"}]}));
    assert_eq!(reply.status, 200);
    let sent = stand.sent();
    let a = &sent[0].body["messages"][1]["content"];
    assert_eq!(a.as_array().unwrap().len(), 1);
    assert_eq!(a[0]["type"], "tool_use");
    assert!(!sent[0].text.contains("\"type\":\"thinking\""), "no thinking block is made up");
}

#[test]
fn thinking_kept_for_one_grant_is_not_given_to_another() {
    let kept = Kept::default();
    kept.put("pi", &["toolu_x".to_string()], vec![json!({"type": "thinking", "thinking": "mine", "signature": "S"})]);
    let ask = |grant: &'static str| {
        let ctx = super::Ctx { old_way: false, kept: &kept, grant, refused: super::binding::shared_refused_for_tests(), drops: Default::default(), beat: super::stream::BEAT_GAP };
        super::request::translate(&json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "q"},
            {"role": "assistant", "tool_calls": [{"id": "toolu_x", "type": "function", "function": {"name": "f", "arguments": "{}"}}]}, {"role": "tool", "tool_call_id": "toolu_x", "content": "r"}]}), &ctx).body
    };
    assert_eq!(ask("pi")["messages"][1]["content"][0]["type"], "thinking");
    assert_eq!(ask("other")["messages"][1]["content"][0]["type"], "tool_use");
}

#[test]
fn what_is_kept_is_bounded_in_entries_and_in_bytes_and_the_oldest_goes_first() {
    let kept = Kept::default();
    for i in 0..5000 {
        kept.put("pi", &[format!("toolu_{i}")], vec![json!({"type": "thinking", "thinking": "x", "signature": "s"})]);
    }
    assert!(kept.len() <= 1024, "{}", kept.len());
    assert!(kept.get("pi", "toolu_4999").is_some());
    assert!(kept.get("pi", "toolu_0").is_none());
    let big = "y".repeat(2 * 1024 * 1024);
    for i in 0..40 {
        kept.put("pi", &[format!("big_{i}")], vec![json!({"type": "thinking", "thinking": big, "signature": "s"})]);
    }
    assert!(kept.get("pi", "big_39").is_some());
    assert!(kept.get("pi", "big_0").is_none(), "bytes are bounded too");
}

#[test]
fn an_image_goes_through_a_whole_call_as_an_image_block() {
    let stand = StandIn::saying(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "a cat"}], "usage": {"input_tokens": 5, "output_tokens": 1}}))]);
    let reply = call(&stand, &Kept::default(), json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": [{"type": "text", "text": "what"}, {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/4AAQ"}}]}]}));
    assert_eq!(reply.status, 200);
    assert_eq!(stand.sent()[0].body["messages"][0]["content"][1]["source"], json!({"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}));
}
