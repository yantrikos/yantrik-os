//! A stand-in server that speaks the native Messages API: it records what it is sent and answers from a script. No network, no key.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::{chat, Ctx, Kept, Raw, Wire};
use crate::upstream::{Reply, Unreachable};

pub(crate) const KEY: &str = "sk-ant-stand-in-key-0123456789";
pub(crate) const BASE: &str = "https://api.anthropic.com/v1";

pub(crate) struct Sent {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub text: String,
    pub body: Value,
}

impl Sent {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub(crate) enum Say {
    /// A whole answer: status, headers, JSON.
    Json(u16, Vec<(&'static str, &'static str)>, Value),
    /// An event stream, in the pieces it arrives in; the connection then closes cleanly.
    Events(Vec<Vec<u8>>),
    /// An event stream in pieces, then the connection breaks.
    Cut(Vec<Vec<u8>>),
    /// An event stream whose pieces come this far apart (a model that works long between two events).
    Slow(Vec<Vec<u8>>, std::time::Duration),
}

struct Pieces {
    pieces: VecDeque<Vec<u8>>,
    then_break: bool,
    delay: std::time::Duration,
}

impl Read for Pieces {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.pieces.pop_front() {
            Some(p) => {
                std::thread::sleep(self.delay);
                assert!(p.len() <= buf.len());
                buf[..p.len()].copy_from_slice(&p);
                Ok(p.len())
            }
            None if self.then_break => Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset")),
            None => Ok(0),
        }
    }
}

#[derive(Default)]
pub(crate) struct StandIn {
    seen: Mutex<Vec<Sent>>,
    script: Mutex<VecDeque<Say>>,
    /// The refusals of the real API; none for a stand-in that takes everything.
    rules: Option<super::strict::Rules>,
    /// Every status it answered, in order (a refused request is a 400 that took nothing of the script).
    pub statuses: Mutex<Vec<u16>>,
    /// How many kept thinking blocks it dropped, by request.
    pub dropped: Mutex<Vec<usize>>,
}

impl StandIn {
    pub(crate) fn saying(script: Vec<Say>) -> StandIn {
        StandIn { script: Mutex::new(script.into()), ..Default::default() }
    }
    /// One that refuses as the real API does (`strict`).
    pub(crate) fn strict(script: Vec<Say>) -> StandIn {
        StandIn { script: Mutex::new(script.into()), rules: Some(Default::default()), ..Default::default() }
    }
    /// A strict one whose account does not know the thinking-binding beta.
    pub(crate) fn strict_without_binding(script: Vec<Say>) -> StandIn {
        StandIn { script: Mutex::new(script.into()), rules: Some(super::strict::Rules { refuses_binding: true, ..Default::default() }), ..Default::default() }
    }
    /// The status the stand-in gives a body sent to it as it is (the translation is not run).
    pub(crate) fn post_for_tests(&self, body: &Value) -> u16 {
        let mut headers = vec![("anthropic-version", "2023-06-01".to_string())];
        if body["thinking"].get("block_binding").is_some() {
            headers.push(("anthropic-beta", super::binding::BETA.to_string()));
        }
        self.post(BASE, &headers, body.to_string().as_bytes()).map(|r| r.status).unwrap_or(0)
    }
    pub(crate) fn sent(&self) -> std::sync::MutexGuard<'_, Vec<Sent>> {
        self.seen.lock().unwrap()
    }
}

impl Wire for StandIn {
    fn post(&self, url: &str, headers: &[(&str, String)], body: &[u8]) -> Result<Raw, Unreachable> {
        let text = String::from_utf8(body.to_vec()).expect("the body is UTF-8");
        self.seen.lock().unwrap().push(Sent {
            url: url.into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            body: serde_json::from_str(&text).expect("the body is JSON"),
            text,
        });
        let mut verdict = None;
        if let Some(rules) = &self.rules {
            let parsed: Value = serde_json::from_slice(body).unwrap();
            let heads: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            match rules.judge(&heads, &parsed) {
                Ok(v) => verdict = Some((parsed, v)),
                Err((status, refusal)) => {
                    self.statuses.lock().unwrap().push(status);
                    return Ok(Raw { status, headers: vec![("content-type".into(), "application/json".into())], body: Box::new(std::io::Cursor::new(refusal.to_string().into_bytes())) });
                }
            }
        }
        let mut say = self.script.lock().unwrap().pop_front().expect("the stand-in was asked more than it was told to answer");
        if let (Some(rules), Some((parsed, v))) = (&self.rules, &verdict) {
            self.statuses.lock().unwrap().push(200);
            self.dropped.lock().unwrap().push(v.drops);
            rules.bind(parsed, v, signatures_in(&say));
            if v.drops > 0 {
                say = with_transformations(say, v.drops);
            }
        }
        Ok(match say {
            Say::Json(status, headers, v) => Raw {
                status,
                headers: headers.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).chain([("content-type".to_string(), "application/json".to_string())]).collect(),
                body: Box::new(std::io::Cursor::new(v.to_string().into_bytes())),
            },
            Say::Events(p) => Raw { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: Box::new(Pieces { pieces: p.into(), then_break: false, delay: Default::default() }) },
            Say::Slow(p, delay) => Raw { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: Box::new(Pieces { pieces: p.into(), then_break: false, delay }) },
            Say::Cut(p) => cut(p),
        })
    }
}

