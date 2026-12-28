//! A model that refuses `top_p` (the recorded Anthropic 400): one resend without it, nothing else
//! changed, both calls in the log, and no retry for a 400 that names no parameter.

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::log::CallLog;
use crate::policy::Sharing;
use crate::server::Gateway;
use crate::tests::{answer, request, Fake};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

/// What api.anthropic.com answered for claude-sonnet-5-5 once `temperature` was left out, transcribed
/// from the test VM log of #1551 (6 Dec 2026).
const TOP_P_DEPRECATED: &str = include_str!("../../yantrik-ml/src/llm/testdata/anthropic_top_p_deprecated.json");

const TEMPERATURE_DEPRECATED: &str = include_str!("../../yantrik-ml/src/llm/testdata/anthropic_temperature_deprecated.json");

/// Refuses `temperature` while the body carries it, then `top_p` while it carries that: one at a
/// time, as the provider does.
struct RefusesOneAtATime {
    sent: Mutex<Vec<Value>>,
}

impl Upstream for RefusesOneAtATime {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let v: Value = serde_json::from_slice(body).unwrap();
        let (status, text) = if v.get("temperature").is_some() {
            (400, TEMPERATURE_DEPRECATED.to_string())
        } else if v.get("top_p").is_some() {
            (400, TOP_P_DEPRECATED.to_string())
        } else {
            (200, json!({"choices": [{"message": {"content": "391"}}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}).to_string())
        };
        self.sent.lock().unwrap().push(v);
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

/// Refuses any body carrying `top_p`, or every body when `always` is set.
struct RefusesTopP {
    sent: Mutex<Vec<Value>>,
    always: bool,
}

impl Upstream for RefusesTopP {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let v: Value = serde_json::from_slice(body).unwrap();
        let refuse = self.always || v.get("top_p").is_some();
        self.sent.lock().unwrap().push(v);
        let (status, text) = if refuse {
            (400, TOP_P_DEPRECATED.to_string())
        } else {
            (200, json!({"choices": [{"message": {"content": "391"}}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}).to_string())
        };
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

fn gateway(always: bool) -> (Gateway, Arc<RefusesTopP>, String) {
    let tokens = Arc::new(Tokens::in_memory());
    let mind = mint().unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let upstream = Arc::new(RefusesTopP { sent: Mutex::new(Vec::new()), always });
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream: upstream.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    (g, upstream, mind)
}

fn ask() -> Value {
    json!({"model": "elsewhere/claude-sonnet-5-5", "messages": [{"role": "user", "content": "What is 17 times 23?"}], "temperature": 0.7, "top_p": 0.9, "max_tokens": 64})
}

#[test]
fn a_refused_top_p_is_resent_once_without_it_and_both_calls_are_logged() {
    let (g, upstream, mind) = gateway(false);
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask()));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("391"), "{body}");
    {
        let sent = upstream.sent.lock().unwrap();
        assert_eq!(sent.len(), 2, "the refused call and one resend");
        assert_eq!(sent[0]["top_p"], 0.9);
        assert!(sent[1].get("top_p").is_none());
        let mut same = sent[0].clone();
        same.as_object_mut().unwrap().remove("top_p");
        assert_eq!(*sent[1].as_object().unwrap(), *same.as_object().unwrap(), "nothing else changed");
    }
    let rows: Vec<_> = g.log.recent().into_iter().filter(|c| c.harness == "mind").collect();
    assert_eq!(rows.len(), 2, "both calls are in the log");
    assert_eq!((rows[0].status, rows[0].outcome.as_str(), rows[0].resent_why.as_deref()), (400, "param_refused", None));
    assert!(rows[0].dropped.is_empty(), "the first call is logged as it was sent: it carried top_p");
    assert_eq!((rows[1].status, rows[1].resent_why.as_deref()), (200, Some("param_refused")));
    assert_eq!(rows[0].rid, rows[1].rid);
    assert_eq!(rows[1].dropped, vec!["top_p".to_string()], "the 400 named top_p");

    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask()));
    assert_eq!(status, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 3, "the next turn is one call");
    assert!(sent[2].get("top_p").is_none());
}

