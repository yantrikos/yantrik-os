//! A model that searches by itself (#2121, round 3): decided on the resolved target (account and model) before every send, by a short exact
//! list per kind of account, and sent only when the person picked it. No guessing from a name.

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_ml::model_caps::{caps_for, Reasoning};

use crate::http::Request;
use crate::log::CallLog;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

/// Accounts of every kind, at the addresses the kinds have.
pub(crate) struct Kinds {
    pub(crate) pick: Mutex<Option<String>>,
    pub(crate) models: Vec<&'static str>,
}

pub(crate) fn base_of(account: &str) -> Option<(&'static str, bool)> {
    Some(match account {
        "groq" => ("https://api.groq.com/openai/v1", false),
        "openrouter" => ("https://openrouter.ai/api/v1", false),
        "nanogpt" => ("https://nano-gpt.com/api/v1", false),
        "perplexity" => ("https://api.perplexity.ai", false),
        "research" => ("https://research.example/v1", false),
        "cloud" => ("https://cloud.example/v1", false),
        "home" => ("http://127.0.0.1:11434/v1", true),
        _ => return None,
    })
}

impl Accounts for Kinds {
    fn models(&self) -> Vec<ModelInfo> {
        self.models
            .iter()
            .map(|id| {
                let (account, name) = id.split_once('/').unwrap();
                let local = base_of(account).unwrap().1;
                ModelInfo { id: id.to_string(), account: account.into(), name: name.into(), caps: caps_for("groq", "gpt-oss-120b", None, None), local, forwards: false, sharing: Sharing::Share, unasked: false }
            })
            .collect()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let Some((base, local)) = base_of(account) else { return Err(Refusal::new(404, "account_not_found", "There is no such account.")) };
        Ok(Target {
            account: account.into(), model: model.into(), base_url: base.into(), key: (!local).then(|| "sk-key".to_string()), reasoning: Reasoning::None, efforts: vec![],
            local, forwards: false, unasked: false, sharing: Sharing::Share, provider: format!("{account} provider"), tight: false,
        })
    }
    fn private_mode(&self) -> bool {
        false
    }
    /// A day is known for every account: a call is moved only to one whose day is.
    fn daily(&self, _: &str, _: &str) -> crate::budget::Daily {
        crate::budget::Daily { requests: Some(10_000), ..Default::default() }
    }
    fn picked_model(&self, _: &str) -> Result<String, Refusal> {
        self.pick.lock().unwrap().clone().ok_or_else(crate::server::no_pick)
    }
}

/// Records what it is sent (base address and body); cannot be reached at the hosts it is told are down.
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) sent: Mutex<Vec<(String, Value)>>,
    pub(crate) down: Mutex<HashSet<&'static str>>,
}

impl Upstream for Seen {
    fn chat(&self, base_url: &str, _: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        self.sent.lock().unwrap().push((base_url.to_string(), serde_json::from_slice(body).unwrap()));
        if self.down.lock().unwrap().iter().any(|h| base_url.contains(h)) {
            return Err(Unreachable { code: "unreachable", message: "Could not reach it.".into() });
        }
        let (status, text) = (200, json!({"choices": [{"message": {"content": "hello"}}]}));
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.to_string().into_bytes())) })
    }
}

pub(crate) struct Rig {
    pub(crate) g: Arc<Gateway>,
    pub(crate) up: Arc<Seen>,
    pub(crate) token: String,
}

pub(crate) fn rig(pick: Option<&str>, models: &[&'static str]) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let token = mint().unwrap();
    tokens.register(&token, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let up = Arc::new(Seen::default());
    let g = Arc::new(Gateway {
        tokens, accounts: Arc::new(Kinds { pick: Mutex::new(pick.map(str::to_string)), models: models.to_vec() }), upstream: up.clone(), log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(), params_refused: Default::default(), health: Default::default(), holds: Default::default(), ahead: Default::default(),
    });
    Rig { g, up, token }
}

impl Rig {
    pub(crate) fn chat(&self, model: &str, extra: Value) -> (u16, String) {
        let mut body = json!({ "model": model, "messages": [{ "role": "user", "content": "next full moon" }] });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let req = Request {
            method: "POST".into(), path: "/v1/chat/completions".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("Authorization".into(), format!("Bearer {}", self.token))], body: body.to_string().into_bytes(),
        };
        let mut out = Vec::new();
        self.g.respond(&req, &mut out);
        let text = String::from_utf8(out).unwrap();
        let status = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default())
    }
    pub(crate) fn hosts(&self) -> Vec<String> {
        self.up.sent.lock().unwrap().iter().map(|(b, _)| b.clone()).collect()
    }
}

