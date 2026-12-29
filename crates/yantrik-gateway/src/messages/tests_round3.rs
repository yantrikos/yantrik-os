//! Round 3, the request side: thinking left out where it is not wanted or has no room (5), a forced tool (6), a tool id used twice (7),
//! a late system text that stays in one place (4), and the stand-in's own strictness (8).

use serde_json::{json, Value};

use super::request::translate;
use super::stand_in::*;
use super::strict::{thinking_types, Rules};
use super::Kept;

fn built(body: Value) -> super::request::Built {
    translate(&body, &ctx(&Kept::default()))
}

fn native(body: Value) -> Value {
    built(body).body
}

fn user(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

fn read_tool() -> Value {
    json!([{"type": "function", "function": {"name": "read", "parameters": {"type": "object"}}}])
}

fn call_of(id: &str) -> Value {
    json!({"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}})
}

#[test]
fn opus_4_6_to_4_8_and_sonnet_4_6_think_again_adaptive_and_bound_except_for_easy_or_a_small_room() {
    for m in ["claude-opus-4-6", "claude-opus-4-7", "claude-opus-4-8", "claude-sonnet-4-6", "claude-opus-4-8-20260101"] {
        for effort in [None, Some("medium"), Some("high")] {
            let mut body = json!({"model": m, "messages": [user("hi")]});
            if let Some(e) = effort {
                body["effort"] = json!(e);
            }
            let b = built(body);
            assert_eq!(b.body["thinking"]["type"], "adaptive", "{m} at {effort:?}: {}", b.body);
            assert_eq!(b.body["thinking"]["display"], "summarized", "{m}");
            assert_eq!(b.body["thinking"]["block_binding"]["prefix_mismatch_behavior"], "drop_block", "{m}: bound like the others");
            assert!(b.bound, "{m}");
        }
        let easy = built(json!({"model": m, "effort": "easy", "messages": [user("hi")]}));
        assert!(easy.body.get("thinking").is_none() && !easy.bound, "{m} at easy: {}", easy.body);
        let small = built(json!({"model": m, "effort": "high", "max_tokens": 1023, "messages": [user("hi")]}));
        assert!(small.body.get("thinking").is_none() && !small.bound, "{m} with 1023 tokens: {}", small.body);
        assert_eq!(small.body["max_tokens"], 1023);
    }
}

#[test]
fn a_call_with_less_than_1024_tokens_of_room_gets_no_thinking_where_the_model_allows_it_off() {
    for m in ["claude-haiku-4-5-20251001", "claude-opus-4-5-20251101"] {
        let n = native(json!({"model": m, "effort": "medium", "max_tokens": 200, "messages": [user("hi")]}));
        assert!(n.get("thinking").is_none(), "{m}: {}", n["thinking"]);
        assert_eq!(n["max_tokens"], 200, "{m}: the caller's room is the caller's");
    }
    // Where the field left out means adaptive thinking, off is said, and the picked effort goes along (up to high).
    for m in ["claude-haiku-5-5", "claude-opus-5", "claude-sonnet-5"] {
        for room in [16, 512, 1023] {
            for (pick, word) in [("easy", "low"), ("medium", "medium"), ("high", "high"), ("xhigh", "high")] {
                let n = native(json!({"model": m, "effort": pick, "max_tokens": room, "messages": [user("hi")]}));
                assert_eq!(n["thinking"], json!({"type": "disabled"}), "{m} with {room} tokens");
                assert_eq!(n["max_tokens"], room, "{m}");
                assert_eq!(n["output_config"], json!({"effort": word}), "{m} picked {pick}: {n}");
            }
            let none = native(json!({"model": m, "max_tokens": room, "messages": [user("hi")]}));
            assert!(none.get("output_config").is_none(), "{m}: the default only without a pick: {none}");
        }
    }
    // Room enough: unchanged.
    let n = native(json!({"model": "claude-haiku-4-5-20251001", "effort": "medium", "max_tokens": 4000, "messages": [user("hi")]}));
    assert_eq!(n["thinking"]["type"], "enabled");
}

#[test]
fn a_model_that_cannot_stop_thinking_gets_effort_low_and_1024_more_room_when_the_room_is_small() {
    for m in ["claude-sonnet-5-5", "claude-sonnet-5-6", "claude-opus-5-5", "claude-opus-5-6", "claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-1", "claude-mythos-5-2"] {
        for room in [16u64, 512, 1023] {
            for pick in [Some("high"), Some("xhigh"), None] {
                let mut body = json!({"model": m, "max_tokens": room, "messages": [user("hi")]});
                if let Some(p) = pick {
                    body["effort"] = json!(p);
                }
                let n = native(body);
                assert_eq!(n["thinking"]["type"], "adaptive", "{m}");
                assert_eq!(n["output_config"], json!({"effort": "low"}), "{m} {room} {pick:?}: {n}");
                assert_eq!(n["max_tokens"], room + 1024, "{m} {room}: thinking counts in the room");
            }
        }
        let roomy = native(json!({"model": m, "effort": "high", "max_tokens": 1024, "messages": [user("hi")]}));
        assert_eq!(roomy["output_config"], json!({"effort": "high"}), "{m}: 1,024 is room enough");
    }
}

#[test]
fn what_the_translation_sends_the_stand_in_takes_for_every_model_and_room() {
    let rules = Rules::default();
    for m in ["claude-haiku-5-5", "claude-opus-5", "claude-sonnet-5", "claude-sonnet-5-6", "claude-opus-5-6", "claude-fable-5-2", "claude-mythos-5-2", "claude-opus-4-8", "claude-sonnet-4-6", "claude-haiku-4-5-20251001", "claude-opus-4-5-20251101"] {
        for room in [16u64, 512, 1500, 4000, 40_000] {
            for effort in ["easy", "medium", "high"] {
                let b = built(json!({"model": m, "effort": effort, "max_tokens": room, "messages": [user("hi")]}));
                let heads: Vec<(String, String)> = if b.bound { vec![("anthropic-beta".into(), super::binding::BETA.into())] } else { vec![] };
                if let Err((_, e)) = rules.judge(&heads, &b.body) {
                    panic!("{m} {effort} {room}: {} for {}", e["error"]["message"], b.body);
                }
            }
        }
    }
}

#[test]
fn a_forced_tool_goes_out_as_auto_for_mythos_and_for_the_budget_models_while_they_think() {
    for m in ["claude-mythos-5-1", "claude-mythos-5-2"] {
        for choice in [json!("required"), json!({"type": "function", "function": {"name": "read"}})] {
            let n = native(json!({"model": m, "tool_choice": choice, "tools": read_tool(), "messages": [user("hi")]}));
            assert_eq!(n["tool_choice"]["type"], "auto", "{m} {choice}");
        }
    }
    for m in ["claude-haiku-4-5-20251001", "claude-opus-4-5-20251101"] {
        let thinking = native(json!({"model": m, "effort": "medium", "tool_choice": "required", "tools": read_tool(), "messages": [user("hi")]}));
        assert_eq!(thinking["thinking"]["type"], "enabled");
        assert_eq!(thinking["tool_choice"]["type"], "auto", "{m} thinks: a forced tool is a 400");
        let quiet = native(json!({"model": m, "effort": "easy", "tool_choice": "required", "tools": read_tool(), "messages": [user("hi")]}));
        assert_eq!(quiet["tool_choice"]["type"], "any", "{m} does not think at easy: the choice stays");
        let small = native(json!({"model": m, "effort": "high", "max_tokens": 300, "tool_choice": "required", "tools": read_tool(), "messages": [user("hi")]}));
        assert_eq!(small["tool_choice"]["type"], "any", "{m} has no room to think: the choice stays");
    }
}

#[test]
fn the_same_tool_id_twice_gives_the_second_call_and_its_result_a_new_one_alike() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [user("q"),
        {"role": "assistant", "content": null, "tool_calls": [call_of("call_0")]}, {"role": "tool", "tool_call_id": "call_0", "content": "first"},
        {"role": "assistant", "content": null, "tool_calls": [call_of("call_0")]}, {"role": "tool", "tool_call_id": "call_0", "content": "second"},
        {"role": "assistant", "content": null, "tool_calls": [call_of("call_0"), call_of("call_0")]},
        {"role": "tool", "tool_call_id": "call_0", "content": "third a"}, {"role": "tool", "tool_call_id": "call_0", "content": "third b"}]}));
    let m = n["messages"].as_array().unwrap();
    let ids = |i: usize, kind: &str, key: &str| -> Vec<String> { m[i]["content"].as_array().unwrap().iter().filter(|b| b["type"] == kind).map(|b| b[key].as_str().unwrap().to_string()).collect() };
    let (c1, r1) = (ids(1, "tool_use", "id"), ids(2, "tool_result", "tool_use_id"));
    let (c2, r2) = (ids(3, "tool_use", "id"), ids(4, "tool_result", "tool_use_id"));
    let (c3, r3) = (ids(5, "tool_use", "id"), ids(6, "tool_result", "tool_use_id"));
    assert_eq!(c1, vec!["call_0"], "the first stays as it is");
    assert_eq!(c1, r1);
    assert_eq!(c2, r2, "call and result renamed alike");
    assert_ne!(c2[0], "call_0");
    assert_eq!(c3, r3, "two in one message: each result goes with its call, in order");
    let all: Vec<&String> = c1.iter().chain(&c2).chain(&c3).collect();
    let mut sorted = all.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), all.len(), "no id is used twice: {all:?}");
    let text = |i: usize| m[i]["content"].as_array().unwrap().iter().map(|b| b["content"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
    assert_eq!(text(6), vec!["third a", "third b"], "the results keep their order");
    // The stand-in, which refuses a repeated id, takes it.
    let stand = StandIn::strict(vec![Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 1, "output_tokens": 1}}))]);
    assert_eq!(stand_in_status(&stand, &n), 200);
}

