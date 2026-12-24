//! What is read ahead, where to, and what a question does meanwhile. No network: a name that has to be looked up is
//! never asked for here.

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::tests::{answer, gateway, request};

const NOW: Duration = Duration::ZERO;

fn chat(model: &str) -> Value {
    json!({
        "model": model, "stream": true, "stream_options": { "include_usage": true }, "tool_choice": "auto",
        "messages": [
            { "role": "system", "content": "RULES" },
            { "role": "user", "content": "MY-WORDS" },
            { "role": "assistant", "content": "ITS-ANSWER" },
            { "role": "tool", "content": "A-RESULT" },
        ],
        "tools": [{ "type": "function", "function": { "name": "os_act" } }],
    })
}

fn target(base_url: &str, local: bool, key: Option<&str>) -> Target {
    Target {
        account: "a".into(), model: "m".into(), base_url: base_url.into(), key: key.map(str::to_string), reasoning: yantrik_ml::model_caps::Reasoning::None,
        efforts: vec![], local, sharing: crate::policy::Sharing::Share, provider: "a".into(), tight: false,
    }
}

#[test]
fn only_the_rules_and_the_tools_are_read_ahead_for_one_token() {
    let b: Value = serde_json::from_slice(&beginning(&chat("m")).unwrap()).unwrap();
    assert_eq!(b["messages"], json!([{ "role": "system", "content": "RULES" }, { "role": "user", "content": "." }]));
    assert_eq!(b["tools"], chat("m")["tools"], "the tools shape what the model reads first");
    assert_eq!((&b["max_tokens"], &b["stream"]), (&json!(1), &json!(false)));
    let said = b.to_string();
    for not in ["MY-WORDS", "ITS-ANSWER", "A-RESULT", "tool_choice", "stream_options"] {
        assert!(!said.contains(not), "{not}");
    }
    assert!(beginning(&json!({ "messages": [{ "role": "user", "content": "hi" }] })).is_none(), "nothing to read ahead");
    assert!(beginning(&json!({ "messages": [{ "role": "system", "content": "x".repeat(LONGEST) }] })).is_none());
}

#[test]
fn home_is_told_by_the_account_or_by_a_keyless_address() {
    for (t, home) in [
        (target("https://anything.example/v1", true, Some("k")), true),
        (target("http://192.168.1.20:8080/v1", false, None), true),
        (target("http://192.168.1.20:8080/v1", false, Some("")), true),
        (target("http://192.168.1.20:8080/v1", false, Some("k")), false),
        (target("http://8.8.8.8/v1", false, None), false),
    ] {
        assert_eq!(at_home(&t), home, "{} {:?}", t.base_url, t.key);
    }
}

#[test]
fn the_beginning_of_the_last_request_is_sent_again_to_the_same_model_at_home() {
    let (g, echo, _, _) = gateway(false);
    // A mind of this test's own: the one memory is the whole process's.
    let reader = crate::tokens::mint().unwrap();
    g.tokens.register(&reader, Grant { harness: "reader".into(), private_context: false }).unwrap();
    let ahead = Ahead::default();
    assert!(!g.read_ahead_of(&ahead, "reader", NOW), "nothing was asked yet");
    assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(&reader), chat("home/qwen3:8b"))).0, 200);
    assert!(SHARED.held().contains_key("reader"), "a real request is remembered");
    let s = SHARED.held()["reader"].clone();
    ahead.held().insert("reader".into(), s);
    assert!(!g.read_ahead_of(&ahead, "reader", STILL_THERE), "read a moment ago: it is still there");
    assert!(g.read_ahead_of(&ahead, "reader", NOW));
    let sent = echo.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].0, sent[0].0, "the same place");
    assert_eq!(sent[1].2["model"], sent[0].2["model"]);
    assert_eq!(sent[1].2["tools"], sent[0].2["tools"]);
    assert!(!sent[1].2.to_string().contains("MY-WORDS"));
    assert!(!ahead.held()["reader"].reading, "it ended");
    assert!(!g.read_ahead_of(&ahead, "hermes", NOW), "another mind's is not read");
}

#[test]
fn nothing_is_sent_in_private_mode_or_to_an_account_with_a_key() {
    let (g, echo, _, _) = gateway(true);
    let ahead = Ahead::default();
    let grant = Grant { harness: "pi".into(), private_context: false };
    let home = g.accounts.target("home", "qwen3:8b").unwrap();
    ahead.remember(&grant, "home/qwen3:8b", &home, &chat("m"));
    assert!(!g.read_ahead_of(&ahead, "pi", NOW));
    // The same mind on a cloud model: what was kept for the one at home goes too.
    let (g, _, _, _) = gateway(false);
    ahead.remember(&grant, "cloud/gpt-oss-120b", &g.accounts.target("cloud", "gpt-oss-120b").unwrap(), &chat("m"));
    assert!(ahead.held().is_empty());
    // An account that is gone since.
    ahead.remember(&grant, "nowhere/x", &home, &chat("m"));
    assert!(!g.read_ahead_of(&ahead, "pi", NOW) && !ahead.held()["pi"].reading);
    assert!(echo.sent().is_empty());
}

#[test]
fn a_question_waits_for_the_reading_under_way_and_not_for_another_minds() {
    let ahead = Arc::new(Ahead::default());
    let grant = Grant { harness: "pi".into(), private_context: false };
    ahead.remember(&grant, "home/m", &target("http://127.0.0.1/v1", true, None), &chat("m"));
    assert!(ahead.begin("pi", NOW).is_some());
    assert!(ahead.begin("pi", NOW).is_none(), "one at a time");
    let t = Instant::now();
    ahead.settle("mind");
    assert!(t.elapsed() < Duration::from_millis(100));
    let reader = ahead.clone();
    let end = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        reader.end("pi");
    });
    ahead.settle("pi");
    assert!((200..2000).contains(&(t.elapsed().as_millis() as u64)), "{:?}", t.elapsed());
    end.join().unwrap();
    // The question itself, sent meanwhile, does not end the reading.
    assert!(ahead.begin("pi", NOW).is_some());
    ahead.remember(&grant, "home/m", &target("http://127.0.0.1/v1", true, None), &chat("m"));
    assert!(ahead.held()["pi"].reading);
}
