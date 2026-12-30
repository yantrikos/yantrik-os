//! Ask once (#1938): a model behind an address at home that runs somewhere else is not at home. A call
//! carrying private context goes to it only after the person said Share; before that the gateway answers as
//! for Lane, and never asks and never waits.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_ml::model_caps::{caps_for, Reasoning};

use crate::log::CallLog;
use crate::policy::{decide, Decision, Refusal, Sharing, Target};
use crate::server::{route_call, Accounts, Gateway, ModelInfo};
use crate::tests::{answer, request};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

const HOME: &str = "http://127.0.0.1:11434/v1";
const BOX: &str = "http://192.168.1.9:8000/v1";
const FORWARDING: &str = "ollama/gpt-oss:120b";
const AT_HOME: &str = "ollama/qwen3:8b";
const CLOUD: &str = "cloud/gpt-oss-120b";

/// What the person and the shell said about the forwarding model, as the shell would hand it over.
#[derive(Clone)]
struct State {
    unasked: bool,
    sharing: Sharing,
    lane: Option<&'static str>,
    /// The account's own models (not the forwarding one) are Share.
    forwards_lane_model: bool,
}

struct Ollama {
    state: Arc<Mutex<State>>,
}

impl Ollama {
    fn info(&self, id: &str) -> ModelInfo {
        let t = self.target_of(id).unwrap();
        ModelInfo {
            id: id.into(),
            account: t.account.clone(),
            name: t.model.clone(),
            caps: caps_for("ollama", &t.model, None, None),
            local: t.local,
            forwards: t.forwards,
            sharing: t.sharing,
            unasked: t.unasked,
        }
    }
    fn target_of(&self, id: &str) -> Result<Target, Refusal> {
        let r = crate::route::parse(id).unwrap();
        let s = self.state.lock().unwrap().clone();
        let (local, forwards, unasked, sharing, base) = match (r.account.as_str(), r.model.as_str()) {
            ("ollama", "gpt-oss:120b") => (true, true, s.unasked, if s.unasked { Sharing::Off } else { s.sharing }, HOME),
            ("ollama", _) => (true, false, false, Sharing::Share, HOME),
            ("box", "llama") => (true, s.forwards_lane_model, false, Sharing::Share, BOX),
            ("cloud", _) => (false, false, false, Sharing::Off, "https://cloud.example/v1"),
            _ => return Err(Refusal::new(404, "account_not_found", "no")),
        };
        Ok(Target { way: Default::default(),
            account: r.account,
            model: r.model.clone(),
            base_url: base.into(),
            key: None,
            reasoning: Reasoning::None,
            efforts: vec![],
            local,
            forwards,
            sharing,
            unasked,
            provider: "Ollama".into(),
            tight: false,
        })
    }
}