fn stand_in_status(stand: &StandIn, body: &Value) -> u16 {
    stand.post_for_tests(body)
}

fn placement(n: &Value, needle: &str) -> Vec<(usize, usize)> {
    let mut at = Vec::new();
    for (i, m) in n["messages"].as_array().unwrap().iter().enumerate() {
        for (j, b) in m["content"].as_array().unwrap().iter().enumerate() {
            if b["text"].as_str().is_some_and(|t| t.contains(needle)) {
                at.push((i, j));
            }
        }
    }
    at
}

fn without_late(n: &Value) -> Value {
    json!(n["messages"].as_array().unwrap().iter().map(|m| json!({"role": m["role"], "content": m["content"].as_array().unwrap().iter().filter(|b| !b["text"].as_str().is_some_and(|t| t.contains("LATE"))).map(|b| { let mut b = b.clone(); b.as_object_mut().unwrap().remove("cache_control"); b }).collect::<Vec<_>>()})).collect::<Vec<_>>())
}

#[test]
fn a_late_system_text_stays_in_one_place_over_four_steps_and_nothing_is_dropped() {
    // Told after the person's first message and before the model's first call.
    let mut chat = vec![json!({"role": "system", "content": "front"}), user("q"), json!({"role": "system", "content": "LATE one"})];
    let mut seen: Vec<Value> = Vec::new();
    for step in 0..4 {
        chat.push(json!({"role": "assistant", "content": null, "tool_calls": [call_of(&format!("c{step}"))]}));
        if step == 1 {
            // Told while the call of step 1 is open: it goes with that call's results.
            chat.push(json!({"role": "system", "content": "LATE two"}));
        }
        chat.push(json!({"role": "tool", "tool_call_id": format!("c{step}"), "content": format!("r{step}")}));
        seen.push(native(json!({"model": "claude-sonnet-5-6", "tools": read_tool(), "messages": chat})));
    }
    for (step, n) in seen.iter().enumerate() {
        assert_eq!(placement(n, "LATE one"), vec![(0, 1)], "step {step}: on the person's message before it");
        if step >= 1 {
            assert_eq!(placement(n, "LATE two"), vec![placement(&seen[1], "LATE two")[0]], "step {step}: the same place as when it came");
            let (i, _) = placement(n, "LATE two")[0];
            assert!(n["messages"][i]["content"].as_array().unwrap().iter().any(|b| b["type"] == "tool_result"), "step {step}: on the message with the results of the open call");
        }
    }
    // What stood before a step is what stands in the next one (a kept thinking block stays valid).
    for w in seen.windows(2) {
        let (a, b) = (without_late(&w[0]), without_late(&w[1]));
        let a = a.as_array().unwrap();
        assert_eq!(&b.as_array().unwrap()[..a.len() - 1], &a[..a.len() - 1], "earlier messages are not rewritten");
    }
}

