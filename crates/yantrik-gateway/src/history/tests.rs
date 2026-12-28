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
    let mut writer = Writer { history: Arc::default(), origin: Origin { account: "a".into(), home: false }, question: None };
    for i in 0..=LIMIT {
        writer.remember(fingerprint(&json!(i)));
    }
    assert!(!writer.allows(&json!(0), false));
    assert!(writer.allows(&json!(1), false));
    writer.origin.account = "b".into();
    writer.remember(fingerprint(&json!(LIMIT)));
    assert!(!writer.allows(&json!(LIMIT), true));
}

#[test]
fn an_ollama_account_can_both_answer_at_home_and_forward_to_the_cloud() {
    for (first, second) in [(LANE, "home/m:cloud"), ("home/m:cloud", LANE)] {
        let r = rig(Opts::default());
        r.up.set("home", &[Out::Said(200, JSON), Out::Ok]);
        send(&r, first, "a", None, false);
        send(&r, first, "a", Some(prior()), false);
        assert_eq!(sent(&r, "home"), prior());
        send(&r, second, "a", Some(prior()), false);
        assert_eq!(sent(&r, "home"), visible());
    }
}

#[test]
fn a_second_fall_returns_the_first_answers_thinking_only_to_its_writer() {
    let r = rig(Opts::default());
    r.up.set("cloud", &[Out::Down]);
    r.up.set("home", &[Out::Said(200, JSON), Out::Ok]);
    send(&r, GROQ, "a", None, false);
    send(&r, GROQ, "a", Some(prior()), false);
    assert_eq!(sent(&r, "home"), prior());
    assert_eq!(r.up.count("cloud"), 1);
}

#[test]
fn only_the_models_that_need_a_slot_get_a_replacement_on_a_pick_or_move() {
    let r = rig(Opts::default());
    for (model, provider, host, needs) in [
        ("alias", "Personal", "api.deepseek.com", true),
        ("alias", "Work", "api.Moonshot.ai:443", true),
        ("alias", "Work", "moonshot.cn", true),
        ("kimi-k2.5", "Mine", "api.kimi.com", true),
        ("deepseek/deepseek-chat", "Gateway", "gateway.example", true),
        ("moonshotai/kimi-k2.5", "Kilo", "gateway.example", false),
        ("kimi-k2", "Groq (free)", "api.groq.com", false),
        ("deepseek-r1", "Groq (free)", "api.groq.com", false),
        ("deepseek-r1", "Mistral AI", "api.mistral.ai", false),
        ("deepseek-r1", "Cerebras", "api.cerebras.ai", false),
        ("deepseek-r1", "SambaNova", "api.sambanova.ai", false),
        ("alias", "DeepSeek", "deepseek.com.example.org", false),
        ("alias", "DeepSeek", "notdeepseek.com", false),
        ("alias", "DeepSeek", "example.org/api.deepseek.com", false),
    ] {
        let mut target = r.g.accounts.target("cloud", model).unwrap();
        target.provider = provider.into();
        target.base_url = format!("https://{host}/v1");
        for from in ["cloud", "home"] {
            let mut body = json!({"messages":[prior(), {"role":"assistant","reasoning_content":" \t "},
                {"role":"assistant","reasoning_text":"private","content":[{"type":"thinking","thinking":"private"}]},
                {"role":"user","content":"ok"}]});
            r.g.account_history(&mut body, from, &target);
            let mut expected = visible();
            if needs {
                expected["reasoning_content"] = json!(" ");
            }
            assert_eq!(body["messages"][0], expected);
            if from == "cloud" || needs {
                assert_eq!(body["messages"][1]["reasoning_content"], " \t ");
            } else {
                assert!(body["messages"][1].get("reasoning_content").is_none());
            }
            assert_eq!(body["messages"][2], json!({"role":"assistant","content":""}));
            assert_eq!(body["messages"][3], json!({"role":"user","content":"ok"}));
        }
    }
    assert!(!needs_slot(&r.g.accounts.target("home", "deepseek-r1").unwrap()));
}

#[test]
fn no_placeholder_beside_another_form_of_thinking() {
    let r = rig(Opts::default());
    let target = r.g.accounts.target("cloud", "deepseek-chat").unwrap();
    r.up.set("cloud", &[Out::Said(200, JSON)]);
    send(&r, "cloud/deepseek-chat", "a", None, false);
    for key in ["reasoning", "reasoning_details", "content"] {
        let mut answer = visible();
        answer[key] = prior()[key].take();
        let mut body = json!({"messages":[{"role":"user","content":"a"},answer]});
        r.g.account_history(&mut body, "cloud", &target);
        assert_eq!(body["messages"][1], answer);
    }
}

#[test]
fn a_placeholder_on_the_first_send_does_not_travel_to_the_lane() {
    let r = rig(Opts::default());
    r.up.set("cloud", &[Out::Down]);
    send(&r, "cloud/deepseek-reasoner", "a", Some(prior()), false);
    assert_eq!(r.up.bodies.lock().unwrap()[0].1["messages"][1]["reasoning_content"], " ");
    assert_eq!(sent(&r, "home"), visible());
}

#[test]
fn different_kinds_of_detail_can_share_an_index_without_losing_the_answer() {
    let r = rig(Opts::default());
    let events = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_text\":\"known\",\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"a\"}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.encrypted\",\"data\":\"b\"}]}}]}\n\n",
        "data: [DONE]\n\n"
    );
    r.up.set("cloud", &[Out::Events(events), Out::Ok]);
    send(&r, GROQ, "a", None, true);
    let answer = json!({"role":"assistant","reasoning_text":"known","reasoning_details":[
        {"type":"reasoning.text","text":"a"},{"type":"reasoning.encrypted","data":"b"}]});
    send(&r, GROQ, "a", Some(answer.clone()), false);
    assert_eq!(sent(&r, "cloud"), answer);
    send(&r, LANE, "a", Some(answer), false);
    assert_eq!(sent(&r, "home"), json!({"role":"assistant"}));
}

#[test]
fn an_oversize_answer_passes_through_but_grants_no_ownership() {
    let history = Arc::new(History::default());
    let writer = || Writer { history: history.clone(), origin: Origin { account: "cloud".into(), home: false }, question: None };
    let input = format!("{}{}", " ".repeat(2 * 1024 * 1024), JSON);
    let mut reply = writer().observe(Reply {
        status: 200,
        content_type: "application/json".into(),
        retry_after: None, observed: Default::default(),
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
        let writer = || Writer { history: history.clone(), origin: Origin { account: "cloud".into(), home: false }, question: None };
        let input = format!("data: {{\"choices\":[{{\"index\":1,\"delta\":{{\"reasoning\":\"é\"}}}},{{\"index\":0,\"delta\":{{\"reasoning\":\"z\"}}}}]}}\n\ndata: {{\"choices\":[{{\"index\":1,\"delta\":{{\"reasoning\":\"x\"}}}}]}}\n\n{end}");
        let mut reply = writer().observe(Reply {
            status,
            content_type: "text/event-stream".into(),
            retry_after: None, observed: Default::default(),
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
