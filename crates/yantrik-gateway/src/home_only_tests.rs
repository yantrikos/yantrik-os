//! A call that may be sent only to a model at home (#1828: a mail is read by one, and no other).
//!
//! The header is the companion's own: under it the gateway sends to the resolved target alone, when that is
//! local and does not forward elsewhere, and refuses otherwise. No lane change, no fall-back, no carry-on to
//! another account.

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::http::Request;
use crate::log::CallLog;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tests::{answer, request, Fake};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

/// `Fake`'s accounts, and the answer to "does this forward elsewhere" that the shell would give for the
/// accounts it knows (a LiteLLM proxy on `litellm`, whatever the model is called).
struct Home {
    inner: Fake,
    /// An account whose `local` flag is set but whose server passes everything on.
    proxy: &'static str,
    lane: Option<&'static str>,
    fall: bool,
    /// Set once the account's address is found to pass the call on (the person changed the account while a
    /// call was out): from then on it forwards elsewhere, whatever it is called.
    moved: Arc<std::sync::atomic::AtomicBool>,
}

impl Accounts for Home {
    fn models(&self) -> Vec<ModelInfo> {
        self.inner.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let mut t = self.target_plain(account, model)?;
        t.forwards = self.moved.load(std::sync::atomic::Ordering::SeqCst) || account == self.proxy || crate::asked::forwards_by_name(&t.model);
        // What the shell does: a forwarding model of an account at home that was not asked about is
        // decided by its answer; these tests are about where a home-only call goes, so it was shared with.
        if t.local && t.forwards {
            t.sharing = Sharing::Share;
        }
        Ok(t)
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn private_lane(&self) -> Option<String> {
        self.lane.map(str::to_string)
    }
    fn fall_to_lane(&self) -> bool {
        self.fall
    }
}

impl Home {
    fn target_plain(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        if account == "typedhome" {
            // A local server with the chat-template switch, as `typed` is a hosted one.
            let mut t = self.inner.target("typed", model)?;
            (t.account, t.local, t.key, t.base_url) = (account.into(), true, None, "http://127.0.0.1:8000/v1".into());
            t.sharing = Sharing::Share;
            return Ok(t);
        }
        if account == self.proxy {
            let mut t = self.inner.target("home", model)?;
            t.account = account.into();
            return Ok(t);
        }
        self.inner.target(account, model)
    }
}

/// Counts what reaches a provider, and where.
#[derive(Default)]
struct Upstairs {
    sent: Mutex<Vec<String>>,
    status: Mutex<u16>,
}

impl Upstream for Upstairs {
    fn chat(&self, base_url: &str, _key: Option<&str>, _body: &[u8]) -> Result<Reply, Unreachable> {
        self.sent.lock().unwrap().push(base_url.to_string());
        let status = *self.status.lock().unwrap();
        let body = json!({"choices": [{"message": {"content": "hello"}}]}).to_string();
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(body.into_bytes())) })
    }
}

struct Rig {
    gateway: Gateway,
    upstream: Arc<Upstairs>,
    companion: String,
}

fn rig(lane: Option<&'static str>, fall: bool) -> Rig {
    rig_sharing(lane, fall, Sharing::Share)
}

fn rig_sharing(lane: Option<&'static str>, fall: bool, cloud: Sharing) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let companion = mint().unwrap();
    tokens.register(&companion, Grant { harness: crate::asked::COMPANION.into(), private_context: true }).unwrap();
    let upstream = Arc::new(Upstairs::default());
    *upstream.status.lock().unwrap() = 200;
    let gateway = Gateway {
        tokens,
        accounts: Arc::new(Home { inner: Fake { private_mode: false, cloud, lane: None }, proxy: "litellm", lane, fall, moved: Default::default() }),
        upstream: upstream.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    Rig { gateway, upstream, companion }
}

fn chat(token: &str, model: &str, home_only: Option<&str>) -> Request {
    let mut req = request("POST", "/v1/chat/completions", Some(token), json!({"model": model, "messages": [{"role": "user", "content": "hi"}]}));
    req.headers.push((yantrik_ml::asked::HEADER.to_string(), "self".to_string()));
    if let Some(v) = home_only {
        req.headers.push((yantrik_ml::asked::HOME_ONLY_HEADER.to_string(), v.to_string()));
    }
    req
}

fn sent(r: &Rig) -> Vec<String> {
    r.upstream.sent.lock().unwrap().clone()
}

fn refused_as_not_at_home(status: u16, body: &str) {
    assert_eq!(status, 403, "{body}");
    let said: Value = serde_json::from_str(body).unwrap();
    assert_eq!(said["error"]["code"], yantrik_ml::asked::HOME_ONLY_CODE, "{body}");
}

#[test]
fn a_home_only_call_to_a_model_at_home_is_sent_there() {
    let r = rig(None, false);
    let (status, body) = answer(&r.gateway, &chat(&r.companion, "home/qwen3:8b", Some("1")));
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r), vec!["http://127.0.0.1:11434/v1".to_string()]);
}

