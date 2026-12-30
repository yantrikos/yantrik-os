//! Claude's own API through the whole gateway (#2110, round 3): a stand-in server behind the gateway's real send. The count of dropped
//! thinking on every path to the log (3), whose thinking is whose (9), and the way of the account a call goes to (10).

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use yantrik_ml::model_caps::{caps_for, Reasoning};

use crate::interrupt_tests::pair;
use crate::log::CallLog;
use crate::messages::stand_in::*;
use crate::messages::Way;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tests::{answer, request};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Http, Reply, Unreachable, Upstream};

const MODEL: &str = "claude-sonnet-5-6";
const SPENT: &str = "Rate limit reached for model `m` on tokens per day (TPD): Limit 200000, Used 199500, Requested 4193. Please try again in 14m30.8s.";

/// Anthropic's own address, as one or two accounts, each with the way its entry names.
struct Claudes {
    second: bool,
    /// The way of each account (`claude`, `claude2`), as it is asked for: the nth answer of `target` for the first.
    ways: Vec<(Way, Way)>,
    /// The person changed the entry: from now on the second of `ways` stands.
    changed: Arc<std::sync::atomic::AtomicBool>,
}

impl Claudes {
    fn new(second: bool, ways: Vec<(Way, Way)>) -> Claudes {
        Claudes { second, ways, changed: Default::default() }
    }
}

impl Accounts for Claudes {
    fn models(&self) -> Vec<ModelInfo> {
        let one = |account: &str| ModelInfo { id: format!("{account}/{MODEL}"), account: account.into(), name: MODEL.into(), caps: caps_for("anthropic", MODEL, None, None), local: false, forwards: false, sharing: Sharing::Share, unasked: false };
        let mut all = vec![one("claude")];
        if self.second {
            all.push(one("claude2"));
        }
        all
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let pick = if self.changed.load(Ordering::SeqCst) { self.ways[self.ways.len() - 1] } else { self.ways[0] };
        let (base, way) = match account {
            "claude" => ("https://api.anthropic.com/v1", pick.0),
            "claude2" => ("https://api.anthropic.com:443/v1", pick.1),
            _ => return Err(Refusal::new(404, "account_not_found", "no such account")),
        };
        Ok(Target {
            account: account.into(), model: model.into(), base_url: base.into(), key: Some("sk-ant-gateway-test-key".into()),
            efforts: Reasoning::AnthropicBudget.efforts(), reasoning: Reasoning::AnthropicBudget, local: false, forwards: false, unasked: false,
            sharing: Sharing::Share, provider: "Anthropic".into(), tight: false, way,
        })
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn auto_switch(&self, _harness: &str) -> bool {
        true
    }
    fn asks_the_person(&self) -> bool {
        false
    }
    fn daily(&self, _account: &str, _model: &str) -> crate::budget::Daily {
        crate::budget::Daily { tokens: Some(200_000), requests: Some(1_000), per_account: true, end: crate::budget::DayEnd::UtcMidnight }
    }
}

/// A send that never sleeps: the waits a provider names are counted, not sat out.
struct NoSleep<U>(U, AtomicUsize);

impl<U: Upstream> Upstream for NoSleep<U> {
    fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        self.0.chat(base_url, key, body)
    }
    fn wait(&self, _d: Duration) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

struct Rig {
    g: Arc<Gateway>,
    pi: String,
    mind: String,
}

fn rig(accounts: Claudes, upstream: Arc<dyn Upstream>) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let (pi, mind) = (mint().unwrap(), mint().unwrap());
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: false }).unwrap();
    let g = Arc::new(Gateway {
        tokens, accounts: Arc::new(accounts), upstream, log: Arc::new(CallLog::in_memory()), template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(), ahead: Default::default(),
    });
    Rig { g, pi, mind }
}

fn behind(stand: &Arc<StandIn>) -> Arc<dyn Upstream> {
    struct Shared(Arc<StandIn>);
    impl crate::messages::Wire for Shared {
        fn post(&self, url: &str, headers: &[(&str, String)], body: &[u8]) -> Result<crate::messages::Raw, Unreachable> {
            self.0.post(url, headers, body)
        }
    }
    Arc::new(NoSleep(Http::behind(Arc::new(Shared(stand.clone()))), AtomicUsize::new(0)))
}

