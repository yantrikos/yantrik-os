//! A mind never searches through an account, by any route (#2121, round 2): the chat route passes only tools of the type `function`,
//! and only models that do not search by themselves. Whatever else is refused in one sentence, before the account is asked.

use serde_json::{json, Value};

use crate::policy::Sharing;
use crate::tests::{answer, gateway_with, request, Fake};

fn function(name: &str) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": "d", "parameters": { "type": "object", "properties": {} } } })
}

/// `extra` merged into a plain chat; the answer, and what the account was sent (every account kind: the cloud one, the person's own, the typed).
fn chat_as(harness_mind: bool, model: &str, extra: Value) -> (u16, String, usize) {
    let (g, echo, pi, mind) = gateway_with(Fake { private_mode: false, cloud: Sharing::Share, lane: None });
    let mut body = json!({ "model": model, "messages": [{ "role": "user", "content": "next full moon" }] });
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let token = if harness_mind { mind } else { pi };
    let (status, text) = answer(&g, &request("POST", "/v1/chat/completions", Some(&token), body));
    (status, text, echo.sent().len())
}

#[test]
fn a_tool_that_searches_is_refused_for_every_kind_of_account_and_nothing_is_sent() {
    let searching = [
        json!({ "tools": [{ "type": "browser_search" }] }),
        json!({ "tools": [function("remember"), { "type": "browser_search" }] }),
        json!({ "tools": [{ "type": "code_interpreter" }] }),
        json!({ "tools": [{ "type": "web_search" }] }),
        json!({ "tools": [{ "type": "web_search_preview" }] }),
        json!({ "tools": [{ "type": "google_search" }] }),
        json!({ "tools": [{ "type": "Function", "function": { "name": "x" } }] }),
        json!({ "tools": [{ "function": { "name": "x" } }] }),
        json!({ "tools": [{ "type": "function" }] }),
        json!({ "tools": [{ "type": ["function"] }] }),
        json!({ "tools": "browser_search" }),
        json!({ "tools": { "type": "browser_search" } }),
        json!({ "web_search_options": {} }),
        json!({ "web_search_options": { "search_context_size": "low" } }),
        json!({ "plugins": [{ "id": "web" }] }),
        json!({ "search_parameters": { "mode": "on" } }),
        json!({ "enable_search": true }),
        json!({ "tool_choice": { "type": "browser_search" } }),
    ];
    for model in ["cloud/gpt-oss-120b", "home/qwen3:8b"] {
        for extra in &searching {
            for as_mind in [true, false] {
                let (status, text, sent) = chat_as(as_mind, model, extra.clone());
                assert_eq!(status, 400, "{model} {extra} {text}");
                assert!(text.contains("search_by_itself"), "{text}");
                assert_eq!(sent, 0, "{model} {extra}: the account was asked");
            }
        }
    }
}

#[test]
fn a_model_that_searches_by_itself_is_refused_before_the_account_is_asked() {
    for model in [
        "cloud/gpt-oss-120b:online", "cloud/openai/gpt-oss-20b:online", "cloud/x:ONLINE", "cloud/compound-beta", "cloud/groq/compound", "cloud/groq/compound-mini",
        "cloud/gpt-5-search-api", "cloud/gpt-4o-search-preview", "cloud/sonar-pro", "cloud/llama-3.1-sonar-large-128k-online", "cloud/o3-deep-research", "cloud/x:search",
    ] {
        let (status, text, sent) = chat_as(true, model, json!({}));
        assert_eq!(status, 400, "{model} {text}");
        assert!(text.contains("search_by_itself"), "{model} {text}");
        assert_eq!(sent, 0, "{model}");
    }
}

#[test]
fn what_a_tool_may_be_is_a_function_and_a_chat_with_those_goes_through() {
    for extra in [
        json!({}),
        json!({ "tools": [] }),
        json!({ "tools": [function("remember"), function("os_act")], "tool_choice": "auto" }),
        json!({ "tools": [function("remember")], "tool_choice": "required" }),
        json!({ "tools": [function("remember")], "tool_choice": { "type": "function", "function": { "name": "remember" } } }),
        json!({ "tools": [function("remember")], "tool_choice": "none", "parallel_tool_calls": false, "temperature": 0.2 }),
    ] {
        let (status, text, sent) = chat_as(true, "cloud/gpt-oss-120b", extra.clone());
        assert_eq!((status, sent), (200, 1), "{extra} {text}");
    }
}

#[test]
fn the_refusal_is_one_sentence_of_ours_and_does_not_echo_what_was_sent() {
    let (status, text, _) = chat_as(true, "cloud/x:online", json!({ "tools": [{ "type": "browser_search", "note": "CANARY-ORDER" }] }));
    assert_eq!(status, 400);
    let said = serde_json::from_str::<Value>(&text).unwrap()["error"]["message"].as_str().unwrap().to_string();
    assert!(!said.contains("CANARY") && !said.contains("browser_search") && !said.contains(":online"), "{said}");
    assert_eq!(said.matches(". ").count(), 0, "one sentence: {said}");
}