impl Accounts for Ollama {
    fn models(&self) -> Vec<ModelInfo> {
        [AT_HOME, FORWARDING, CLOUD].iter().map(|id| self.info(id)).collect()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        self.target_of(&format!("{account}/{model}"))
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn private_lane(&self) -> Option<String> {
        self.state.lock().unwrap().lane.map(str::to_string)
    }
    fn fall_to_lane(&self) -> bool {
        true
    }
}

fn state() -> Arc<Mutex<State>> {
    Arc::new(Mutex::new(State { unasked: true, sharing: Sharing::Share, lane: None, forwards_lane_model: false }))
}

/// Counts what reaches an upstream, and where; answers its steps in order. `flip` is set after the first
/// answer, and then the person withdraws the answer (the account is not asked about again).
struct Upstairs {
    sent: Mutex<Vec<String>>,
    steps: Mutex<Vec<(u16, String, Option<u64>)>>,
    after_first: Option<(Arc<Mutex<State>>, Arc<AtomicBool>)>,
}

fn fine() -> (u16, String, Option<u64>) {
    (200, json!({"choices": [{"message": {"content": "hello"}, "finish_reason": "stop"}]}).to_string(), None)
}

impl Upstream for Upstairs {
    fn chat(&self, base_url: &str, _key: Option<&str>, _body: &[u8]) -> Result<Reply, Unreachable> {
        self.sent.lock().unwrap().push(base_url.to_string());
        let mut steps = self.steps.lock().unwrap();
        let (status, text, wait) = if steps.len() > 1 { steps.remove(0) } else { steps[0].clone() };
        if let Some((state, flag)) = &self.after_first {
            if !flag.swap(true, Ordering::SeqCst) {
                state.lock().unwrap().unasked = true;
            }
        }
        Ok(Reply { status, content_type: "application/json".into(), retry_after: wait.map(std::time::Duration::from_secs), observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
    fn wait(&self, _d: std::time::Duration) {}
}

struct Rig {
    gateway: Gateway,
    up: Arc<Upstairs>,
    state: Arc<Mutex<State>>,
    mind: String,
    pi: String,
}

fn rig_with(state: Arc<Mutex<State>>, steps: Vec<(u16, String, Option<u64>)>, flip: bool) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let (mind, pi) = (mint().unwrap(), mint().unwrap());
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let up = Arc::new(Upstairs { sent: Mutex::default(), steps: Mutex::new(steps), after_first: flip.then(|| (state.clone(), Arc::new(AtomicBool::new(false)))) });
    let gateway = Gateway {
        tokens,
        accounts: Arc::new(Ollama { state: state.clone() }),
        upstream: up.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(),
        health: Default::default(),
        holds: Default::default(),
        ahead: Default::default(),
    };
    Rig { gateway, up, state, mind, pi }
}

fn rig() -> Rig {
    rig_with(state(), vec![fine()], false)
}

fn ask(r: &Rig, token: &str, model: &str) -> (u16, Value) {
    let body = json!({"model": model, "messages": [{"role": "user", "content": "hi"}]});
    let (status, text) = answer(&r.gateway, &request("POST", "/v1/chat/completions", Some(token), body));
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn sent(r: &Rig) -> Vec<String> {
    r.up.sent.lock().unwrap().clone()
}

fn grant(private_context: bool) -> Grant {
    Grant { harness: "mind".into(), private_context }
}

// ---- The table of `decide` ----

fn target(local: bool, forwards: bool, unasked: bool, sharing: Sharing) -> Target {
    Target { way: Default::default(),
        account: "a".into(), model: "m".into(), base_url: "http://x/v1".into(), key: None, reasoning: Reasoning::None, efforts: vec![],
        local, forwards, unasked, sharing, provider: "Ollama".into(), tight: false,
    }
}

#[test]
fn decide_for_home_forwarding_and_cloud_by_what_the_person_said() {
    use Sharing::*;
    for s in [Share, Lane, Off] {
        assert_eq!(decide(&grant(true), &target(true, false, false, s), false), Ok(Decision::Send), "at home: nothing leaves");
        assert_eq!(decide(&grant(false), &target(true, true, true, s), false), Ok(Decision::Send), "nothing private is sent");
        assert_eq!(decide(&grant(false), &target(false, false, false, s), false), Ok(Decision::Send));
    }
    // A model that forwards follows the person's answer like any cloud account.
    assert_eq!(decide(&grant(true), &target(true, true, false, Share), false), Ok(Decision::Send));
    assert_eq!(decide(&grant(true), &target(true, true, false, Lane), false), Ok(Decision::Lane));
    assert_eq!(decide(&grant(true), &target(true, true, false, Off).clone(), false).unwrap_err().code, "private_context_not_shared");
    // Not asked: as for Lane, whatever sharing says.
    for s in [Share, Lane, Off] {
        assert_eq!(decide(&grant(true), &target(true, true, true, s), false), Ok(Decision::Lane), "not asked: the private model if there is one");
    }
    // The cloud as before.
    assert_eq!(decide(&grant(true), &target(false, false, false, Share), false), Ok(Decision::Send));
    assert_eq!(decide(&grant(true), &target(false, false, false, Lane), false), Ok(Decision::Lane));
    assert_eq!(decide(&grant(true), &target(false, false, false, Off), false).unwrap_err().code, "private_context_not_shared");
}

#[test]
fn at_home_is_the_server_at_home_and_nothing_passed_on() {
    assert!(target(true, false, false, Sharing::Share).at_home());
    assert!(!target(true, true, false, Sharing::Share).at_home());
    assert!(!target(false, false, false, Sharing::Share).at_home());
}

// ---- The gateway never sends before the answer ----

#[test]
fn a_call_with_private_context_to_a_forwarding_model_not_asked_about_is_not_sent() {
    let r = rig();
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("not_asked_yet")), "{body}");
    let said = body["error"]["message"].as_str().unwrap();
    assert!(said.contains("asks you once"), "{said}");
    assert!(sent(&r).is_empty(), "nothing left: {:?}", sent(&r));
}

#[test]
fn private_phone_helper_and_clock_grants_cannot_send_to_the_unasked_model() {
    let r = rig();
    for harness in ["phone", "helper", "clock"] {
        let token = mint().unwrap();
        r.gateway.tokens.register(&token, Grant { harness: harness.into(), private_context: true }).unwrap();
        let (status, body) = ask(&r, &token, FORWARDING);
        assert_eq!((status, body["error"]["code"].as_str()), (403, Some("not_asked_yet")), "{body}");
        assert!(sent(&r).is_empty());
    }
}

#[test]
fn a_call_without_private_context_is_sent_whatever_was_answered() {
    let r = rig();
    let (status, body) = ask(&r, &r.pi, FORWARDING);
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r), vec![HOME.to_string()]);
}