/// One chat call, as the gateway's own server makes it: on its own thread's call scope.
fn chat(r: &Rig, token: &str, body: Value) -> (u16, String) {
    let (_client, server) = pair();
    let _scope = r.g.register_call(&server).unwrap();
    let mut body = body;
    body["model"] = json!(format!("claude/{MODEL}"));
    answer(&r.g, &request("POST", "/v1/chat/completions", Some(token), body))
}

/// A stream whose first event says the API left `n` kept thinking blocks out of the request.
fn dropping(n: usize, mut parts: Vec<Vec<u8>>) -> Say {
    let list: Vec<Value> = (0..n).map(|_| json!({"type": "thinking_dropped", "path": "messages.1.content.0", "reason": "prefix_binding_mismatch"})).collect();
    let first = String::from_utf8_lossy(&parts[0]).replacen("\"message\":{", &format!("\"message\":{{\"input_transformations\":{},", json!(list)), 1);
    parts[0] = first.into_bytes();
    Say::Events(parts)
}

fn words(text: &str) -> Vec<u8> {
    let mut p = start(10, 0, 0);
    p.extend(text_block(0, text).into_iter().flatten());
    p.extend(end("end_turn", 2).into_iter().flatten());
    p
}

fn limited() -> Say {
    Say::Json(429, vec![("retry-after", "1")], json!({"type": "error", "error": {"type": "rate_limit_error", "message": "slow down"}}))
}

fn dropped_in_log(r: &Rig) -> Vec<u32> {
    r.g.log.recent().iter().map(|c| c.dropped_thinking).collect()
}

fn ask() -> Value {
    json!({"stream": true, "messages": [{"role": "user", "content": "q"}]})
}

#[test]
fn the_count_of_dropped_thinking_reaches_the_log_on_every_way_through() {
    // A stream through the plain copy (one account, nothing to move to), through the copy that can carry an answer on (two accounts),
    // and after a resend (a 429 that named a wait, then the answer).
    for (second, first_send_is_limited) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut script = Vec::new();
        if first_send_is_limited {
            script.push(limited());
        }
        script.push(dropping(2, vec![words("ok")]));
        let stand = Arc::new(StandIn::saying(script));
        let r = rig(Claudes::new(second, vec![(Way::Messages, Way::Messages)]), behind(&stand));
        let (status, text) = chat(&r, &r.pi, ask());
        assert_eq!(status, 200, "{text}");
        assert!(text.contains("ok"), "{text}");
        assert_eq!(dropped_in_log(&r), vec![2], "two accounts: {second}, resent: {first_send_is_limited}");
    }
}

#[test]
fn a_call_that_is_sent_twice_counts_what_was_dropped_once_and_never_the_first_sends_zero_for_the_second() {
    // The first send is answered whole (a 429 has no count); the second drops one. The log says one, not two, not none.
    let stand = Arc::new(StandIn::saying(vec![limited(), dropping(1, vec![words("ok")])]));
    let r = rig(Claudes::new(false, vec![(Way::Messages, Way::Messages)]), behind(&stand));
    chat(&r, &r.pi, ask());
    assert_eq!(dropped_in_log(&r), vec![1]);
}