#[test]
fn a_home_only_call_to_a_cloud_account_is_refused_and_nothing_is_sent() {
    let r = rig(None, false);
    let (status, body) = answer(&r.gateway, &chat(&r.companion, "cloud/gpt-oss-120b", Some("1")));
    refused_as_not_at_home(status, &body);
    assert!(sent(&r).is_empty());
    // Without the header the same call is sent, as it always was.
    let (status, body) = answer(&r.gateway, &chat(&r.companion, "cloud/gpt-oss-120b", None));
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r).len(), 1);
}

#[test]
fn a_private_lane_is_no_way_round_it() {
    // Without the header a call that carries private context to a cloud account goes to the lane. With it,
    // the lane is a change of target, and the call is refused.
    let r = rig_sharing(Some("home/qwen3:8b"), false, Sharing::Lane);
    let (status, body) = answer(&r.gateway, &chat(&r.companion, "cloud/gpt-oss-120b", None));
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r), vec!["http://127.0.0.1:11434/v1".to_string()], "without the header it goes to the lane");
    r.upstream.sent.lock().unwrap().clear();
    let (status, body) = answer(&r.gateway, &chat(&r.companion, "cloud/gpt-oss-120b", Some("1")));
    refused_as_not_at_home(status, &body);
    assert!(sent(&r).is_empty(), "nothing went to the lane either");
}

#[test]
fn a_model_that_forwards_elsewhere_is_not_at_home() {
    let r = rig(None, false);
    for model in ["home/gpt-oss:120b-cloud", "home/qwen3:cloud", "litellm/anything"] {
        let (status, body) = answer(&r.gateway, &chat(&r.companion, model, Some("1")));
        refused_as_not_at_home(status, &body);
    }
    assert!(sent(&r).is_empty());
}

#[test]
fn a_value_that_is_not_the_one_asks_for_nothing() {
    let r = rig(None, false);
    for v in ["0", "true", "", "yes"] {
        let (status, body) = answer(&r.gateway, &chat(&r.companion, "cloud/gpt-oss-120b", Some(v)));
        assert_eq!(status, 200, "{v}: {body}");
    }
}

#[test]
fn a_home_only_call_whose_target_is_down_is_not_carried_to_another_account() {
    // The private lane would answer when the account is down; for a home-only call nothing else is asked.
    let r = rig(Some("home/other:8b"), true);
    *r.upstream.status.lock().unwrap() = 503;
    let (status, _) = answer(&r.gateway, &chat(&r.companion, "home/qwen3:8b", Some("1")));
    assert_eq!(status, 503, "the answer of the one model asked");
    assert_eq!(sent(&r).len(), 1, "one send, to one place: {:?}", sent(&r));
}

// ---- Every resend is checked again, by construction ([`Gateway::resolve_again`]) ----

use std::sync::atomic::Ordering;
use std::time::Duration;

/// Answers its steps in order (the last one again when they run out), and when it has answered the first
/// one the account is found to forward elsewhere: the change the person made while the call was out.
struct Scripted {
    steps: Mutex<Vec<(u16, String, Option<u64>)>>,
    sent: Mutex<Vec<Value>>,
    moved: Arc<std::sync::atomic::AtomicBool>,
}

