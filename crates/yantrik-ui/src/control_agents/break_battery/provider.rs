//! Real picked-model routing and response pump, with a scripted Upstream.
//! The shim speaks only the small SSE subset produced by this fixture.
use super::{Check, Script, MIND, TASK};
use crate::picker::choices::Choices;
use serde_json::{json, Value};
use std::{
    io::{self, Cursor, Read, Write},
    sync::{Arc, Mutex},
    time::Duration,
};
use yantrik_gateway::{
    http::Request,
    log::CallLog,
    tokens::mint,
    upstream::{Reply, Unreachable, Upstream},
    Accounts, Gateway, Grant, ModelInfo, Refusal, Sharing, Target, Tokens, PICKED,
};
use yantrik_harness::protocol;
use yantrik_ml::model_caps::{caps_for, Reasoning};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    Retry,
    Quota,
    TooLarge,
    Fallback,
    Unavailable,
    Stall,
    Reset,
    Between,
    During,
}
use Fault::*;
pub(super) mod recovery;
pub(super) mod stalled;

const FIRST: &str = "cloud/first";
const NEXT: &str = "home/second";

struct Provider {
    held: Option<recovery::Held>,
    fault: Fault,
    choices: Mutex<Choices>,
    calls: Mutex<Vec<Value>>,
}

impl Provider {
    fn pick(&self, id: &str) {
        self.choices.lock().unwrap().pick_model_for(self.mind(), id);
    }

    fn mind(&self) -> &'static str {
        self.held.as_ref().map_or(MIND, |h| h.name)
    }

    fn gateway(self: &Arc<Self>) -> (Gateway, String) {
        let tokens = Arc::new(Tokens::in_memory());
        let token = mint().unwrap();
        tokens
            .register(
                &token,
                Grant {
                    harness: self.mind().into(),
                    private_context: self.held.is_some(),
                },
            )
            .unwrap();
        (
            Gateway {
                tokens,
                accounts: self.clone(),
                upstream: self.clone(),
                log: Arc::new(CallLog::in_memory()),
                template_refused: Default::default(),
                params_refused: Default::default(),
                health: Default::default(),
                holds: Default::default(),
                ahead: Default::default(),
            },
            token,
        )
    }
}

impl Accounts for Provider {
    fn model_call(&self, harness: &str, user: Option<&str>, cancel: Arc<dyn Fn() + Send + Sync>)
        -> Result<Option<yantrik_gateway::server::ModelCall>, Refusal>
    {
        self.model_call_labelled(harness, user, None, cancel)
    }

