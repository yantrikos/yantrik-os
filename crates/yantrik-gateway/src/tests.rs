//! The gateway end to end, with an account list and an upstream that are stand-ins.

use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_ml::model_caps::{caps_for, Reasoning};

use crate::http::Request;
use crate::log::CallLog;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{bind, Accounts, Gateway, ModelInfo};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

const KEY: &str = "sk-upstream-secret-key";

pub(crate) struct Fake {
    pub(crate) private_mode: bool,
    /// What the person chose for `cloud`.
    pub(crate) cloud: Sharing,
    pub(crate) lane: Option<&'static str>,
}

const PICKED: yantrik_ml::model_caps::Effort = yantrik_ml::model_caps::Effort::Medium;

impl Accounts for Fake {
    fn models(&self) -> Vec<ModelInfo> {
        vec![
            ModelInfo { id: "cloud/gpt-oss-120b".into(), account: "cloud".into(), name: "gpt-oss-120b".into(), caps: caps_for("groq", "gpt-oss-120b", None, None), local: false, forwards: false, sharing: self.cloud, unasked: false },
            ModelInfo { id: "home/qwen3:8b".into(), account: "home".into(), name: "qwen3:8b".into(), caps: caps_for("ollama", "qwen3:8b", None, None), local: true, forwards: false, sharing: Sharing::Share, unasked: false },
        ]
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let (base, local, reasoning) = match account {
            "cloud" => ("https://cloud.example/v1", false, Reasoning::OpenAiEffort),
            "home" => ("http://127.0.0.1:11434/v1", true, Reasoning::OllamaThink { levels: false }),
            "elsewhere" => ("https://elsewhere.example/v1", false, Reasoning::None),
            // Anthropic's own OpenAI-compatible endpoint: Claude's thinking budget is its knob.
            "anthropic" => ("https://api.anthropic.example/v1", false, Reasoning::AnthropicBudget),
            // An endpoint the person typed, serving a Qwen3: it may be a hosted service that answers
            // 400 to the template switch.
            "typed" => ("https://typed.example/v1", false, Reasoning::ChatTemplateThinking),
            _ => return Err(Refusal::new(404, "account_not_found", format!("There is no account `{account}`."))),
        };
        Ok(Target {
            account: account.into(),
            model: model.into(),
            base_url: base.into(),
            key: (!local).then(|| KEY.to_string()),
            efforts: reasoning.efforts(),
            reasoning,
            local,
            // What the shell tells the gateway: Ollama's cloud models run elsewhere.
            forwards: local && crate::asked::forwards_by_name(model),
            unasked: false,
            sharing: if local { Sharing::Share } else { self.cloud },
            provider: format!("{account} provider"), tight: false, way: Default::default(),
        })
    }
    fn private_mode(&self) -> bool {
        self.private_mode
    }
    fn effort_for(&self, harness: &str, model: &str) -> Option<yantrik_ml::model_caps::Effort> {
        (harness == "pi" && model == "cloud/gpt-oss-120b").then_some(PICKED)
    }
    fn picked_model(&self, harness: &str) -> Result<String, Refusal> {
        if harness == "pi" {
            return Ok("home/qwen3:8b".to_string());
        }
        if harness == "gone" {
            return Err(Refusal::new(404, "pick_gone", "Your pick, X, isn't offered by any of your accounts any more."));
        }
        Err(crate::server::no_pick())
    }
    fn private_lane(&self) -> Option<String> {
        self.lane.map(str::to_string)
    }
}

/// Records what it was sent and answers with `answer`.
#[derive(Default)]
pub(crate) struct Echo {
    sent: Mutex<Vec<(String, Option<String>, Value)>>,
    answer: Mutex<(u16, String, String)>,
}

impl Echo {
    pub(crate) fn sent(&self) -> Vec<(String, Option<String>, Value)> {
        self.sent.lock().unwrap().clone()
    }
}

impl Upstream for Echo {
    fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        self.sent.lock().unwrap().push((base_url.to_string(), key.map(str::to_string), serde_json::from_slice(body).unwrap()));
        let (status, ctype, body) = self.answer.lock().unwrap().clone();
        Ok(Reply { status, content_type: ctype, retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(body.into_bytes())) })
    }
}

pub(crate) fn gateway(private_mode: bool) -> (Arc<Gateway>, Arc<Echo>, String, String) {
    gateway_with(Fake { private_mode, cloud: Sharing::Off, lane: None })
}

pub(crate) fn gateway_with(fake: Fake) -> (Arc<Gateway>, Arc<Echo>, String, String) {
    let tokens = Arc::new(Tokens::in_memory());
    let pi = mint().unwrap();
    let mind = mint().unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let echo = Arc::new(Echo::default());
    *echo.answer.lock().unwrap() = (200, "application/json".into(), json!({"choices": [{"message": {"content": "hello"}}], "usage": {"prompt_tokens": 12, "completion_tokens": 3}}).to_string());
    let g = Arc::new(Gateway {
        tokens,
        accounts: Arc::new(fake),
        upstream: echo.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    });
    (g, echo, pi, mind)
}

