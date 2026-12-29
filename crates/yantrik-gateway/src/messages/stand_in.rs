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
}

struct Pieces {
    pieces: VecDeque<Vec<u8>>,
    then_break: bool,
}

impl Read for Pieces {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.pieces.pop_front() {
            Some(p) => {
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
}

impl StandIn {
    pub(crate) fn saying(script: Vec<Say>) -> StandIn {
        StandIn { seen: Mutex::new(Vec::new()), script: Mutex::new(script.into()) }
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
        let say = self.script.lock().unwrap().pop_front().expect("the stand-in was asked more than it was told to answer");
        Ok(match say {
            Say::Json(status, headers, v) => Raw {
                status,
                headers: headers.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).chain([("content-type".to_string(), "application/json".to_string())]).collect(),
                body: Box::new(std::io::Cursor::new(v.to_string().into_bytes())),
            },
            Say::Events(p) => Raw { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: Box::new(Pieces { pieces: p.into(), then_break: false }) },
            Say::Cut(p) => cut(p),
        })
    }
}

fn cut(pieces: Vec<Vec<u8>>) -> Raw {
    Raw { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: Box::new(Pieces { pieces: pieces.into(), then_break: true }) }
}

pub(crate) fn ctx<'a>(kept: &'a Kept) -> Ctx<'a> {
    Ctx { old_way: false, kept, grant: "pi" }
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