#[test]
fn not_asked_yet_goes_to_the_private_model_at_home_when_there_is_one() {
    let r = rig();
    r.state.lock().unwrap().lane = Some("box/llama");
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r), vec![BOX.to_string()], "to the lane, not to the forwarding model");
}

#[test]
fn a_lane_that_forwards_is_no_lane() {
    let r = rig();
    {
        let mut s = r.state.lock().unwrap();
        s.lane = Some("box/llama");
        s.forwards_lane_model = true;
    }
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("not_asked_yet")), "{body}");
    let (status, body) = ask(&r, &r.mind, CLOUD);
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("private_context_not_shared")), "{body}");
    assert!(sent(&r).is_empty(), "{:?}", sent(&r));
}

#[test]
fn after_share_the_call_is_sent_and_after_off_it_is_refused_as_for_a_cloud_account() {
    let r = rig();
    r.state.lock().unwrap().unasked = false;
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_eq!(status, 200, "{body}");
    assert_eq!(sent(&r), vec![HOME.to_string()]);
    r.state.lock().unwrap().sharing = Sharing::Off;
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("private_context_not_shared")), "{body}");
    assert_eq!(sent(&r).len(), 1);
}

#[test]
fn a_model_really_at_home_is_sent_to_without_a_question() {
    let r = rig();
    let (status, body) = ask(&r, &r.mind, AT_HOME);
    assert_eq!(status, 200, "{body}");
}

#[test]
fn the_route_says_not_asked_yet_even_when_a_lane_answers() {
    let r = rig();
    r.state.lock().unwrap().lane = Some("box/llama");
    let routed = route_call(r.gateway.accounts.as_ref(), &grant(true), FORWARDING, |_| {}).unwrap();
    assert!(routed.unasked, "the composer must be able to ask, with a private model set");
    assert_eq!(routed.target.account, "box");
    let plain = route_call(r.gateway.accounts.as_ref(), &grant(true), AT_HOME, |_| {}).unwrap();
    assert!(!plain.unasked);
    let nothing_private = route_call(r.gateway.accounts.as_ref(), &grant(false), FORWARDING, |_| {}).unwrap();
    assert!(!nothing_private.unasked, "nothing private is sent: nothing to ask");
}

#[test]
fn the_models_list_keeps_a_model_that_asks_first() {
    let r = rig();
    let listed = r.gateway.accounts.models();
    let forwarding = listed.iter().find(|m| m.id == FORWARDING).unwrap();
    assert!(forwarding.forwards && !forwarding.at_home());
    let (status, body) = answer(&r.gateway, &request("GET", "/v1/models", Some(&r.mind), json!({})));
    assert_eq!(status, 200);
    assert!(body.contains(FORWARDING), "asks you first is not missing: {body}");
}