pub(crate) fn request(method: &str, path: &str, token: Option<&str>, body: Value) -> Request {
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if let Some(t) = token {
        headers.push(("Authorization".into(), format!("Bearer {t}")));
    }
    Request { method: method.into(), path: path.into(), headers, body: body.to_string().into_bytes() }
}

/// The status and the body of what the gateway wrote.
pub(crate) fn answer(g: &Gateway, req: &Request) -> (u16, String) {
    let mut out = Vec::new();
    g.respond(req, &mut out);
    let text = String::from_utf8(out).unwrap();
    let status = text.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (status, body)
}

#[test]
fn a_wrong_or_missing_token_is_refused_before_anything_else() {
    let (g, echo, _, _) = gateway(false);
    let chat = json!({"model": "cloud/gpt-oss-120b", "messages": []});
    for token in [None, Some("ygw-0000"), Some("sk-not-ours"), Some(&*format!("ygw-{}", "0".repeat(64)))] {
        let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", token, chat.clone()));
        assert_eq!(status, 401, "{token:?}");
        assert!(body.contains("invalid_token"));
    }
    assert!(echo.sent.lock().unwrap().is_empty(), "nothing went upstream");
    assert_eq!(answer(&g, &request("GET", "/v1/models", None, json!({}))).0, 401);
}

#[test]
fn whoami_names_the_tokens_own_harness_and_nothing_without_one() {
    let (g, _, pi, mind) = gateway(false);
    let (status, body) = answer(&g, &request("GET", "/v1/whoami", Some(&mind), json!({})));
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"harness": "mind"}), "only the harness id");
    let (status, body) = answer(&g, &request("GET", "/v1/whoami", Some(&pi), json!({})));
    assert_eq!((status, serde_json::from_str::<Value>(&body).unwrap()), (200, json!({"harness": "pi"})));
    for token in [None, Some("ygw-0000"), Some(&*format!("ygw-{}", "0".repeat(64)))] {
        assert_eq!(answer(&g, &request("GET", "/v1/whoami", token, json!({}))).0, 401, "{token:?}");
    }
    assert_eq!(answer(&g, &request("POST", "/v1/whoami", Some(&mind), json!({}))).0, 405);
}

#[test]
fn each_harness_has_its_own_token_and_a_new_one_replaces_the_old() {
    let tokens = Tokens::in_memory();
    let first = mint().unwrap();
    let second = mint().unwrap();
    assert_ne!(first, second);
    assert_eq!(first.len(), 4 + 64);
    tokens.register(&first, Grant { harness: "pi".into(), private_context: false }).unwrap();
    tokens.register(&mint().unwrap(), Grant { harness: "hermes".into(), private_context: false }).unwrap();
    assert_eq!(tokens.verify(&first).unwrap().harness, "pi");
    tokens.register(&second, Grant { harness: "pi".into(), private_context: false }).unwrap();
    assert!(tokens.verify(&first).is_none(), "one token per harness");
    assert_eq!(tokens.verify(&second).unwrap().harness, "pi");
    assert!(tokens.revoke("pi").unwrap());
    assert!(tokens.verify(&second).is_none(), "Revert stops it");
    assert_eq!(tokens.harnesses(), ["hermes"]);
    assert!(tokens.register("not-a-token", Grant { harness: "x".into(), private_context: false }).is_err());
}

#[test]
fn a_token_issued_without_private_context_is_marked_as_carrying_it() {
    let tokens = Tokens::in_memory();
    let t = mint().unwrap();
    tokens.register(&t, Grant { harness: "pi".into(), private_context: false }).unwrap();
    assert_eq!(tokens.mark_all_private().unwrap(), 1);
    assert!(tokens.verify(&t).unwrap().private_context);
    assert_eq!(tokens.mark_all_private().unwrap(), 0);
}

