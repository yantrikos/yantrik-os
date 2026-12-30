//! What is read ahead, for whom, where to, and what a question does meanwhile. No network: a name that has to be
//! looked up is never asked for here.

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::tests::{answer, gateway, request};

const NOW: Duration = Duration::ZERO;

fn chat(model: &str) -> Value {
    json!({
        "model": model, "stream": true, "stream_options": { "include_usage": true }, "tool_choice": "auto", "prediction": "A-FIELD",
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
        efforts: vec![], local, forwards: false, unasked: false, sharing: crate::policy::Sharing::Share, provider: "a".into(), tight: false, way: Default::default(),
    }
}

fn mind() -> Grant {
    Grant { harness: MIND.into(), private_context: true }
}

fn from(token: &str, model: &str, says: Option<&str>) -> Request {
    let mut r = request("POST", "/v1/chat/completions", Some(token), chat(model));
    r.headers.extend(says.map(|s| (HEADER.to_string(), s.to_string())));
    r
}

#[test]
fn only_the_rules_and_the_tools_are_read_ahead_for_one_token() {
    let b: Value = serde_json::from_slice(&beginning(&chat("m")).unwrap()).unwrap();
    assert_eq!(b["messages"], json!([{ "role": "system", "content": "RULES" }, { "role": "user", "content": "." }]));
    assert_eq!(b["tools"], chat("m")["tools"], "the tools shape what the model reads first");
    assert_eq!((&b["max_tokens"], &b["stream"]), (&json!(1), &json!(false)));
    let said = b.to_string();
    for not in ["MY-WORDS", "ITS-ANSWER", "A-RESULT", "A-FIELD", "tool_choice", "stream_options"] {
        assert!(!said.contains(not), "{not}");
    }
    assert!(beginning(&json!({ "messages": [{ "role": "user", "content": "hi" }] })).is_none(), "nothing to read ahead");
    let two = json!({ "messages": [{ "role": "system", "content": "RULES" }, { "role": "system", "content": "a memory" }, { "role": "user", "content": "hi" }] });
    assert!(beginning(&two).is_none(), "a second system text is something else");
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

/// Through the gateway's own door, with the memory of that gateway.
#[test]
fn the_minds_fixed_beginning_is_read_ahead_and_nobody_elses() {
    let (g, echo, pi, token) = gateway(false);
    let home = "home/qwen3:8b";
    assert!(!g.read_ahead_of(&g.ahead, MIND, NOW), "nothing was asked yet");
    // Pi says the word too, and is not believed; the Mind does not say it, or says another.
    for (t, says) in [(&pi, Some(FIXED)), (&token, None), (&token, Some("mine"))] {
        assert_eq!(answer(&g, &from(t, home, says)).0, 200);
        assert!(!g.read_ahead_of(&g.ahead, MIND, NOW) && !g.read_ahead_of(&g.ahead, "pi", NOW), "{says:?}");
    }
    assert_eq!(answer(&g, &from(&token, home, Some(FIXED))).0, 200);
    let asked = echo.sent().len();
    assert!(!g.read_ahead_of(&g.ahead, MIND, STILL_THERE), "read a moment ago: it is still there");
    assert!(g.read_ahead_of(&g.ahead, MIND, NOW));
    let sent = echo.sent();
    assert_eq!(sent.len(), asked + 1);
    let (question, ahead) = (&sent[asked - 1], &sent[asked]);
    assert_eq!((&ahead.0, &ahead.2["model"], &ahead.2["tools"]), (&question.0, &question.2["model"], &question.2["tools"]), "the same place");
    assert!(!ahead.2.to_string().contains("MY-WORDS") && !g.ahead.kept(MIND).unwrap().reading);
    // The person moves the Mind to a cloud model that runs behind the home server: nothing is kept any more.
    assert_eq!(answer(&g, &from(&token, "home/gpt-oss:120b-cloud", Some(FIXED))).0, 200);
    assert!(g.ahead.kept(MIND).is_none());
}

#[test]
fn nothing_is_sent_when_the_model_is_not_at_home_now() {
    let (g, echo, _, _) = gateway(false);
    let ahead = Ahead::default();
    let keep = |named: &str, t: &Target| ahead.remember(&mind(), named, t, &chat("m"), true);
    let at = |account: &str, model: &str| g.accounts.target(account, model).unwrap();
    // Kept as if the check before had let them pass, so each check of the reading itself is what stops it.
    keep("home/gpt-oss:120b-cloud", &at("home", "gpt-oss:120b-cloud"));
    assert!(!g.read_ahead_of(&ahead, MIND, NOW), "it forwards");
    // One that shares nothing private, so that routing lets it through and only its place stops it.
    let open = Grant { private_context: false, ..mind() };
    ahead.remember(&open, "elsewhere/x", &at("elsewhere", "x"), &chat("m"), true);
    assert!(crate::server::route_call(g.accounts.as_ref(), &open, "elsewhere/x", |_| {}).is_ok());
    assert!(!g.read_ahead_of(&ahead, MIND, NOW), "another's address, with a key");
    keep("home/other", &at("home", "qwen3:8b"));
    assert!(!g.read_ahead_of(&ahead, MIND, NOW), "it leads to another model now");
    keep("nowhere/x", &at("home", "qwen3:8b"));
    assert!(!g.read_ahead_of(&ahead, MIND, NOW), "the account is gone");
    assert!(!ahead.kept(MIND).unwrap().reading);
    keep("home/qwen3:8b", &at("home", "qwen3:8b"));
    let (private, quiet, _, _) = gateway(true);
    assert!(!private.read_ahead_of(&ahead, MIND, NOW));
    assert!(echo.sent().is_empty() && quiet.sent().is_empty());
    assert!(g.read_ahead_of(&ahead, MIND, NOW), "and the one that may is");
}

#[test]
fn a_question_waits_only_for_its_own_model_reading_its_own_beginning() {
    let ahead = Arc::new(Ahead::default());
    let home = target("http://127.0.0.1/v1", true, None);
    ahead.remember(&mind(), "home/m", &home, &chat("m"), true);
    assert!(ahead.begin(MIND, NOW).is_some());
    assert!(ahead.begin(MIND, NOW).is_none(), "one at a time");
    let t = Instant::now();
    let cloud = Target { account: "cloud".into(), ..home.clone() };
    assert!(!ahead.settle("pi", &home) && !ahead.settle(MIND, &cloud), "another mind, another model");
    assert!(t.elapsed() < Duration::from_millis(100));
    let reader = ahead.clone();
    let end = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        reader.end(MIND);
    });
    assert!(ahead.settle(MIND, &home));
    assert!((200..2000).contains(&(t.elapsed().as_millis() as u64)), "{:?}", t.elapsed());
    end.join().unwrap();
    // The question itself, sent meanwhile, does not end the reading; one that may not be read ahead drops it.
    assert!(ahead.begin(MIND, NOW).is_some());
    ahead.remember(&mind(), "home/m", &home, &chat("m"), true);
    assert!(ahead.kept(MIND).unwrap().reading);
    ahead.remember(&mind(), "home/m", &home, &chat("m"), false);
    assert!(ahead.kept(MIND).is_none() && !ahead.settle(MIND, &home));
}