    fn model_call_labelled(
        &self,
        harness: &str,
        user: Option<&str>,
        run: Option<u64>,
        cancel: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<yantrik_gateway::server::ModelCall>, Refusal> {
        let Some(held) = &self.held else { return Ok(None) };
        held.host.model_call_labelled(harness, user, run, cancel)
            .map(|r| r.map(|(agent, done)| (agent.0, done)))
            .map_err(|why| Refusal::new(409, "turn_unavailable", why))
    }

    fn goal_words(&self, cancel: &Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn Fn(&str) -> bool + Send>> {
        self.held.as_ref()?.host.goal_words(cancel)
    }

    fn run_in_flight(&self, harness: &str, run: u64) -> bool {
        self.held.as_ref().is_some_and(|held| held.host.run_in_flight(harness, run))
    }

    fn provider_retry(&self, offer: yantrik_gateway::server::ProviderOffer<'_>) -> Option<bool> {
        self.held.as_ref()?.host.wait_for_model_retry(
            offer.cancel, offer.line, offer.shorten, offer.send_window, offer.connected,
        )
    }

    fn asks_after_a_cut(&self) -> bool {
        self.held.is_some()
    }

    fn turn_of(&self, cancel: Option<&Arc<dyn Fn() + Send + Sync>>) -> Option<(u64, u32)> {
        self.held.as_ref()?.host.run_of(cancel?)
    }

    fn answer_cut(&self, cancel: &Arc<dyn Fn() + Send + Sync>, pressed: bool) -> bool {
        self.held.as_ref().is_some_and(|held| held.host.answer_cut(cancel, pressed))
    }

    fn note_tool_result(&self, cancel: &Arc<dyn Fn() + Send + Sync>) {
        if let Some(held) = &self.held {
            held.host.note_tool_result(cancel);
        }
    }

    fn models(&self) -> Vec<ModelInfo> {
        [FIRST, NEXT]
            .into_iter()
            .filter(|&id| id == FIRST || matches!(self.fault, Fallback | During | Between))
            .map(|id| {
                let (account, name) = id.split_once('/').unwrap();
                ModelInfo {
                    id: id.into(),
                    account: account.into(),
                    name: name.into(),
                    local: id == NEXT,
                    forwards: false,
                    caps: caps_for("ollama", name, None, None),
                    sharing: Sharing::Share,
                    unasked: false,
                }
            })
            .collect()
    }

    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let entry = self
            .models()
            .into_iter()
            .find(|m| m.account == account && m.name == model)
            .ok_or_else(|| Refusal::new(404, "no_model", "Unknown fixture model"))?;
        Ok(Target {
            account: entry.account,
            model: entry.name,
            local: entry.local,
            forwards: entry.forwards,
            unasked: entry.unasked,
            sharing: if self.held.as_ref().is_some_and(|h| h.blocked()) { Sharing::Off } else { entry.sharing },
            base_url: "https://fixture.invalid/v1".into(),
            key: None,
            reasoning: Reasoning::None,
            efforts: vec![],
            provider: "script".into(),
            tight: false,
            way: Default::default(),
        })
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn daily(&self, _: &str, _: &str) -> yantrik_gateway::budget::Daily {
        let mut daily = yantrik_gateway::budget::Daily::default();
        if self.held.as_ref().is_some_and(|h| h.exhausted()) {
            daily.requests = Some(0);
        }
        daily
    }
    fn picked_model(&self, harness: &str) -> Result<String, Refusal> {
        Ok(self.choices.lock().unwrap().of(harness).model)
    }
    fn private_lane(&self) -> Option<String> {
        (self.fault == Fallback).then(|| NEXT.into())
    }
    fn fall_to_lane(&self) -> bool {
        self.fault == Fallback
    }
    fn auto_switch(&self, _: &str) -> bool {
        false
    }
}

// A transfer can fail *after* HTTP 200 and a visible token.
struct Cut(Fault);
impl Read for Cut {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(if self.0 == Reset {
            io::ErrorKind::ConnectionReset
        } else {
            io::ErrorKind::TimedOut
        }
        .into())
    }
}

impl Upstream for Provider {
    fn wait(&self, _: Duration) {} // The gateway still decides whether to retry.
    fn chat(&self, _: &str, _: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let request: Value = serde_json::from_slice(body).unwrap();
        let mut calls = self.calls.lock().unwrap();
        assert!(calls.len() < 5, "unbounded request retry");
        calls.push(request.clone());
        let status = match self.fault {
            _ if self.held.as_ref().is_some_and(|h| h.recovers) && calls.len() == 2 => 200,
            Retry if calls.len() == 1 => 429,
            Quota => 429,
            TooLarge => 413,
            Unavailable => 503,
            Fallback if request["model"] == "first" => 503,
            _ => 200,
        };
        if status != 200 {
            return Ok(Reply {
                status,
                content_type: "application/json".into(),
                retry_after: (self.fault == Retry).then_some(Duration::from_secs(1)),
                observed: Default::default(),
                body: Box::new(Cursor::new(br#"{"error":{"message":"fixture refusal"}}"#)),
            });
        }
        let delta = |s: &str| format!("data: {}\n\n", json!({"choices":[{"delta":{"content":s}}]}));
        let first = Cursor::new(delta("Ready").into_bytes());
        // A press's one new send may be answered whole (the recovering row) or cut again (the permanent one).
        let again = self.held.as_ref().is_some_and(|h| h.recovers) && calls.len() == 2;
        let body: Box<dyn Read + Send> = match self.fault {
            Stall | Reset if !again => Box::new(first.chain(Cut(self.fault))),
            _ => Box::new(first.chain(Cursor::new(b"data: [DONE]\n\n"))),
        };
        Ok(Reply {
            status,
            content_type: "text/event-stream".into(),
            body,
            retry_after: None,
            observed: Default::default(),
        })
    }
}

// Feed the first token to Host *during* Gateway::respond. A mid-stream pick
// must take effect on this work, not just make the preference look different.
struct Stream<'a> {
    bytes: Vec<u8>,
    script: &'a Script,
    id: u64,
    provider: &'a Provider,
    saw_delta: bool,
}

impl Write for Stream<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if !self.saw_delta {
            let raw = String::from_utf8_lossy(&self.bytes);
            if let Some((_, body)) = raw.split_once("\r\n\r\n") {
                if let Some(data) = body
                    .strip_prefix("data: ")
                    .and_then(|s| s.split_once("\n\n"))
                {
                    let chunk: Value = serde_json::from_str(data.0).unwrap();
                    let delta = chunk["choices"][0]["delta"]["content"].as_str().unwrap();
                    self.script.chunk(self.id, delta);
                    self.saw_delta = true;
                    if self.provider.fault == During {
                        self.provider.pick(NEXT);
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn via_gateway(fault: Fault) -> Check {
    let mut s = Script::new();
    let p = Arc::new(Provider {
        held: None,
        fault,
        choices: Mutex::default(),
        calls: Mutex::default(),
    });
    p.pick(FIRST);
    let (g, token) = p.gateway();
    let agent = s.host.start_agent(MIND).unwrap();
    let mut history = Vec::new();
    let turns: &[&str] = if fault == Between {
        &["Say ready", TASK]
    } else {
        &[TASK]
    };
    let mut last = None;
    for &prompt in turns {
        let work = s.ask(agent.clone(), prompt);
        let id = work.job.turn_id;
        history.push(json!({"role":"user","content":work.job.text}));
        let request = Request {
            method: "POST".into(),
            path: "/v1/chat/completions".into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Authorization".into(), format!("Bearer {token}")),
            ],
            body: json!({"model":PICKED,"stream":true,"messages":history})
                .to_string()
                .into_bytes(),
        };
        let mut stream = Stream {
            bytes: vec![],
            script: &s,
            id,
            provider: &p,
            saw_delta: false,
        };
        g.respond(&request, &mut stream);
        stream.flush().unwrap();
        let raw = String::from_utf8(stream.bytes).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let status = head
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        if status != 200 {
            s.send(
                protocol::FAIL,
                json!({"turn_id":id,"error":format!("HTTP {status}")}),
            );
        } else if !body.lines().any(|l| l == "data: [DONE]") {
            assert!(stream.saw_delta, "cut before the first token");
            // A reset reports an error. The stalled adapter keeps polling but
            // never sends a terminal event, even after its read times out.
            if fault != Stall {
                s.send(
                    protocol::FAIL,
                    json!({"turn_id":id,"error":"stream cut before completion"}),
                );
            }
        } else if prompt != TASK {
            assert!(stream.saw_delta);
            s.send(protocol::COMPLETE, json!({"turn_id":id}));
            assert_eq!(s.state(id), super::RunState::Done);
            assert!(
                matches!(work.answer.try_recv(), Ok(yantrik_harness::Chunk::Text(t)) if t=="Ready")
            );
            history.push(json!({"role":"assistant","content":"Ready"}));
            p.pick(NEXT);
        } else {
            assert!(stream.saw_delta);
            s.finish(id);
        }
        last = Some(work);
    }
    let w = last.unwrap();
    let result = s.observe(&w);
    let calls = p.calls.lock().unwrap();
    let models: Vec<_> = calls.iter().map(|c| c["model"].as_str().unwrap()).collect();
    assert_eq!(
        models.first(),
        Some(&"first"),
        "the script must reach the provider"
    );
    result?;
    if matches!(fault, Between | During) {
        assert_eq!(p.picked_model(MIND).unwrap(), NEXT);
    }
    if matches!(fault, Between | During | Fallback) && models.last() != Some(&"second") {
        return Err(format!(
            "pick changed but actual provider calls were {models:?}"
        ));
    }
    if fault == Between {
        assert_eq!(
            calls[1]["messages"],
            json!(history),
            "conversation lost on switch"
        );
    }
    if matches!(fault, Retry | Fallback) {
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["messages"], calls[1]["messages"]);
    }
    Ok(())
}