/// The thinking signatures an answer carries.
fn signatures_in(say: &Say) -> Vec<String> {
    let text = match say {
        Say::Json(_, _, v) => v.to_string(),
        Say::Events(p) | Say::Cut(p) | Say::Slow(p, _) => p.iter().map(|b| String::from_utf8_lossy(b).into_owned()).collect(),
    };
    let mut out = Vec::new();
    for key in ["\"signature\":\"", "\"signature_delta\",\"signature\":\""] {
        let mut rest = text.as_str();
        while let Some(i) = rest.find(key) {
            rest = &rest[i + key.len()..];
            let end = rest.find('"').unwrap_or(0);
            if end > 0 {
                out.push(rest[..end].to_string());
            }
        }
    }
    out
}

/// How the API says what it left out of the request: `input_transformations`, on the message.
fn with_transformations(say: Say, n: usize) -> Say {
    let list: Vec<Value> = (0..n).map(|_| json!({"type": "thinking_mismatch_dropped", "path": "messages.1.content.0", "reason": "prefix_binding_mismatch"})).collect();
    match say {
        Say::Json(s, h, mut v) => {
            v["input_transformations"] = json!(list);
            Say::Json(s, h, v)
        }
        Say::Events(mut p) | Say::Cut(mut p) | Say::Slow(mut p, _) => {
            let first = String::from_utf8_lossy(&p[0]).replacen("\"message\":{", &format!("\"message\":{{\"input_transformations\":{},", json!(list)), 1);
            p[0] = first.into_bytes();
            Say::Events(p)
        }
    }
}

fn cut(pieces: Vec<Vec<u8>>) -> Raw {
    Raw { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: Box::new(Pieces { pieces: pieces.into(), then_break: true, delay: Default::default() }) }
}

/// A context whose memory of what the account refused is the caller's own, so that two calls can share it.
pub(crate) fn ctx_sharing<'a>(kept: &'a Kept, refused: &'a super::binding::Refused) -> Ctx<'a> {
    Ctx { old_way: false, kept, grant: "pi", refused, drops: Default::default(), beat: super::stream::BEAT_GAP }
}

pub(crate) fn ctx<'a>(kept: &'a Kept) -> Ctx<'a> {
    Ctx { old_way: false, kept, grant: "pi", refused: super::binding::shared_refused_for_tests(), drops: Default::default(), beat: super::stream::BEAT_GAP }
}

/// One call through the translation, as the gateway makes it.
pub(crate) fn call(stand: &StandIn, kept: &Kept, body: Value) -> Reply {
    chat(stand, &ctx(kept), BASE, Some(KEY), body.to_string().as_bytes()).expect("an account at api.anthropic.com is spoken to natively").expect("sent")
}

pub(crate) fn text_of(mut reply: Reply) -> String {
    let mut s = Vec::new();
    let _ = reply.body.read_to_end(&mut s);
    String::from_utf8_lossy(&s).into_owned()
}

pub(crate) fn event(name: &str, data: Value) -> Vec<u8> {
    format!("event: {name}\ndata: {data}\n\n").into_bytes()
}

pub(crate) fn ping() -> Vec<u8> {
    event("ping", json!({"type":"ping"}))
}

pub(crate) fn start(input: u64, cache_read: u64, cache_write: u64) -> Vec<u8> {
    event("message_start", json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[],"model":"claude-sonnet-5-6","stop_reason":null,"usage":{"input_tokens":input,"cache_read_input_tokens":cache_read,"cache_creation_input_tokens":cache_write,"output_tokens":1}}}))
}

pub(crate) fn text_block(index: u64, text: &str) -> Vec<Vec<u8>> {
    vec![
        event("content_block_start", json!({"type":"content_block_start","index":index,"content_block":{"type":"text","text":""}})),
        event("content_block_delta", json!({"type":"content_block_delta","index":index,"delta":{"type":"text_delta","text":text}})),
        event("content_block_stop", json!({"type":"content_block_stop","index":index})),
    ]
}

pub(crate) fn tool_block(index: u64, id: &str, name: &str, arguments: &[&str]) -> Vec<Vec<u8>> {
    let mut v = vec![event("content_block_start", json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}))];
    for a in arguments {
        v.push(event("content_block_delta", json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":a}})));
    }
    v.push(event("content_block_stop", json!({"type":"content_block_stop","index":index})));
    v
}

pub(crate) fn thinking_block(index: u64, thought: &str, signature: &str) -> Vec<Vec<u8>> {
    vec![
        event("content_block_start", json!({"type":"content_block_start","index":index,"content_block":{"type":"thinking","thinking":"","signature":""}})),
        event("content_block_delta", json!({"type":"content_block_delta","index":index,"delta":{"type":"thinking_delta","thinking":thought}})),
        event("content_block_delta", json!({"type":"content_block_delta","index":index,"delta":{"type":"signature_delta","signature":signature}})),
        event("content_block_stop", json!({"type":"content_block_stop","index":index})),
    ]
}

pub(crate) fn end(stop_reason: &str, output: u64) -> Vec<Vec<u8>> {
    vec![
        event("message_delta", json!({"type":"message_delta","delta":{"stop_reason":stop_reason,"stop_sequence":null},"usage":{"output_tokens":output}})),
        event("message_stop", json!({"type":"message_stop"})),
    ]
}

/// The data of every `data:` line of an OpenAI stream, as JSON (the `[DONE]` as the string).
pub(crate) fn chunks(stream: &str) -> Vec<Value> {
    stream.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim).map(|d| if d == "[DONE]" { json!("[DONE]") } else { serde_json::from_str(d).expect("a chunk is JSON") }).collect()
}