#[test]
fn the_stand_in_refuses_as_the_pages_do_beyond_round_2() {
    let rules = Rules::default();
    let ask = |body: Value| rules.judge(&[], &body).err().map(|(s, e)| (s, e["error"]["message"].as_str().unwrap_or("").to_string()));
    let base = |model: &str, thinking: Value| json!({"model": model, "max_tokens": 4000, "thinking": thinking, "messages": [{"role": "user", "content": "q"}]});
    // The kinds of thinking each model takes (thinking, configuration: thinking types by model).
    assert!(ask(base("claude-haiku-4-5-20251001", json!({"type": "adaptive"}))).is_some());
    assert!(ask(base("claude-opus-4-5-20251101", json!({"type": "adaptive"}))).is_some());
    assert!(ask(base("claude-sonnet-5-6", json!({"type": "enabled", "budget_tokens": 2000}))).is_some());
    assert!(ask(base("claude-sonnet-5-6", json!({"type": "disabled"}))).is_some());
    assert!(ask(base("claude-fable-5-2", json!({"type": "disabled"}))).is_some());
    assert!(ask(base("claude-haiku-5-5", json!({"type": "disabled"}))).is_none());
    assert!(ask(base("claude-opus-4-8", json!({"type": "enabled", "budget_tokens": 2000}))).is_some());
    assert!(ask(base("claude-haiku-4-5-20251001", json!({"type": "enabled", "budget_tokens": 2000}))).is_none());
    assert!(ask(base("claude-haiku-4-5-20251001", json!({"type": "enabled", "budget_tokens": 500}))).is_some(), "a budget under 1024");
    assert!(ask(base("claude-haiku-4-5-20251001", json!({"type": "enabled", "budget_tokens": 4000}))).is_some(), "a budget not under max_tokens");
    assert_eq!(thinking_types("claude-opus-5"), (true, false, true));
    // A forced tool with a budget, and for Mythos.
    let mut forced = base("claude-haiku-4-5-20251001", json!({"type": "enabled", "budget_tokens": 2000}));
    forced["tool_choice"] = json!({"type": "any"});
    assert!(ask(forced).is_some());
    let mut forced = base("claude-mythos-5-2", json!({"type": "adaptive"}));
    forced["tool_choice"] = json!({"type": "tool", "name": "read"});
    assert!(ask(forced).is_some());
    // Results first; thinking in one unbroken run at the start.
    let calls = json!({"role": "assistant", "content": [{"type": "tool_use", "id": "a", "name": "read", "input": {}}]});
    let mut late_result = base("claude-haiku-5-5", json!({"type": "disabled"}));
    late_result["messages"] = json!([{"role": "user", "content": "q"}, calls, {"role": "user", "content": [{"type": "text", "text": "x"}, {"type": "tool_result", "tool_use_id": "a", "content": "r"}]}]);
    assert!(ask(late_result).is_some());
    let mut broken = base("claude-sonnet-5-6", json!({"type": "adaptive"}));
    broken["messages"] = json!([{"role": "user", "content": "q"}, {"role": "assistant", "content": [{"type": "thinking", "thinking": "t", "signature": "S1"}, {"type": "text", "text": "w"}, {"type": "thinking", "thinking": "u", "signature": "S2"}]}, {"role": "user", "content": "more"}]);
    assert!(ask(broken).is_some());
    // The number and the order of cache points.
    let mut five = base("claude-haiku-5-5", json!({"type": "disabled"}));
    five["system"] = json!([{"type": "text", "text": "s", "cache_control": {"type": "ephemeral"}}]);
    five["messages"] = json!((0..5).map(|i| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "content": [{"type": "text", "text": "x", "cache_control": {"type": "ephemeral"}}]})).collect::<Vec<_>>());
    assert!(ask(five).is_some());
    let mut order = base("claude-haiku-5-5", json!({"type": "disabled"}));
    order["tools"] = json!([{"name": "read", "input_schema": {"type": "object"}, "cache_control": {"type": "ephemeral"}}]);
    order["system"] = json!([{"type": "text", "text": "s", "cache_control": {"type": "ephemeral", "ttl": "1h"}}]);
    assert!(ask(order.clone()).is_some(), "a 1 h point after a 5 min one");
    order["tools"] = json!([{"name": "read", "input_schema": {"type": "object"}, "cache_control": {"type": "ephemeral", "ttl": "1h"}}]);
    assert!(ask(order).is_none());
}

