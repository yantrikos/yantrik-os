//! What a request may carry (#2121, round 3): the safe list by name and nothing else. A field that is not on it is left out, not refused,
//! and named once in the log without its value.

use serde_json::{json, Value};

use crate::own_search::admit;
use crate::searching_alone_tests::rig;

fn function(name: &str) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": "d", "parameters": { "type": "object", "properties": {} } } })
}

/// Every field a mind of ours, or the usual chat interface, sends.
fn usual() -> Value {
    json!({
        "model": "cloud/m", "messages": [{ "role": "user", "content": "hi" }], "tools": [function("remember")], "tool_choice": "auto", "stream": true,
        "stream_options": { "include_usage": true }, "temperature": 0.2, "top_p": 0.9, "top_k": 40, "max_tokens": 100, "max_completion_tokens": 100, "stop": ["x"], "seed": 7,
        "presence_penalty": 0.1, "frequency_penalty": 0.1, "response_format": { "type": "json_object" }, "parallel_tool_calls": false,
        "reasoning": { "effort": "low" }, "reasoning_effort": "low", "effort": "low", "thinking": { "type": "enabled", "budget_tokens": 1000 }, "think": false,
        "enable_thinking": false, "chat_template_kwargs": { "enable_thinking": false }, "thinking_budget_tokens": 500, "n": 1, "user": "u", "store": false,
        "metadata": { "a": "b" }, "logit_bias": { "5": 1 }, "prompt_cache_key": "k",
    })
}

#[test]
fn every_field_of_the_safe_list_passes_unchanged_and_nothing_is_said_of_them() {
    let mut body = usual();
    let before = body.clone();
    let left_out = admit(&mut body).unwrap();
    assert_eq!(body, before);
    assert!(left_out.is_empty(), "{left_out:?}");
}

#[test]
fn a_field_that_is_not_on_the_list_is_left_out_and_named_and_the_request_goes_on() {
    for field in ["models", "preset", "plugins", "web_search_options", "extra_body", "search_parameters", "enable_search", "service_tier", "prediction", "anything_new", "provider", "route", "transforms"] {
        let mut body = usual();
        body[field] = json!("CANARY-VALUE");
        let left_out = admit(&mut body).unwrap_or_else(|r| panic!("{field} was refused: {r:?}"));
        assert!(body.get(field).is_none(), "{field} went on");
        assert_eq!(left_out, [field], "named once");
        assert!(!left_out.concat().contains("CANARY"));
        let mut expected = usual();
        expected.as_object_mut().unwrap().remove(field);
        assert_eq!(body, expected, "only {field} was left out");
    }
}

#[test]
fn n_is_one_and_store_is_false_or_they_are_left_out() {
    for (field, ok, not) in [("n", json!(1), json!(4)), ("store", json!(false), json!(true))] {
        let mut body = usual();
        body[field] = ok.clone();
        assert!(admit(&mut body).unwrap().is_empty() && body[field] == ok, "{field}");
        let mut body = usual();
        body[field] = not;
        assert_eq!(admit(&mut body).unwrap(), [field]);
        assert!(body.get(field).is_none(), "{field}");
    }
}

#[test]
fn a_tool_carries_a_type_and_a_function_and_nothing_else() {
    let mut body = usual();
    body["tools"] = json!([{ "type": "function", "function": { "name": "remember" }, "cache_control": { "type": "ephemeral" }, "search": true }]);
    admit(&mut body).unwrap();
    assert_eq!(body["tools"], json!([{ "type": "function", "function": { "name": "remember" } }]));
    let mut body = usual();
    body["tool_choice"] = json!({ "type": "function", "function": { "name": "remember" }, "extra": 1 });
    admit(&mut body).unwrap();
    assert_eq!(body["tool_choice"], json!({ "type": "function", "function": { "name": "remember" } }));
    // Another type is refused as before.
    for tools in [json!([{ "type": "browser_search" }]), json!([function("a"), { "type": "code_interpreter" }]), json!("browser_search"), json!({ "type": "function" })] {
        let mut body = usual();
        body["tools"] = tools.clone();
        assert!(admit(&mut body).is_err(), "{tools}");
    }
}

