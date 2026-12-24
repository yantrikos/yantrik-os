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
}

impl Accounts for Home {
    fn models(&self) -> Vec<ModelInfo> {
        self.inner.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        if account == self.proxy {
            let mut t = self.inner.target("home", model)?;
            t.account = account.into();
            return Ok(t);
        }
        self.inner.target(account, model)
    }
    fn forwards_elsewhere(&self, target: &Target) -> bool {
        target.account == self.proxy || crate::asked::forwards_by_name(&target.model)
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
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, body: Box::new(Cursor::new(body.into_bytes())) })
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
        accounts: Arc::new(Home { inner: Fake { private_mode: false, cloud, lane: None }, proxy: "litellm", lane, fall }),
        upstream: upstream.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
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