#[test]
fn a_token_another_process_wrote_is_accepted_and_kept() {
    let dir = std::env::temp_dir().join(format!("gw-tokens-shared-{}", std::process::id()));
    let path = dir.join("tokens.json");
    let shell = Tokens::open(&path);
    let mind = mint().unwrap();
    shell.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    // `yantrik-ui --wire-model hermes`, another process, while the shell runs. Its write lands
    // in a later second than the shell's, as it would.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let hermes = mint().unwrap();
    Tokens::open(&path).register(&hermes, Grant { harness: "hermes".into(), private_context: true }).unwrap();
    assert_eq!(shell.verify(&hermes).unwrap().harness, "hermes", "the shell reads what was wired");
    // And the shell's next change keeps it.
    shell.register(&mint().unwrap(), Grant { harness: "pi".into(), private_context: true }).unwrap();
    assert!(Tokens::open(&path).verify(&hermes).is_some());
    assert!(shell.verify(&mind).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_grant_in_the_file_cannot_say_it_carries_no_private_context() {
    // The file is writable by anything running as the person: a grant there marked as carrying
    // no private context would send a call past the person's Share / Private lane / Off choice.
    let dir = std::env::temp_dir().join(format!("gw-tokens-forged-{}", std::process::id()));
    let path = dir.join("tokens.json");
    let shell = Tokens::open(&path);
    shell.register(&mint().unwrap(), Grant { harness: "mind".into(), private_context: true }).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let forged = mint().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    let d: String = <sha2::Sha256 as sha2::Digest>::digest(forged.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    file["tokens"][d] = json!({"harness": "hermes", "private_context": false});
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(shell.verify(&forged).unwrap().private_context, "read again, and held to the person's choice");
    assert!(Tokens::open(&path).verify(&forged).unwrap().private_context, "and at a restart");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_token_another_process_revoked_stops_at_once() {
    let dir = std::env::temp_dir().join(format!("gw-tokens-revoked-{}", std::process::id()));
    let path = dir.join("tokens.json");
    let shell = Tokens::open(&path);
    let hermes = mint().unwrap();
    shell.register(&hermes, Grant { harness: "hermes".into(), private_context: true }).unwrap();
    assert!(shell.verify(&hermes).is_some());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(Tokens::open(&path).revoke("hermes").unwrap());
    assert!(shell.verify(&hermes).is_none(), "a token found before is not kept after it was withdrawn");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_token_file_holds_hashes_never_tokens() {
    let dir = std::env::temp_dir().join(format!("gw-tokens-{}", std::process::id()));
    let path = dir.join("tokens.json");
    let t = mint().unwrap();
    Tokens::open(&path).register(&t, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(&t[4..]), "{text}");
    assert_eq!(Tokens::open(&path).verify(&t).unwrap().harness, "pi", "a restart keeps it");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_call_goes_to_the_account_with_its_key_and_the_harness_never_sees_it() {
    let (g, echo, pi, _) = gateway(false);
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "cloud/gpt-oss-120b", "effort": "high", "messages": [{"role": "user", "content": "secret plans"}]})));
    assert_eq!(status, 200);
    assert!(body.contains("hello") && !body.contains(KEY));
    let sent = echo.sent.lock().unwrap();
    let (base, key, upstream) = &sent[0];
    assert_eq!(base, "https://cloud.example/v1");
    assert_eq!(key.as_deref(), Some(KEY));
    assert_eq!(upstream["model"], "gpt-oss-120b");
    assert_eq!(upstream["reasoning_effort"], "high");
    let call = g.log.last_for("pi").unwrap();
    assert_eq!((call.account.as_str(), call.model.as_str(), call.effort.as_deref()), ("cloud", "gpt-oss-120b", Some("high")));
    assert_eq!((call.prompt_tokens, call.completion_tokens), (12, 3));
    let logged = serde_json::to_string(&call).unwrap();
    assert!(!logged.contains("secret plans") && !logged.contains("hello") && !logged.contains(KEY), "{logged}");
}

#[test]
fn a_stream_passes_through_as_it_comes_and_its_usage_is_counted() {
    let (g, echo, pi, _) = gateway(false);
    let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":1}}\n\ndata: [DONE]\n\n";
    *echo.answer.lock().unwrap() = (200, "text/event-stream".into(), stream.into());
    let mut out = Vec::new();
    g.respond(&request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "home/qwen3:8b", "stream": true, "effort": "easy"})), &mut out);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Content-Type: text/event-stream") && text.ends_with(stream));
    let sent = &echo.sent.lock().unwrap()[0].2;
    assert_eq!(sent["think"], false, "easy on a think-switch model is thinking off");
    assert_eq!(sent["stream_options"]["include_usage"], true);
    let call = g.log.last_for("pi").unwrap();
    assert_eq!((call.prompt_tokens, call.completion_tokens), (5, 1));
}

#[test]
fn private_context_off_refuses_and_names_the_fix() {
    let (g, echo, pi, mind) = gateway(false);
    let ask = |t: &str, model: &str| answer(&g, &request("POST", "/v1/chat/completions", Some(t), json!({"model": model, "messages": []})));
    let (status, body) = ask(&mind, "cloud/gpt-oss-120b");
    assert_eq!(status, 403);
    assert!(body.contains("private_context_not_shared"));
    assert!(body.contains("Set up a private lane, or allow sharing with cloud provider in AI accounts"), "{body}");
    assert_eq!(ask(&mind, "home/qwen3:8b").0, 200, "a local account keeps it on this network");
    assert_eq!(ask(&pi, "cloud/gpt-oss-120b").0, 200, "a harness that sends none may use any account");
    assert_eq!(echo.sent.lock().unwrap().len(), 2, "the refused call never left");
    assert_eq!(g.log.recent().iter().filter(|c| c.outcome == "private_context_not_shared").count(), 1, "and was logged");
    // The mind is listed only what it may use.
    let (_, models) = answer(&g, &request("GET", "/v1/models", Some(&mind), json!({})));
    let ids: Vec<String> = serde_json::from_str::<Value>(&models).unwrap()["data"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, ["picked", "home/qwen3:8b"]);
    let (_, models) = answer(&g, &request("GET", "/v1/models", Some(&pi), json!({})));
    let v: Value = serde_json::from_str(&models).unwrap();
    assert_eq!(v["data"].as_array().unwrap().len(), 3);
    assert_eq!(v["data"][0]["yantrik"]["picked"], "home/qwen3:8b");
    assert_eq!(v["data"][1]["yantrik"]["efforts"], json!(["easy", "medium", "high"]));
    assert!(!models.contains(KEY));
}

