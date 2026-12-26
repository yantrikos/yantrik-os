use super::*;
use crate::fall_tests::{raw, rig, Opts, Out, Rig, LANE};
use crate::move_tests::{ask, rig_with, GROQ, KILO};
use crate::policy::{Refusal, Sharing};
use crate::server::{Accounts, ModelInfo};
use crate::tests::request;
use crate::upstream::Reply;
use serde_json::json;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, Ordering};

const JSON: &str = r#"{"choices":[{"message":{"role":"assistant","reasoning_content":"first","reasoning":"second","reasoning_details":[{"type":"reasoning.text","index":0,"text":"third"}],"content":[{"type":"thinking","thinking":"fourth","signature":"sig"},{"type":"text","text":"visible"}],"tool_calls":[{"id":"t"}]}}]}"#;
const SSE: &str = concat!(
    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"fi\",\"reasoning\":\"se\",\"reasoning_details\":[{\"type\":\"reasoning.text\",\"index\":0,\"text\":\"th\"}],\"content\":[{\"type\":\"thinking\",\"thinking\":\"fo\"}]}}]}\r\n\r\n",
    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"rst\",\"reasoning\":\"cond\",\"reasoning_details\":[{\"index\":0,\"text\":\"ird\"}],\"content\":[{\"type\":\"thinking\",\"thinking\":\"urth\",\"signature\":\"sig\"}]},\"finish_reason\":\"tool_calls\"}]}\r\n\r\n",
    "data: [DONE]\r\n\r\n"
);

fn prior() -> Value {
    serde_json::from_str::<Value>(JSON).unwrap()["choices"][0]["message"].take()
}

fn visible() -> Value {
    json!({"role":"assistant","content":[{"type":"text","text":"visible"}],"tool_calls":[{"id":"t"}]})
}

fn send(r: &Rig, model: &str, question: &str, answer: Option<Value>, stream: bool) {
    let mut messages = vec![json!({"role":"user","content":question})];
    if let Some(message) = answer {
        messages.extend([message, json!({"role":"tool","tool_call_id":"t","content":"result"})]);
    }
    let req = request("POST", "/v1/chat/completions", Some(&r.pi), json!({"model":model,"stream":stream,"messages":messages}));
    assert_eq!(raw(&r.g, &req).status, 200);
}

fn sent(r: &Rig, account: &str) -> Value {
    let bodies = r.up.bodies.lock().unwrap();
    let (host, body) = bodies.last().unwrap();
    assert_eq!(*host, account);
    assert_eq!(body["messages"][2]["content"], "result");
    body["messages"][1].clone()
}