#[test]
fn a_resend_that_is_refused_again_is_not_sent_a_third_time() {
    let (g, upstream, mind) = gateway(true);
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask()));
    assert_eq!(status, 400);
    assert_eq!(upstream.sent.lock().unwrap().len(), 2, "never more than one resend");
    assert!(g.params_refused.lock().unwrap().is_empty(), "and nothing is remembered from it");
}

#[test]
fn refusals_that_come_one_at_a_time_are_each_resent_and_the_union_is_remembered() {
    let tokens = Arc::new(Tokens::in_memory());
    let mind = mint().unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let upstream = Arc::new(RefusesOneAtATime { sent: Mutex::new(Vec::new()) });
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream: upstream.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    // An account that is not Anthropic's, so the provider's 400 is the first word.
    let ask = || json!({"model": "elsewhere/claude-sonnet-4-5", "messages": [{"role": "user", "content": "What is 17 times 23?"}], "temperature": 0.7, "top_p": 0.9, "max_tokens": 64});
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask()));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("391"), "{body}");
    {
        let sent = upstream.sent.lock().unwrap();
        assert_eq!(sent.len(), 3, "temperature refused, top_p refused, then answered");
        assert!(sent[0].get("temperature").is_some() && sent[0].get("top_p").is_some());
        assert!(sent[1].get("temperature").is_none() && sent[1].get("top_p").is_some());
        assert!(sent[2].get("temperature").is_none() && sent[2].get("top_p").is_none());
        let mut same = sent[0].clone();
        same.as_object_mut().unwrap().remove("temperature");
        same.as_object_mut().unwrap().remove("top_p");
        assert_eq!(*sent[2].as_object().unwrap(), *same.as_object().unwrap(), "nothing else changed");
    }
    let rows: Vec<_> = g.log.recent().into_iter().filter(|c| c.harness == "mind").collect();
    assert_eq!(rows.len(), 3, "every call has a row");
    assert_eq!(rows.iter().filter(|r| r.outcome == "param_refused").count(), 2);
    assert!(rows[0].dropped.is_empty(), "the first call sent both");
    assert_eq!(rows[1].dropped, vec!["temperature".to_string()]);
    assert_eq!(rows[2].dropped, vec!["temperature".to_string(), "top_p".to_string()]);
    assert!(rows.iter().all(|r| r.rid == rows[0].rid));

    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask()));
    assert_eq!(status, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 4, "the next turn is one call");
    assert!(sent[3].get("temperature").is_none() && sent[3].get("top_p").is_none());
}

#[test]
fn an_anthropic_account_is_sent_no_sampling_at_all_and_answers_the_first_call() {
    let (g, upstream, mind) = gateway(false);
    let mut asked = ask();
    asked["model"] = json!("anthropic/claude-opus-5-5");
    asked["top_k"] = json!(40);
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), asked));
    assert_eq!(status, 200, "{body}");
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "no refused call before the answered one");
    for p in yantrik_ml::refusal::SAMPLING_PARAMETERS {
        assert!(sent[0].get(p).is_none(), "{p}");
    }
    assert_eq!(sent[0]["max_tokens"], 64, "nothing else was taken out");
}

#[test]
fn what_another_account_refused_is_still_dropped_after_a_restart() {
    let path = std::env::temp_dir().join(format!("gateway-resend-restart-{}", std::process::id())).join("gateway-refused.json");
    let _ = std::fs::remove_file(&path);
    let (g, upstream, mind) = gateway(false);
    let g = Gateway { params_refused: Arc::new(crate::refused_store::Remembered::with_state(path.clone())), ..g };
    assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask())).0, 200);
    assert_eq!(upstream.sent.lock().unwrap().len(), 2, "the first run pays for the 400");

    // A new run: a new gateway, the same file.
    let (g, upstream, mind) = gateway(false);
    let g = Gateway { params_refused: Arc::new(crate::refused_store::Remembered::with_state(path)), ..g };
    assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask())).0, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "a single call, no 400 before it");
    assert!(sent[0].get("top_p").is_none());
    assert!(sent[0].get("temperature").is_some(), "only what was refused is left out");
}