#[test]
fn shared_private_context_goes_to_the_account_unchanged() {
    let (g, echo, _, mind) = gateway_with(Fake { private_mode: false, cloud: Sharing::Share, lane: Some("home/qwen3:8b") });
    let body = json!({"model": "cloud/gpt-oss-120b", "messages": [{"role": "user", "content": "you live in Pune"}]});
    assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), body)).0, 200);
    let sent = echo.sent.lock().unwrap();
    assert_eq!(sent[0].0, "https://cloud.example/v1");
    assert_eq!(sent[0].2["messages"][0]["content"], "you live in Pune", "nothing stripped");
    let call = g.log.last_for("mind").unwrap();
    assert_eq!((call.account.as_str(), call.lane_for.as_deref()), ("cloud", None));
}

#[test]
fn history_follows_the_resolved_pick_but_does_not_cross_into_a_private_lane() {
    let (g, echo, pi, mind) = gateway_with(Fake { private_mode: false, cloud: Sharing::Lane, lane: Some("home/qwen3:8b") });
    let prior = json!({"role":"assistant","content":"prior","reasoning_content":"a","reasoning":"b"});
    for (token, model) in [(&pi, "picked"), (&mind, "cloud/gpt-oss-120b")] {
        let body = json!({"model":model, "messages":[prior, {"role":"user","content":"hi"}]});
        assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(token), body)).0, 200);
    }
    let sent = echo.sent.lock().unwrap();
    assert_eq!(sent[0].2["messages"][0], prior);
    assert_eq!(sent[1].2["messages"][0], json!({"role":"assistant","content":"prior"}));
}

#[test]
fn the_private_lane_answers_calls_that_carry_private_context_and_the_log_says_so() {
    let (g, echo, pi, mind) = gateway_with(Fake { private_mode: false, cloud: Sharing::Lane, lane: Some("home/qwen3:8b") });
    let ask = |t: &str| answer(&g, &request("POST", "/v1/chat/completions", Some(t), json!({"model": "cloud/gpt-oss-120b", "messages": []})));
    assert_eq!(ask(&mind).0, 200);
    {
        let sent = echo.sent.lock().unwrap();
        assert_eq!((sent[0].0.as_str(), sent[0].1.as_deref()), ("http://127.0.0.1:11434/v1", None), "to the lane, with no cloud key");
        assert_eq!(sent[0].2["model"], "qwen3:8b");
    }
    let call = g.log.last_for("mind").unwrap();
    assert_eq!((call.account.as_str(), call.model.as_str()), ("home", "qwen3:8b"), "the log names who answered");
    assert_eq!(call.lane_for.as_deref(), Some("cloud/gpt-oss-120b"));
    // A call without private context still goes to the account.
    assert_eq!(ask(&pi).0, 200);
    assert_eq!(echo.sent.lock().unwrap()[1].0, "https://cloud.example/v1");
    assert_eq!(g.log.last_for("pi").unwrap().lane_for, None);
    // Listed, since the lane answers them.
    let (_, models) = answer(&g, &request("GET", "/v1/models", Some(&mind), json!({})));
    assert!(models.contains("cloud/gpt-oss-120b"));
}

#[test]
fn a_private_lane_that_is_missing_or_not_local_refuses_with_the_fix_and_sends_nothing() {
    for lane in [None, Some("elsewhere/big"), Some("not a model")] {
        let (g, echo, _, mind) = gateway_with(Fake { private_mode: false, cloud: Sharing::Lane, lane });
        let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), json!({"model": "cloud/gpt-oss-120b"})));
        assert_eq!(status, 403, "{lane:?}");
        assert!(body.contains("private_context_not_shared") && body.contains("Set up a private lane"), "{body}");
        assert!(echo.sent.lock().unwrap().is_empty(), "{lane:?}: nothing left");
    }
}