struct Picks(Arc<dyn Accounts>, AtomicBool);
impl Accounts for Picks {
    fn models(&self) -> Vec<ModelInfo> {
        self.0.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        self.0.target(account, model)
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn picked_model(&self, _: &str) -> Result<String, Refusal> {
        Ok(if self.1.load(Ordering::SeqCst) { GROQ } else { LANE }.into())
    }
}

#[test]
fn pi_keeps_saying_picked_when_home_changes_to_cloud() {
    let mut r = rig(Opts::default());
    let picks = Arc::new(Picks(r.g.accounts.clone(), AtomicBool::new(false)));
    r.g.accounts = picks.clone();
    r.up.set("home", &[Out::Said(200, JSON)]);
    send(&r, "picked", "a", None, false);
    picks.1.store(true, Ordering::SeqCst);
    send(&r, "picked", "a", Some(prior()), false);
    assert_eq!(sent(&r, "cloud"), visible());
}

#[test]
fn the_lane_answered_once_then_cloud_recovered() {
    let r = rig(Opts::default());
    r.up.set("cloud", &[Out::Down, Out::Ok]);
    r.up.set("home", &[Out::Events(SSE)]);
    send(&r, GROQ, "a", None, true);
    assert_eq!(r.up.count("home"), 1);
    r.clock.advance(crate::health::MAX_INTERVAL);
    send(&r, GROQ, "a", Some(prior()), false);
    assert_eq!(sent(&r, "cloud"), visible());
}

#[test]
fn only_the_writer_gets_the_whole_tool_turn_until_restart() {
    for answer in [Out::Said(200, JSON), Out::Events(SSE)] {
        let r = rig(Opts::default());
        r.up.set("cloud", &[answer, Out::Ok]);
        send(&r, GROQ, "a", None, matches!(answer, Out::Events(_)));
        send(&r, GROQ, "a", Some(prior()), false);
        assert_eq!(sent(&r, "cloud"), prior());
        send(&r, LANE, "a", Some(prior()), false);
        assert_eq!(sent(&r, "home"), visible());

        let restarted = rig(Opts::default());
        send(&restarted, GROQ, "a", Some(prior()), false);
        assert_eq!(sent(&restarted, "cloud"), visible());
        send(&restarted, LANE, "a", Some(prior()), false);
        assert_eq!(sent(&restarted, "home"), prior());
        send(&restarted, "home/m:cloud", "a", Some(prior()), false);
        assert_eq!(sent(&restarted, "home"), visible());
    }
}

#[test]
fn two_chats_with_identical_thinking_do_not_overwrite_each_other() {
    let r = rig(Opts::default());
    for (host, model, question) in [("home", LANE, "a"), ("cloud", GROQ, "b")] {
        r.up.set(host, &[Out::Said(200, JSON), Out::Ok]);
        send(&r, model, question, None, false);
    }
    for (host, model, own, other) in [("home", LANE, "a", "b"), ("cloud", GROQ, "b", "a")] {
        send(&r, model, own, Some(prior()), false);
        assert_eq!(sent(&r, host), prior());
        send(&r, model, other, Some(prior()), false);
        assert_eq!(sent(&r, host), visible());
        send(&r, model, "ambiguous", Some(prior()), false);
        assert_eq!(sent(&r, host), visible());
    }
}

#[test]
fn only_known_blocks_survive_in_a_mixed_message() {
    let r = rig(Opts::default());
    r.up.set("cloud", &[Out::Said(200, JSON), Out::Ok]);
    send(&r, GROQ, "a", None, false);
    let mut mixed = prior();
    mixed["reasoning_details"].as_array_mut().unwrap().push(json!({"type":"reasoning.encrypted","data":"unknown"}));
    mixed["content"].as_array_mut().unwrap().push(json!({"type":"thinking","thinking":"fourth","signature":"different"}));
    send(&r, GROQ, "a", Some(mixed), false);
    assert_eq!(sent(&r, "cloud"), prior());
}

#[test]
fn the_account_that_carried_on_owns_its_stream() {
    let r = rig_with(Sharing::Share, true, true);
    r.up.set("cloud", &[Out::Events("data: {\"choices\":[{\"delta\":{\"content\":\"part\"}}]}\n\ndata: {\"error\":{\"message\":\"Rate limit reached on tokens per day (TPD)\",\"code\":\"rate_limit_exceeded\"}}\n\n")]);
    r.up.set("elsewhere", &[Out::Events(SSE), Out::Ok]);
    assert!(ask(&r, &r.pi, json!({"stream":true}), false).body.contains("[DONE]"));
    send(&r, KILO, "hi", Some(prior()), false);
    assert_eq!(sent(&r, "elsewhere"), prior());
}

#[test]
fn the_oldest_entry_expires_and_ambiguous_authorship_fails_closed() {
    let mut writer = Writer { history: Arc::default(), account: "a".into(), question: None };
    for i in 0..=LIMIT {
        writer.remember(fingerprint(&json!(i)));
    }
    assert!(!writer.allows(&json!(0), false));
    assert!(writer.allows(&json!(1), false));
    writer.account = "b".into();
    writer.remember(fingerprint(&json!(LIMIT)));
    assert!(!writer.allows(&json!(LIMIT), true));
}

#[test]
fn an_oversize_answer_passes_through_but_grants_no_ownership() {
    let history = Arc::new(History::default());
    let writer = || Writer { history: history.clone(), account: "cloud".into(), question: None };
    let input = format!("{}{}", " ".repeat(2 * 1024 * 1024), JSON);
    let mut reply = writer().observe(Reply {
        status: 200,
        content_type: "application/json".into(),
        retry_after: None,
        body: Box::new(Cursor::new(input.clone())),
    });
    let mut output = String::new();
    reply.body.read_to_string(&mut output).unwrap();
    assert_eq!(output, input);
    assert!(!writer().allows(&json!("first"), false));
}

#[test]
fn text_after_a_thinking_block_does_not_become_part_of_it() {
    let r = rig(Opts::default());
    r.up.set(
        "cloud",
        &[
            Out::Events(concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"thinking\",\"thinking\":\"fourth\",\"signature\":\"sig\"}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"visible\"}]}}]}\n\ndata: [DONE]\n\n"
    )),
            Out::Ok,
        ],
    );
    send(&r, GROQ, "a", None, true);
    send(&r, GROQ, "a", Some(prior()), false);
    assert_eq!(sent(&r, "cloud")["content"], prior()["content"]);
}

#[test]
fn byte_splits_choices_errors_and_unfinished_streams() {
    for (status, end, complete) in [(200, "data: [DONE]\n\n", true), (200, "", false), (400, "data: [DONE]\n\n", false)] {
        let history = Arc::new(History::default());
        let writer = || Writer { history: history.clone(), account: "cloud".into(), question: None };
        let input = format!("data: {{\"choices\":[{{\"index\":1,\"delta\":{{\"reasoning\":\"é\"}}}},{{\"index\":0,\"delta\":{{\"reasoning\":\"z\"}}}}]}}\n\ndata: {{\"choices\":[{{\"index\":1,\"delta\":{{\"reasoning\":\"x\"}}}}]}}\n\n{end}");
        let mut reply = writer().observe(Reply {
            status,
            content_type: "text/event-stream".into(),
            retry_after: None,
            body: Box::new(Cursor::new(input.clone())),
        });
        let mut byte = [0];
        for expected in input.bytes() {
            reply.body.read_exact(&mut byte).unwrap();
            assert_eq!(byte[0], expected);
        }
        assert_eq!(reply.body.read(&mut byte).unwrap(), 0);
        for text in ["éx", "z"] {
            assert_eq!(writer().allows(&json!(text), false), complete);
        }
        assert!(!writer().allows(&json!("é"), false));
    }
}