impl Upstream for Scripted {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        self.sent.lock().unwrap().push(serde_json::from_slice(body).unwrap());
        let mut steps = self.steps.lock().unwrap();
        let (status, text, wait) = if steps.len() > 1 { steps.remove(0) } else { steps[0].clone() };
        self.moved.store(true, Ordering::SeqCst);
        Ok(Reply { status, content_type: "application/json".into(), retry_after: wait.map(Duration::from_secs), observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
    fn wait(&self, _d: Duration) {}
}

fn fine() -> (u16, String, Option<u64>) {
    (200, json!({"choices": [{"message": {"content": "hello"}, "finish_reason": "stop"}]}).to_string(), None)
}

/// One call whose first send takes a resend path, with the account changed meanwhile. Returns what the
/// caller got and what reached the upstream.
fn resent(model: &str, extra: Value, steps: Vec<(u16, String, Option<u64>)>, home_only: bool) -> (u16, String, Vec<Value>) {
    let r = rig(None, false);
    let moved: Arc<std::sync::atomic::AtomicBool> = Default::default();
    let up = Arc::new(Scripted { steps: Mutex::new(steps), sent: Mutex::default(), moved: moved.clone() });
    let gateway = Gateway {
        tokens: r.gateway.tokens.clone(),
        accounts: Arc::new(Home { inner: Fake { private_mode: false, cloud: Sharing::Share, lane: None }, proxy: "litellm", lane: None, fall: false, moved }),
        upstream: up.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    let mut body = json!({"model": model, "messages": [{"role": "user", "content": "hi"}]});
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let mut req = request("POST", "/v1/chat/completions", Some(&r.companion), body);
    req.headers.push((yantrik_ml::asked::HEADER.to_string(), "self".to_string()));
    if home_only {
        req.headers.push((yantrik_ml::asked::HOME_ONLY_HEADER.to_string(), "1".to_string()));
    }
    let (status, text) = answer(&gateway, &req);
    let sent = up.sent.lock().unwrap().clone();
    (status, text, sent)
}

/// The path is reached (the call is routed again before a second send), and the second send is not made: a
/// call that is not home only is refused as a changed route, a home only one as not at home.
fn only_the_first_send(model: &str, extra: Value, steps: Vec<(u16, String, Option<u64>)>) {
    let (status, body, sent) = resent(model, extra.clone(), steps.clone(), false);
    // A change of `forwards` is a changed route (#1938): the path is reached, and the second send is not made.
    assert_eq!((status, body.contains("route_changed")), (503, true), "without the header: {body}");
    assert_eq!(sent.len(), 1, "the path is not reached by this script: {} sends", sent.len());
    let (status, body, sent) = resent(model, extra, steps, true);
    refused_as_not_at_home(status, &body);
    assert_eq!(sent.len(), 1, "something more was sent after the first send: {sent:?}");
}

#[test]
fn a_wait_out_of_a_429_is_not_sent_again_to_an_account_that_now_forwards() {
    let limited = (429, json!({"error": {"message": "API rate limit exceeded"}}).to_string(), Some(1));
    only_the_first_send("home/qwen3:8b", json!({}), vec![limited, fine()]);
}

#[test]
fn a_resend_without_a_refused_parameter_is_not_sent_to_an_account_that_now_forwards() {
    let refused = (400, include_str!("../../yantrik-ml/src/llm/testdata/anthropic_top_p_deprecated.json").to_string(), None);
    only_the_first_send("home/qwen3:8b", json!({"top_p": 0.9}), vec![refused, fine()]);
}

#[test]
fn a_resend_of_a_malformed_tool_call_is_not_sent_to_an_account_that_now_forwards() {
    let failed = (400, json!({"error": {"code": "tool_use_failed", "message": "bad call"}}).to_string(), None);
    only_the_first_send("home/qwen3:8b", json!({}), vec![failed, fine()]);
}

#[test]
fn a_resend_at_the_lowest_thinking_is_not_sent_to_an_account_that_now_forwards() {
    let empty = (200, json!({"choices": [{"message": {"content": ""}, "finish_reason": "length"}]}).to_string(), None);
    only_the_first_send("home/qwen3:8b", json!({}), vec![empty, fine()]);
}

#[test]
fn a_resend_after_a_413_is_not_sent_to_an_account_that_now_forwards() {
    let page: String = (0..2_000).map(|i| format!("line {i:05} of the long page\n")).collect();
    let big = json!({"messages": [
        {"role": "system", "content": "You are a helpful mind."},
        {"role": "user", "content": "Read the page."},
        {"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "c1", "content": page},
        {"role": "user", "content": "Well?"},
    ]});
    let too_large = (413, json!({"error": {"message": "too large"}}).to_string(), None);
    only_the_first_send("home/qwen3:8b", big, vec![too_large, fine()]);
}

#[test]
fn a_resend_without_the_template_switch_is_not_sent_to_an_account_that_now_forwards() {
    let refused = (400, json!({"error": {"message": "Unrecognized request argument supplied: chat_template_kwargs"}}).to_string(), None);
    only_the_first_send("typedhome/qwen3.5:27b", json!({"effort": "easy"}), vec![refused, fine()]);
}

#[test]
fn the_home_only_mark_of_a_call_is_put_back_when_it_ends_even_by_a_panic() {
    use crate::asked::{home_only_now, HomeOnlyScope};
    assert!(!home_only_now());
    {
        let _a = HomeOnlyScope::enter(true);
        assert!(home_only_now());
        {
            let _b = HomeOnlyScope::enter(false);
            assert!(!home_only_now());
        }
        assert!(home_only_now());
    }
    assert!(!home_only_now());
    let panicked = std::panic::catch_unwind(|| {
        let _a = HomeOnlyScope::enter(true);
        panic!("a call that panics");
    });
    assert!(panicked.is_err());
    assert!(!home_only_now(), "the next call on this thread is not home only because the last was");
}