#[test]
fn private_mode_refuses_every_cloud_call_whatever_the_sharing() {
    for cloud in [Sharing::Share, Sharing::Lane, Sharing::Off] {
        let (g, echo, pi, mind) = gateway_with(Fake { private_mode: true, cloud, lane: Some("home/qwen3:8b") });
        for t in [&pi, &mind] {
            let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(t), json!({"model": "cloud/gpt-oss-120b"})));
            assert_eq!(status, 403);
            assert!(body.contains("private_mode"));
        }
        assert!(echo.sent.lock().unwrap().is_empty());
    }
}

#[test]
fn private_mode_sends_nothing_off_this_network() {
    let (g, echo, pi, _) = gateway(true);
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "cloud/gpt-oss-120b"})));
    assert_eq!(status, 403);
    assert!(body.contains("private_mode"));
    assert!(echo.sent.lock().unwrap().is_empty());
}

#[test]
fn unknown_models_web_pages_and_other_paths_are_refused_with_a_reason() {
    let (g, _, pi, _) = gateway(false);
    let (s, b) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "gpt-4o"})));
    assert_eq!(s, 404);
    assert!(b.contains("<account>/<model>"));
    assert_eq!(answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "nobody/x"}))).0, 404);
    assert_eq!(answer(&g, &request("GET", "/v1/chat/completions", Some(&pi), json!({}))).0, 405);
    assert_eq!(answer(&g, &request("GET", "/admin", Some(&pi), json!({}))).0, 404);
    let mut from_page = request("GET", "/v1/models", Some(&pi), json!({}));
    from_page.headers.push(("Origin".into(), "https://evil.example".into()));
    assert_eq!(answer(&g, &from_page).0, 403);
}

#[test]
fn it_listens_on_loopback_only_and_answers_over_a_real_socket() {
    for addr in ["0.0.0.0:0", "192.168.1.5:0", "[::]:0", "localhost:7460"] {
        assert!(bind(addr).is_err(), "{addr}");
    }
    assert_eq!(crate::ADDR, format!("127.0.0.1:{}", crate::PORT));
    let listener = bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (g, _, pi, _) = gateway(false);
    std::thread::spawn(move || g.serve(listener));
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {pi}\r\n\r\n").unwrap();
    let mut text = String::new();
    s.read_to_string(&mut text).unwrap();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.contains("cloud/gpt-oss-120b"));
}

#[test]
fn usage_is_read_from_a_body_or_the_end_of_a_stream() {
    use crate::server::usage;
    assert_eq!(usage(br#"{"usage":{"prompt_tokens":7,"completion_tokens":2}}"#), Some((7, 2)));
    assert_eq!(usage(b"data: {\"x\":1}\n\ndata: {\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":9}}\n\ndata: [DONE]\n"), Some((1, 9)));
    assert_eq!(usage(b"data: {\"x\":1}\n"), None);
    let cached = br#"data: {"usage":{"prompt_tokens":1614,"completion_tokens":8,"prompt_tokens_details":{"cached_tokens":1536}}}"#;
    assert_eq!((usage(cached), crate::usage::cached(cached), crate::usage::cached(b"{}")), (Some((1614, 8)), 1536, 0));
}

#[test]
fn the_effort_picked_for_a_mind_applies_when_its_request_names_none() {
    let (g, echo, pi, _) = gateway(false);
    answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "cloud/gpt-oss-120b"})));
    answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "cloud/gpt-oss-120b", "effort": "high"})));
    let sent = echo.sent.lock().unwrap();
    assert_eq!(sent[0].2["reasoning_effort"], "medium", "the picker's choice, for a harness that sends none");
    assert_eq!(sent[1].2["reasoning_effort"], "high", "a request's own word wins");
}

#[test]
fn picked_is_the_model_the_person_picked_for_that_mind_at_each_call() {
    let (g, echo, pi, mind) = gateway(false);
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), json!({"model": "picked"})));
    assert_eq!(status, 200);
    assert_eq!(echo.sent.lock().unwrap()[0].2["model"], "qwen3:8b");
    assert_eq!(g.log.last_for("pi").unwrap().account, "home");
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), json!({"model": "picked"})));
    assert_eq!(status, 404, "nothing picked for it: said, not guessed");
    assert!(body.contains("pick one in the ask bar"));
}

#[test]
fn a_pick_that_has_gone_with_no_default_is_refused_in_the_sentence_that_says_so() {
    let (g, echo, _, _) = gateway(false);
    let gone = mint().unwrap();
    g.tokens.register(&gone, Grant { harness: "gone".into(), private_context: false }).unwrap();
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&gone), json!({"model": "picked"})));
    assert_eq!(status, 404);
    assert!(body.contains("pick_gone") && body.contains("isn't offered by any of your accounts any more"), "{body}");
    assert!(echo.sent.lock().unwrap().is_empty(), "nothing was sent anywhere");
}