#[test]
fn pi_mind_and_pi_again_each_get_their_own_thinking_and_a_resend_keeps_the_name() {
    let id = "toolu_r3_names";
    let mut first = start(10, 0, 0);
    first.extend(thinking_block(0, "pi-thought", "SIG_PI").into_iter().flatten());
    first.extend(tool_block(1, id, "read", &["{}"]).into_iter().flatten());
    first.extend(end("tool_use", 5).into_iter().flatten());
    let stand = Arc::new(StandIn::saying(vec![Say::Events(vec![first]), Say::Events(vec![words("mind")]), Say::Events(vec![words("pi")]), limited(), Say::Events(vec![words("pi again")])]));
    let r = rig(Claudes::new(false, vec![(Way::Messages, Way::Messages)]), behind(&stand));
    let (status, _) = chat(&r, &r.pi, ask());
    assert_eq!(status, 200);
    let next = json!({"stream": true, "messages": [{"role": "user", "content": "q"},
        {"role": "assistant", "content": null, "tool_calls": [{"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": id, "content": "r"}]});
    chat(&r, &r.mind, next.clone());
    chat(&r, &r.pi, next.clone());
    chat(&r, &r.pi, next);
    let sent = stand.sent();
    let has = |i: usize| sent[i].text.contains("pi-thought");
    assert!(!has(1), "the Mind is never given what Pi thought");
    assert!(has(2), "Pi is given its own");
    assert!(has(3) && has(4), "and on a resend as well");
}

/// Records which way each send was told to go, and answers as told.
struct Spy {
    sends: Mutex<Vec<(String, Way)>>,
    first: Mutex<Option<Result<(), ()>>>,
}

impl Upstream for Spy {
    fn chat(&self, base_url: &str, _key: Option<&str>, _body: &[u8]) -> Result<Reply, Unreachable> {
        self.sends.lock().unwrap().push((base_url.to_string(), crate::interrupt::old_way()));
        let n = self.sends.lock().unwrap().len();
        if n == 1 {
            if let Some(Err(())) = self.first.lock().unwrap().take() {
                let body = json!({"error": {"message": SPENT, "code": "rate_limit_exceeded"}}).to_string();
                return Ok(Reply { status: 429, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(body.into_bytes())) });
            }
        }
        let body = json!({"choices": [{"message": {"content": "hello"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
        Ok(Reply { status: 200, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(body.into_bytes())) })
    }
    fn wait(&self, _d: Duration) {}
}

#[test]
fn a_call_that_moves_to_another_account_goes_the_second_ones_way() {
    for (first, second) in [(Way::Messages, Way::ChatCompletions), (Way::ChatCompletions, Way::Messages)] {
        let spy = Arc::new(Spy { sends: Mutex::new(Vec::new()), first: Mutex::new(Some(Err(()))) });
        let r = rig(Claudes::new(true, vec![(first, second)]), spy.clone());
        let (status, text) = chat(&r, &r.pi, json!({"messages": [{"role": "user", "content": "q"}]}));
        assert_eq!(status, 200, "{text}");
        let sends = spy.sends.lock().unwrap().clone();
        assert_eq!(sends.len(), 2, "{sends:?}");
        assert_eq!(sends[0].1, first, "the first account's way");
        assert_eq!(sends[1].1, second, "the account it moved to is spoken to its own way: {sends:?}");
    }
}

#[test]
fn a_resend_goes_the_way_the_account_has_now() {
    // The person changed the account's entry while the first send waited: the resend is routed again and goes the new way.
    struct Limit(Spy, Arc<std::sync::atomic::AtomicBool>);
    impl Upstream for Limit {
        fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
            let n = self.0.sends.lock().unwrap().len();
            let reply = self.0.chat(base_url, key, body)?;
            if n == 0 {
                self.1.store(true, Ordering::SeqCst);
                return Ok(Reply { status: 429, retry_after: Some(Duration::from_secs(1)), content_type: "application/json".into(), body: Box::new(Cursor::new(b"{\"error\":{\"message\":\"slow\"}}".to_vec())), ..reply });
            }
            Ok(reply)
        }
        fn wait(&self, _d: Duration) {}
    }
    let accounts = Claudes::new(false, vec![(Way::Messages, Way::Messages), (Way::ChatCompletions, Way::Messages)]);
    let spy = Arc::new(Limit(Spy { sends: Mutex::new(Vec::new()), first: Mutex::new(None) }, accounts.changed.clone()));
    let r = rig(accounts, spy.clone());
    let (status, text) = chat(&r, &r.pi, json!({"messages": [{"role": "user", "content": "q"}]}));
    assert_eq!(status, 200, "{text}");
    let sends = spy.0.sends.lock().unwrap().clone();
    assert_eq!(sends.len(), 2, "{sends:?}");
    assert_eq!((sends[0].1, sends[1].1), (Way::Messages, Way::ChatCompletions), "{sends:?}");
}