/// Models that search by themselves, per kind of account: the whole list.
const ALONE: [&str; 8] = [
    "groq/compound-beta", "groq/compound", "groq/compound-mini", "openrouter/openai/gpt-oss-120b:online", "nanogpt/gpt-5:online", "perplexity/sonar", "perplexity/sonar-pro",
    "perplexity/anything-at-all",
];

#[test]
fn a_model_that_searches_by_itself_is_sent_when_the_person_picked_it() {
    for id in ALONE {
        // Named by the mind, and the same as the pick.
        let r = rig(Some(id), &[]);
        let (status, text) = r.chat(id, json!({}));
        assert_eq!(status, 200, "{id} named, and picked: {text}");
        assert_eq!(r.hosts().len(), 1, "{id}");
        // As `picked`.
        let r = rig(Some(id), &[]);
        let (status, text) = r.chat("picked", json!({}));
        assert_eq!(status, 200, "{id} as picked: {text}");
        assert_eq!(r.hosts().len(), 1, "{id}");
    }
}

#[test]
fn a_mind_that_names_it_itself_is_refused_with_a_sentence_and_nothing_is_sent() {
    for pick in [None, Some("cloud/gpt-oss-120b"), Some("home/qwen3:8b")] {
        for id in ALONE {
            let r = rig(pick, &[]);
            let (status, text) = r.chat(id, json!({}));
            assert_eq!(status, 400, "{id} with the pick {pick:?}: {text}");
            assert!(text.contains("search_by_itself"), "{text}");
            assert!(r.hosts().is_empty(), "{id}: the account was asked");
            assert!(!text.contains(id) && !text.contains("sonar") && !text.contains("compound"), "the sentence does not echo what was named: {text}");
        }
    }
}

#[test]
fn what_is_not_on_the_list_is_never_guessed_from_a_name() {
    for id in [
        // An account named "Research", a model at home with "deepresearch" in its name, and the words of the old guess.
        "research/gpt-oss-120b", "home/deepresearch:8b", "home/qwen3-search-helper", "cloud/web-browse-7b", "cloud/plugin-llama", "cloud/online-1b",
        // The same names on an account that does have a list, but not that name on it.
        "groq/gpt-oss-120b-search", "groq/llama-3.3-70b", "openrouter/perplexity/sonar", "openrouter/x:online-not", "nanogpt/deep-research-lite", "openrouter/x:search",
    ] {
        let r = rig(None, &[]);
        let (status, text) = r.chat(id, json!({}));
        assert_eq!(status, 200, "{id}: {text}");
        assert_eq!(r.hosts().len(), 1, "{id}");
    }
}

#[test]
fn a_fall_or_a_move_to_a_model_that_searches_by_itself_is_not_made_unless_the_person_picked_it() {
    // The first account is down; the other one the person has searches by itself and is not what was picked.
    let r = rig(None, &["cloud/gpt-oss-120b", "perplexity/sonar"]);
    r.up.down.lock().unwrap().insert("cloud.example");
    let (status, text) = r.chat("cloud/gpt-oss-120b", json!({}));
    assert!(status >= 500, "{status} {text}");
    assert!(r.hosts().iter().all(|h| !h.contains("perplexity")), "sent to a model that searches by itself: {:?}", r.hosts());
    // The same fall to the model the person picked as the default is theirs to make.
    let r = rig(Some("perplexity/sonar"), &["cloud/gpt-oss-120b", "perplexity/sonar"]);
    r.up.down.lock().unwrap().insert("cloud.example");
    let (status, text) = r.chat("cloud/gpt-oss-120b", json!({}));
    assert_eq!(status, 200, "{text}");
    assert!(r.hosts().iter().any(|h| h.contains("perplexity")), "{:?}", r.hosts());
}