#[test]
fn a_host_that_is_not_loopback_is_refused_so_a_rebound_page_gets_nothing() {
    let (g, _, pi, _) = gateway(false);
    for (host, status) in [("127.0.0.1:7460", 200), ("localhost:7460", 200), ("127.0.0.1", 200), ("[::1]:7460", 200), ("evil.example:7460", 403), ("127.0.0.1.evil.example", 403), ("localhost.evil.example:7460", 403)] {
        let mut req = request("GET", "/v1/models", Some(&pi), json!({}));
        req.headers.push(("Host".into(), host.into()));
        assert_eq!(answer(&g, &req).0, status, "{host}");
    }
}

/// Counts what is read from it.
struct Counted<R> {
    inner: R,
    read: Arc<Mutex<usize>>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        *self.read.lock().unwrap() += n;
        Ok(n)
    }
}

#[test]
fn a_header_that_never_ends_is_refused_without_being_read_whole() {
    let mut endless = b"GET /v1/models HTTP/1.1\r\nX-Pad: ".to_vec();
    endless.extend(std::iter::repeat(b'a').take(8 * 1024 * 1024));
    let read = Arc::new(Mutex::new(0));
    let got = crate::http::read_request(Counted { inner: Cursor::new(endless), read: read.clone() });
    assert_eq!(got.unwrap_err().0, 431);
    assert!(*read.lock().unwrap() <= 64 * 1024, "read {} bytes of an endless header", read.lock().unwrap());
    let mut endless_line = b"GET /".to_vec();
    endless_line.extend(std::iter::repeat(b'a').take(8 * 1024 * 1024));
    assert_eq!(crate::http::read_request(Cursor::new(endless_line)).unwrap_err().0, 431);
}

#[test]
fn a_request_that_drips_in_is_cut_off_at_its_deadline() {
    let listener = bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (g, _, _, _) = gateway(false);
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let started = std::time::Instant::now();
        g.handle_within(stream, std::time::Duration::from_millis(400));
        started.elapsed()
    });
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "GET /v1/models HTTP/1.1\r\n").unwrap();
    // One byte every 50 ms: never quiet long enough for a per-read timeout.
    for _ in 0..60 {
        if s.write_all(b"a").is_err() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let took = served.join().unwrap();
    assert!(took < std::time::Duration::from_secs(2), "held for {took:?}");
}

#[test]
fn connections_past_the_limit_are_closed_unread() {
    let listener = bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (g, _, _, _) = gateway(false);
    std::thread::spawn(move || g.serve(listener));
    // Every slot held by a connection that says nothing.
    let held: Vec<_> = (0..crate::server::MAX_CONNECTIONS).map(|_| std::net::TcpStream::connect(addr).unwrap()).collect();
    let mut extra = std::net::TcpStream::connect(addr).unwrap();
    extra.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut buf = [0u8; 16];
    assert_eq!(extra.read(&mut buf).unwrap(), 0, "closed at once, not served");
    drop(held);
}

/// Answers 400 to any body carrying the template switch, and 200 otherwise.
#[derive(Default)]
struct RefusesTheSwitch {
    sent: Mutex<Vec<Value>>,
}

impl Upstream for RefusesTheSwitch {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let v: Value = serde_json::from_slice(body).unwrap();
        let refuse = v.get("chat_template_kwargs").is_some();
        self.sent.lock().unwrap().push(v);
        let (status, text) = if refuse {
            (400, json!({"error": {"message": "Unrecognized request argument supplied: chat_template_kwargs"}}).to_string())
        } else {
            (200, json!({"choices": [{"message": {"content": "hi"}}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}).to_string())
        };
        Ok(Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

#[test]
fn a_server_that_refuses_the_template_switch_is_asked_again_without_it_and_never_sent_it_again() {
    let tokens = Arc::new(Tokens::in_memory());
    let pi = mint().unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let upstream = Arc::new(RefusesTheSwitch::default());
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream: upstream.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    let ask = json!({"model": "typed/qwen3.5:27b", "effort": "easy", "messages": [{"role": "user", "content": "hi"}]});
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), ask.clone()));
    assert_eq!(status, 200, "the person gets the answer, not the 400");
    {
        let sent = upstream.sent.lock().unwrap();
        assert_eq!(sent.len(), 2, "asked once with the switch and once without");
        assert_eq!(sent[0]["chat_template_kwargs"], json!({"enable_thinking": false}));
        assert!(sent[1].get("chat_template_kwargs").is_none(), "{}", sent[1]);
    }
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), ask));
    assert_eq!(status, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 3, "the account is remembered: one call, no retry");
    assert!(sent[2].get("chat_template_kwargs").is_none(), "and never sent the switch again: {}", sent[2]);
}

/// Answers 400 to everything: a request that is wrong for some other reason.
struct RefusesEverything(Mutex<usize>);

