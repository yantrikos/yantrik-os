//! An event stream as OpenAI chunks (documentation: build-with-claude/streaming): `message_start`, blocks of `content_block_start`,
//! `content_block_delta` (`text_delta`, `thinking_delta`, `signature_delta`, `input_json_delta`) and `content_block_stop`,
//! `message_delta` (the stop reason and the output tokens), `message_stop`; `ping` and any event it does not know are passed over, and
//! an `error` event ends the stream broken, after what had arrived.
//!
//! Events are cut on the bytes (`\n\n`) and decoded whole, so a piece that ends inside a UTF-8 sign waits for the rest of it.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read};

use serde_json::{json, Value};

use super::{answer, fail, Ctx};

/// The least time between two comment lines that say the answer is under way.
pub(crate) const BEAT_GAP: std::time::Duration = std::time::Duration::from_secs(1);

enum Open {
    Text,
    Thinking { thought: String, signature: String },
    Tool,
}

pub(crate) struct Chunks {
    inner: Box<dyn Read + Send>,
    kept: super::Kept,
    drops: std::sync::Arc<std::sync::atomic::AtomicU32>,
    counted: bool,
    /// The chunks of tool calls, held until the stop reason is known: a refusal after a whole call does not run it.
    held: Vec<Value>,
    /// The least time between two signs of life, and when the last one was written.
    beat: std::time::Duration,
    last_beat: Option<std::time::Instant>,
    said_text: bool,
    grant: String,
    pending: Vec<u8>,
    out: VecDeque<u8>,
    id: String,
    model: String,
    usage: Value,
    blocks: HashMap<u64, Open>,
    tools: u64,
    tool_ids: Vec<String>,
    thinking: Vec<Value>,
    said_something: bool,
    stop: Option<String>,
    end: Option<io::ErrorKind>,
    finished: bool,
}

impl Chunks {
    pub(crate) fn new(inner: Box<dyn Read + Send>, ctx: &Ctx, model: &str) -> Chunks {
        Chunks {
            inner, kept: ctx.kept.clone(), drops: ctx.drops.clone(), counted: false, held: Vec::new(), beat: ctx.beat, last_beat: None, said_text: false, grant: ctx.grant.to_string(), pending: Vec::new(), out: VecDeque::new(), id: "chatcmpl-native".into(), model: model.into(), usage: json!({}),
            blocks: HashMap::new(), tools: 0, tool_ids: Vec::new(), thinking: Vec::new(), said_something: false, stop: None, end: None, finished: false,
        }
    }