#[test]
fn no_tools_is_null_and_any_is_required() {
    let mut body = usual();
    body["tools"] = Value::Null;
    body.as_object_mut().unwrap().remove("tool_choice");
    admit(&mut body).unwrap();
    assert!(body.get("tools").is_none(), "tools: null is no tools: {body}");
    let mut body = usual();
    body["tool_choice"] = json!("any");
    admit(&mut body).unwrap();
    assert_eq!(body["tool_choice"], "required");
}

#[test]
fn through_the_route_what_is_left_out_never_reaches_the_account_and_is_named_in_the_log_without_its_value() {
    let r = rig(None, &[]);
    let (status, text) = r.chat(
        "cloud/gpt-oss-120b",
        json!({ "plugins": [{ "id": "web", "secret": "CANARY-ORDER" }], "web_search_options": {}, "extra_body": { "x": 1 }, "models": ["a/b"], "preset": "@web", "tools": null, "temperature": 0.3 }),
    );
    assert_eq!(status, 200, "{text}");
    let sent = r.up.sent.lock().unwrap();
    let body = &sent[0].1;
    for field in ["plugins", "web_search_options", "extra_body", "models", "preset", "tools"] {
        assert!(body.get(field).is_none(), "{field}: {body}");
    }
    assert_eq!(body["temperature"], 0.3);
    drop(sent);
    let logged = r.g.log.recent();
    let names = &logged.last().unwrap().dropped;
    for field in ["plugins", "web_search_options", "extra_body", "models", "preset"] {
        assert_eq!(names.iter().filter(|n| *n == field).count(), 1, "{field} named once: {names:?}");
    }
    assert!(!format!("{logged:?}").contains("CANARY"));
}

/// The requests the harnesses' own code and tests make (`plain_loop._payload` of the mind and DeepSeek, OpenClaw's, and what the usual SDKs
/// of Hermes and Pi send): an ordinary request of any of our minds reaches the account as it was, field for field.
#[test]
fn an_ordinary_request_of_each_mind_reaches_the_account_unchanged() {
    let said = json!([{ "role": "system", "content": "RULES" }, { "role": "user", "content": "hi" }, { "role": "assistant", "content": null, "tool_calls": [{ "id": "1", "type": "function", "function": { "name": "remember", "arguments": "{}" } }] }, { "role": "tool", "tool_call_id": "1", "content": "ok" }]);
    let shapes = [
        // The mind and DeepSeek (harnesses/lib/plain_loop.py).
        json!({ "messages": said, "stream": true, "tools": [function("remember"), function("os_act")], "tool_choice": { "type": "function", "function": { "name": "remember" } },
                "stream_options": { "include_usage": true }, "max_tokens": 2000, "temperature": 0.3 }),
        json!({ "messages": said, "stream": true, "tools": [function("remember")], "tool_choice": "auto" }),
        // OpenClaw.
        json!({ "messages": said, "stream": true, "user": "session-1" }),
        // The usual SDKs.
        json!({ "messages": said, "stream": true, "stream_options": { "include_usage": true }, "store": false, "max_completion_tokens": 4000, "tools": [function("remember")],
                "parallel_tool_calls": true, "metadata": { "provenance": "pi" }, "seed": 3, "stop": ["END"], "response_format": { "type": "json_object" }, "n": 1 }),
        json!({ "messages": said, "stream": false, "top_p": 0.8, "presence_penalty": 0.2, "frequency_penalty": 0.1, "logit_bias": { "1": -5 }, "prompt_cache_key": "k", "user": "u" }),
    ];
    for (i, shape) in shapes.iter().enumerate() {
        let r = rig(None, &[]);
        let (status, text) = r.chat("cloud/gpt-oss-120b", shape.clone());
        assert_eq!(status, 200, "{i}: {text}");
        let sent = r.up.sent.lock().unwrap();
        let mut got = sent[0].1.clone();
        let mut want = shape.clone();
        want["model"] = json!("gpt-oss-120b");
        // Only the account's own rewriting of the model's name, nothing of the request's fields.
        got.as_object_mut().unwrap().remove("stream_options");
        want.as_object_mut().unwrap().remove("stream_options");
        assert_eq!(got, want, "{i}");
    }
}