impl Upstream for RefusesEverything {
    fn chat(&self, _base_url: &str, _key: Option<&str>, _body: &[u8]) -> Result<Reply, Unreachable> {
        *self.0.lock().unwrap() += 1;
        let text = json!({"error": {"message": "context length exceeded"}}).to_string();
        Ok(Reply { status: 400, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

#[test]
fn a_400_for_another_reason_leaves_the_switch_on() {
    let tokens = Arc::new(Tokens::in_memory());
    let pi = mint().unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream: Arc::new(RefusesEverything(Mutex::new(0))),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    let ask = json!({"model": "typed/qwen3.5:27b", "effort": "easy", "messages": [{"role": "user", "content": "hi"}]});
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), ask));
    assert_eq!(status, 400, "the upstream's own refusal reaches the caller");
    assert!(g.template_refused.lock().unwrap().is_empty(), "the switch was not the difference, so it is not remembered");
}

/// What Anthropic's OpenAI-compatible endpoint answered for claude-sonnet-5-5 (VM 542, 16 Oct 2026).
pub(crate) const TEMPERATURE_DEPRECATED: &str = r#"{"error":{"code":"invalid_request_error","message":"`temperature` is deprecated for this model."}}"#;

/// Answers that 400 to any body carrying `temperature`, and a stream or a body otherwise.
#[derive(Default)]
struct RefusesTemperature {
    sent: Mutex<Vec<Value>>,
}

impl Upstream for RefusesTemperature {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let v: Value = serde_json::from_slice(body).unwrap();
        let refuse = v.get("temperature").is_some();
        let stream = v["stream"] == true;
        self.sent.lock().unwrap().push(v);
        let (status, ctype, text) = if refuse {
            (400, "application/json", TEMPERATURE_DEPRECATED.to_string())
        } else if stream {
            let usage = json!({"choices": [], "usage": {"prompt_tokens": 9, "completion_tokens": 2}});
            (200, "text/event-stream", format!("data: {}\n\ndata: {usage}\n\ndata: [DONE]\n\n", json!({"choices": [{"delta": {"content": "hi"}}]})))
        } else {
            (200, "application/json", json!({"choices": [{"message": {"content": "hi"}}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}).to_string())
        };
        Ok(Reply { status, content_type: ctype.into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

fn refusing_temperature() -> (Gateway, Arc<RefusesTemperature>, String) {
    let tokens = Arc::new(Tokens::in_memory());
    let mind = mint().unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let upstream = Arc::new(RefusesTemperature::default());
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

/// What the Mind's GenericOpenAI client sends.
fn mind_body(model: &str, stream: bool) -> Value {
    json!({"model": model, "messages": [{"role": "user", "content": "hi"}], "temperature": 0.7, "stream": stream})
}

#[test]
fn a_model_that_refuses_temperature_is_asked_again_without_it_and_never_sent_it_again() {
    for stream in [false, true] {
        let (g, upstream, mind) = refusing_temperature();
        // An account whose caps say nothing of temperature: only the provider's 400 can tell.
        let ask = mind_body("elsewhere/claude-sonnet-5-5", stream);
        let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask.clone()));
        assert_eq!(status, 200, "the Mind gets the answer, not the 400 (stream: {stream}): {body}");
        assert!(body.contains("hi"), "{body}");
        {
            let sent = upstream.sent.lock().unwrap();
            assert_eq!(sent.len(), 2, "asked once with temperature and once without (stream: {stream})");
            assert_eq!(sent[0]["temperature"], 0.7);
            assert!(sent[1].get("temperature").is_none(), "{}", sent[1]);
            assert_eq!(sent[1]["messages"], sent[0]["messages"], "nothing else changed");
            assert_eq!(sent[1]["stream"], stream);
        }
        let first = g.log.last_for("mind").unwrap();
        assert_eq!((first.status, first.dropped.clone()), (200, vec!["temperature".to_string()]), "the log says what was dropped");
        let line = serde_json::to_string(&first).unwrap();
        assert!(line.contains(r#""dropped":["temperature"]"#) && !line.contains("0.7") && !line.contains(KEY), "{line}");

        let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), ask));
        assert_eq!(status, 200);
        let sent = upstream.sent.lock().unwrap();
        assert_eq!(sent.len(), 3, "the model is remembered: one call, no retry (stream: {stream})");
        assert!(sent[2].get("temperature").is_none(), "and never sent it again: {}", sent[2]);
        assert_eq!(g.log.last_for("mind").unwrap().dropped, vec!["temperature".to_string()]);
    }
}

#[test]
fn the_refusal_is_remembered_for_that_model_alone() {
    let (g, upstream, mind) = refusing_temperature();
    answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), mind_body("elsewhere/claude-sonnet-5-5", false)));
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), mind_body("elsewhere/other-model", false)));
    assert_eq!(status, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 4, "another model on the same account is tried with its temperature first");
    assert_eq!(sent[2]["temperature"], 0.7);
}