    fn made(&self, delta: Value, finish: Option<&str>) -> Value {
        json!({ "id": self.id, "object": "chat.completion.chunk", "created": crate::server::now(), "model": self.model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
    }

    fn chunk(&mut self, delta: Value, finish: Option<&str>) {
        let c = self.made(delta, finish);
        self.send(&c);
    }

    fn hold(&mut self, delta: Value) {
        let c = self.made(delta, None);
        self.held.push(c);
        self.sign_of_life();
    }

    /// A comment line that says the answer is under way, though nothing the mind can use came: a ping, an empty piece, a piece held back
    /// until the stop reason is known. At most one in `beat`; no word of the content is in it. The mind's own reading limit and the
    /// desktop's quiet watch count it.
    fn sign_of_life(&mut self) {
        let now = std::time::Instant::now();
        if self.last_beat.is_some_and(|at| now.duration_since(at) < self.beat) {
            return;
        }
        self.last_beat = Some(now);
        self.out.extend(format!("{}\n\n", crate::quiet::WORKING).into_bytes());
    }

    /// What the API says it left out of the request (`input_transformations`), once per message.
    fn count_drops(&mut self, v: &Value) {
        let n = super::binding::dropped(v);
        if n > 0 && !self.counted {
            self.counted = true;
            self.drops.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn send(&mut self, v: &Value) {
        self.out.extend(format!("data: {v}\n\n").into_bytes());
    }

    fn event(&mut self, v: &Value) {
        match v["type"].as_str() {
            Some("message_start") => {
                let m = &v["message"];
                self.id = format!("chatcmpl-{}", m["id"].as_str().unwrap_or("native"));
                if let Some(model) = m["model"].as_str() {
                    self.model = model.into();
                }
                self.usage = m["usage"].clone();
                self.count_drops(m);
                self.chunk(json!({ "role": "assistant", "content": "" }), None);
            }
            Some("content_block_start") => {
                let (index, block) = (v["index"].as_u64().unwrap_or(0), &v["content_block"]);
                let open = match block["type"].as_str() {
                    Some("thinking") => Open::Thinking { thought: String::new(), signature: String::new() },
                    Some("redacted_thinking") => {
                        self.thinking.push(block.clone());
                        Open::Text
                    }
                    Some("tool_use") => {
                        let i = self.tools;
                        self.tools += 1;
                        self.tool_ids.push(block["id"].as_str().unwrap_or_default().to_string());
                        self.hold(json!({ "tool_calls": [{ "index": i, "id": block["id"], "type": "function", "function": { "name": block["name"], "arguments": "" } }] }));
                        Open::Tool
                    }
                    _ => Open::Text,
                };
                self.blocks.insert(index, open);
            }
            Some("content_block_delta") => {
                let (index, d) = (v["index"].as_u64().unwrap_or(0), &v["delta"]);
                match d["type"].as_str() {
                    Some("text_delta") => {
                        match d["text"].as_str().filter(|t| !t.is_empty()) {
                            Some(t) => {
                                self.said_something = true;
                                self.said_text = true;
                                self.chunk(json!({ "content": t }), None);
                            }
                            None => self.sign_of_life(),
                        }
                    }
                    Some("thinking_delta") => {
                        let t = d["thinking"].as_str().unwrap_or_default().to_string();
                        if let Some(Open::Thinking { thought, .. }) = self.blocks.get_mut(&index) {
                            thought.push_str(&t);
                        }
                        if t.is_empty() {
                            self.sign_of_life();
                        } else {
                            self.chunk(json!({ "reasoning_content": t }), None);
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(Open::Thinking { signature, .. }) = self.blocks.get_mut(&index) {
                            signature.push_str(d["signature"].as_str().unwrap_or_default());
                        }
                        self.sign_of_life();
                    }
                    Some("input_json_delta") => {
                        let piece = d["partial_json"].as_str().unwrap_or_default();
                        let i = self.tools.saturating_sub(1);
                        if piece.is_empty() {
                            self.sign_of_life();
                        } else {
                            self.hold(json!({ "tool_calls": [{ "index": i, "function": { "arguments": piece } }] }));
                        }
                    }
                    _ => {}
                }
            }
            Some("ping") => self.sign_of_life(),
            Some("content_block_stop") => {
                if let Some(Open::Thinking { thought, signature }) = v["index"].as_u64().and_then(|i| self.blocks.remove(&i)) {
                    self.thinking.push(json!({ "type": "thinking", "thinking": thought, "signature": signature }));
                }
            }
            Some("message_delta") => {
                if let Some(u) = v["usage"].as_object() {
                    for (k, n) in u {
                        if n.is_number() {
                            self.usage[k] = n.clone();
                        }
                    }
                }
                self.count_drops(v);
                self.stop = v["delta"]["stop_reason"].as_str().map(str::to_string);
                let stop = self.stop.clone().unwrap_or_else(|| "end_turn".into());
                let refusal = stop == "refusal";
                if refusal {
                    // A refusal after a whole tool call does not run that call: nothing of it reaches the mind, and its thinking is not kept.
                    self.held.clear();
                    self.tool_ids.clear();
                    self.thinking.clear();
                } else {
                    for c in std::mem::take(&mut self.held) {
                        self.said_something = true;
                        self.send(&c);
                    }
                }
                let (finish, said) = fail::finish(&stop);
                match said {
                    Some(said) if refusal => self.chunk(json!({ "content": if self.said_text { format!("\n\n{said}") } else { said } }), None),
                    Some(said) if !self.said_something => self.chunk(json!({ "content": said }), None),
                    _ => {}
                }
                answer::keep(&self.kept, &self.grant, &self.tool_ids, std::mem::take(&mut self.thinking));
                self.chunk(json!({}), Some(finish));
            }
            Some("message_stop") => {
                let u = answer::usage(&self.usage);
                let c = json!({ "id": self.id, "object": "chat.completion.chunk", "created": crate::server::now(), "model": self.model, "choices": [], "usage": u });
                self.send(&c);
                self.out.extend(b"data: [DONE]\n\n".iter().copied());
                self.finished = true;
            }
            Some("error") => {
                // The event is `{"type":"error","error":{…}}`: the same shape an error body is read from.
                let e = fail::error_body(500, v.to_string().as_bytes());
                self.send(&e);
                self.end = Some(io::ErrorKind::ConnectionAborted);
                self.finished = true;
            }
            _ => {}
        }
    }

    /// Every whole event in `pending`.
    fn take_events(&mut self) {
        loop {
            let at = self.pending.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2)).into_iter().chain(self.pending.windows(4).position(|w| w == b"\r\n\r\n").map(|i| (i, 4))).min();
            let Some((i, len)) = at else { return };
            let raw: Vec<u8> = self.pending.drain(..i + len).collect();
            if self.finished {
                continue;
            }
            let text = String::from_utf8_lossy(&raw[..i]).replace("\r\n", "\n");
            let data: String = text.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect::<Vec<_>>().join("\n");
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                self.event(&v);
            }
        }
    }
}

impl Read for Chunks {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut piece = [0u8; 16 * 1024];
        while self.out.is_empty() && !self.finished && self.end.is_none() {
            match self.inner.read(&mut piece) {
                Ok(0) => self.end = Some(io::ErrorKind::UnexpectedEof),
                Ok(n) => {
                    self.pending.extend_from_slice(&piece[..n]);
                    self.take_events();
                }
                Err(e) => self.end = Some(e.kind()),
            }
        }
        if !self.out.is_empty() {
            let n = buf.len().min(self.out.len());
            for (slot, b) in buf.iter_mut().zip(self.out.drain(..n)) {
                *slot = b;
            }
            return Ok(n);
        }
        match self.end.take() {
            Some(kind) => {
                self.finished = true;
                Err(io::Error::new(kind, "the answer was cut off"))
            }
            None => Ok(0),
        }
    }
}