// ---- Resends, moves, read ahead ----

#[test]
fn a_resend_is_not_made_once_the_answer_is_withdrawn() {
    let limited = (429, json!({"error": {"message": "API rate limit exceeded"}}).to_string(), Some(1));
    let state = state();
    state.lock().unwrap().unasked = false;
    let r = rig_with(state, vec![limited, fine()], true);
    let (status, body) = ask(&r, &r.mind, FORWARDING);
    assert_ne!(status, 200, "{body}");
    assert_eq!(sent(&r).len(), 1, "the second send went to a model that was not asked about: {:?}", sent(&r));
}

#[test]
fn a_changed_forwarding_is_a_changed_route() {
    let r = rig();
    let g = grant(true);
    let at_home = r.gateway.accounts.target("ollama", "qwen3:8b").unwrap();
    // The same account and model, now found to pass requests on.
    let mut then = at_home.clone();
    then.forwards = true;
    r.state.lock().unwrap().unasked = false;
    let err = r.gateway.resolve_again(&g, AT_HOME, &then).unwrap_err();
    assert_eq!(err.code, "route_changed");
}

#[test]
fn a_free_move_is_never_from_home_to_elsewhere_also_inside_one_account() {
    let state = state();
    state.lock().unwrap().unasked = false;
    let r = rig_with(state, vec![fine()], false);
    let home = r.gateway.accounts.target("ollama", "qwen3:8b").unwrap();
    let moved = r.gateway.model_with_room(&grant(true), &home, 10, &json!({"messages": []}), None, true);
    assert!(moved.is_none(), "moved from home to {:?}", moved.map(|m| m.0));
}

#[test]
fn a_forwarding_model_is_offered_on_a_spent_day_as_leaving_the_computer() {
    let state = state();
    state.lock().unwrap().unasked = false;
    let r = rig_with(state, vec![fine()], false);
    let cloud = r.gateway.accounts.target("cloud", "gpt-oss-120b").unwrap();
    let options = r.gateway.spent_options(&grant(false), &cloud, 10, &json!({"messages": []}), None);
    let forwarding = options.iter().find(|o| o.id == FORWARDING).expect("offered");
    assert!(!forwarding.local, "it leaves this computer");
    assert_ne!(forwarding.kind, crate::spent::Kind::Own);
    let home = options.iter().find(|o| o.id == AT_HOME).expect("offered");
    assert!(home.local);
}

#[test]
fn the_companions_own_call_to_a_forwarding_model_not_asked_about_is_not_sent() {
    let r = rig();
    let companion = mint().unwrap();
    r.gateway.tokens.register(&companion, Grant { harness: crate::asked::COMPANION.into(), private_context: true }).unwrap();
    let (status, body) = ask(&r, &companion, FORWARDING);
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("not_asked_yet")), "{body}");
    assert!(sent(&r).is_empty());
}

#[test]
fn a_home_only_call_is_not_sent_to_a_model_that_forwards_even_when_it_was_shared_with() {
    let state = state();
    state.lock().unwrap().unasked = false;
    let r = rig_with(state, vec![fine()], false);
    let target = r.gateway.accounts.target("ollama", "gpt-oss:120b").unwrap();
    assert_eq!(crate::asked::at_home(&target, false).unwrap_err().code, yantrik_ml::asked::HOME_ONLY_CODE);
}

#[test]
fn a_lane_that_forwards_is_no_fall() {
    let r = rig();
    {
        let mut s = r.state.lock().unwrap();
        s.lane = Some("box/llama");
        s.forwards_lane_model = true;
    }
    let lane = r.gateway.accounts.target("box", "llama").unwrap();
    assert!(!lane.at_home(), "the lane that passes requests on does not stay at home");
    let cloud = r.gateway.accounts.target("cloud", "gpt-oss-120b").unwrap();
    assert!(matches!(r.gateway.lane_to_fall_to(&grant(true), CLOUD, None, &cloud, None), Ok(None)), "a lane that forwards is no fall");
}