#[test]
fn claude_five_on_anthropics_endpoint_is_sent_no_temperature_from_the_first_call() {
    let (g, upstream, mind) = refusing_temperature();
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), mind_body("anthropic/claude-sonnet-5-5", true)));
    assert_eq!(status, 200);
    let sent = upstream.sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "no 400 to retry: the caps knew");
    assert!(sent[0].get("temperature").is_none(), "{}", sent[0]);
    assert_eq!(g.log.last_for("mind").unwrap().dropped, vec!["temperature".to_string()]);
}

#[test]
fn a_400_that_names_no_refused_parameter_reaches_the_caller_whole_and_keeps_temperature() {
    let tokens = Arc::new(Tokens::in_memory());
    let mind = mint().unwrap();
    tokens.register(&mind, Grant { harness: "mind".into(), private_context: true }).unwrap();
    let calls = Arc::new(RefusesEverything(Mutex::new(0)));
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream: calls.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    let (status, body) = answer(&g, &request("POST", "/v1/chat/completions", Some(&mind), mind_body("elsewhere/claude-sonnet-5-5", false)));
    assert_eq!(status, 400);
    assert!(body.contains("context length exceeded"), "the upstream's body is passed on as it was: {body}");
    assert_eq!(*calls.0.lock().unwrap(), 1, "no retry");
    assert!(g.params_refused.lock().unwrap().is_empty());
    assert!(g.log.last_for("mind").unwrap().dropped.is_empty());
}

/// Answers 400 naming the first key it does not know, as OpenAI-compatible servers do, and the
/// temperature refusal to a body that carries it.
pub(crate) struct EchoesUnknownKeys(Mutex<usize>);

impl Upstream for EchoesUnknownKeys {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        *self.0.lock().unwrap() += 1;
        let v: Value = serde_json::from_slice(body).unwrap();
        let known = ["model", "messages", "temperature", "stream", "stream_options"];
        let unknown = v.as_object().unwrap().keys().find(|k| !known.contains(&k.as_str())).cloned();
        let text = match unknown {
            Some(k) => json!({"error": {"message": format!("Unrecognized request argument supplied: {k}")}}).to_string(),
            None if v.get("temperature").is_some() => TEMPERATURE_DEPRECATED.to_string(),
            None => return Ok(Reply { status: 200, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(b"{}".to_vec())) }),
        };
        Ok(Reply { status: 400, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(text.into_bytes())) })
    }
}

fn with_upstream(upstream: Arc<dyn Upstream>) -> (Gateway, String) {
    let tokens = Arc::new(Tokens::in_memory());
    let pi = mint().unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let g = Gateway {
        tokens,
        accounts: Arc::new(Fake { private_mode: false, cloud: Sharing::Share, lane: None }),
        upstream,
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(), health: Default::default(), holds: Default::default(),
        ahead: Default::default(),
    };
    (g, pi)
}

#[test]
fn a_key_a_caller_makes_up_is_left_out_so_the_upstream_cannot_echo_it_to_make_the_gateway_drop_temperature() {
    for key in ["x temperature", "x. temperature is not supported"] {
        let calls = Arc::new(EchoesUnknownKeys(Mutex::new(0)));
        let (g, pi) = with_upstream(calls.clone());
        let ask = json!({"model": "elsewhere/claude-sonnet-5-5", "messages": [], "temperature": 0.7, key: 1});
        let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), ask));
        // The made-up key is not on the safe list: it never reaches the upstream, which then has only the model's own refusal of temperature to give.
        assert_eq!(status, 200, "{key}");
        assert_eq!(*calls.0.lock().unwrap(), 2, "one refusal of temperature, one send without it: {key}");
        // Its name is the caller's text, so the log only counts it.
        assert_eq!(g.log.last_for("pi").unwrap().dropped, vec!["and 1 unknown".to_string(), "temperature".to_string()], "{key}");
    }
}

#[test]
fn a_retry_that_still_fails_is_not_remembered() {
    // Refuses temperature, and every other request too.
    struct StillRefuses(Mutex<Vec<Value>>);
    impl Upstream for StillRefuses {
        fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
            self.0.lock().unwrap().push(serde_json::from_slice(body).unwrap());
            Ok(Reply { status: 400, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(Cursor::new(TEMPERATURE_DEPRECATED.as_bytes().to_vec())) })
        }
    }
    let upstream = Arc::new(StillRefuses(Mutex::new(Vec::new())));
    let (g, pi) = with_upstream(upstream.clone());
    let (status, _) = answer(&g, &request("POST", "/v1/chat/completions", Some(&pi), mind_body("elsewhere/claude-sonnet-5-5", false)));
    assert_eq!(status, 400);
    let sent = upstream.0.lock().unwrap();
    assert_eq!(sent.len(), 2, "asked again once without it");
    assert!(sent[1].get("temperature").is_none());
    assert!(g.params_refused.lock().unwrap().is_empty(), "dropping it was not the difference, so nothing is remembered");
    assert_eq!(g.log.last_for("pi").unwrap().dropped, vec!["temperature".to_string()], "this call's log still says what it dropped");
}