#[test]
fn a_late_system_text_after_the_models_answer_becomes_a_message_of_its_own_and_stays() {
    // question, answer "a", system text, answer "b", next question: the text stands where it came, over every step.
    let front = json!({"role": "system", "content": "front"});
    let steps = [
        vec![front.clone(), user("q1"), json!({"role": "assistant", "content": "a"}), json!({"role": "system", "content": "LATE x"})],
        vec![front.clone(), user("q1"), json!({"role": "assistant", "content": "a"}), json!({"role": "system", "content": "LATE x"}), json!({"role": "assistant", "content": "b"})],
        vec![front.clone(), user("q1"), json!({"role": "assistant", "content": "a"}), json!({"role": "system", "content": "LATE x"}), json!({"role": "assistant", "content": "b"}), user("q2")],
        vec![front, user("q1"), json!({"role": "assistant", "content": "a"}), json!({"role": "system", "content": "LATE x"}), json!({"role": "assistant", "content": "b"}), user("q2"), json!({"role": "assistant", "content": "c"}), user("q3")],
    ];
    let seen: Vec<Value> = steps.iter().map(|m| native(json!({"model": "claude-sonnet-5-6", "messages": m}))).collect();
    for (i, n) in seen.iter().enumerate().skip(1) {
        assert_eq!(placement(n, "LATE x"), vec![(2, 0)], "step {i}: its own message, between the answers: {}", n["messages"]);
        assert_eq!(n["messages"][2]["role"], "user");
        assert_eq!(n["messages"][2]["content"].as_array().unwrap().len(), 1, "step {i}: nothing else on it");
    }
    for w in seen.windows(2) {
        let (a, b) = (without_cache(&w[0]), without_cache(&w[1]));
        let (a, b) = (a.as_array().unwrap(), b.as_array().unwrap());
        assert_eq!(&b[..a.len() - 1], &a[..a.len() - 1], "earlier messages are byte-equal");
    }
}

fn without_cache(n: &Value) -> Value {
    json!(n["messages"].as_array().unwrap().iter().map(|m| json!({"role": m["role"], "content": m["content"].as_array().unwrap().iter().map(|b| { let mut b = b.clone(); b.as_object_mut().unwrap().remove("cache_control"); b }).collect::<Vec<_>>()})).collect::<Vec<_>>())
}
