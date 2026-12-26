//! Observe the chosen reply as it is copied, without delaying or rewriting a byte.
//! Plain answers and individual event lines are bounded. Streamed text goes straight
//! into a digest. Only fragmented structured blocks need assembling.

use std::collections::HashMap;
use std::io::{self, Read};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{fingerprint, short, thinking, Fingerprint, Writer, FIELDS};
use crate::upstream::Reply;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_PARTS: usize = 512;

impl Writer {
    fn record(&self, message: &Value) {
        for field in FIELDS {
            if let Some(piece) = message.get(field).filter(|v| !v.is_null()) {
                self.remember(fingerprint(piece));
            }
        }
        for field in ["reasoning_details", "content"] {
            if let Some(parts) = message[field].as_array() {
                for part in parts.iter().filter(|p| field != "content" || thinking(p)).take(MAX_PARTS) {
                    self.remember(fingerprint(part));
                }
            }
        }
    }

    pub(crate) fn observe(self, mut reply: Reply) -> Reply {
        if (200..300).contains(&reply.status) {
            reply.body = Box::new(Observer {
                inner: reply.body,
                writer: self,
                stream: reply.content_type.contains("event-stream"),
                buffer: Vec::new(),
                pending: HashMap::new(),
                room: MAX_BYTES,
                stopped: false,
            });
        }
        reply
    }
}

#[derive(Default)]
struct Choice {
    text: [Option<Sha256>; FIELDS.len()],
    completed: Vec<Fingerprint>,
    blocks: HashMap<(&'static str, u64), Value>,
}

impl Choice {
    fn add(&mut self, delta: &Value, room: &mut usize, bytes: usize) -> Option<()> {
        for (i, field) in FIELDS.iter().enumerate() {
            if let Some(text) = delta[*field].as_str() {
                self.text[i].get_or_insert_with(Sha256::new).update(text.as_bytes());
            }
        }
        let mut charged = false;
        for field in ["reasoning_details", "content"] {
            let Some(parts) = delta[field].as_array() else { continue };
            for (i, part) in parts.iter().enumerate() {
                let index = part["index"].as_u64().unwrap_or(i as u64);
                let key = (field, index);
                // A later text delta can reuse position zero. It does not continue the
                // thinking block, even when both occupy the same slot in their event.
                if field == "content" && !thinking(part) && (part.get("type").is_some() || !self.blocks.contains_key(&key)) {
                    continue;
                }
                if !charged {
                    *room = room.checked_sub(bytes)?;
                    charged = true;
                }
                if let Some(previous) = self.blocks.get_mut(&key) {
                    // Some providers restart at index zero for each kind of detail.
                    // Close the old piece before appending anything to a different one.
                    let changed = ["type", "id"]
                        .iter()
                        .any(|&name| !previous[name].is_null() && !part[name].is_null() && previous[name] != part[name]);
                    if changed {
                        if self.completed.len() == MAX_PARTS {
                            return None;
                        }
                        self.completed.push(fingerprint(previous));
                        *previous = part.clone();
                    } else {
                        append_block(previous, part)?;
                    }
                } else {
                    if self.blocks.len() >= MAX_PARTS {
                        return None;
                    }
                    self.blocks.insert(key, part.clone());
                }
            }
        }
        Some(())
    }

    fn finish(self, writer: &Writer) {
        for piece in self.completed {
            writer.remember(piece);
        }
        for hash in self.text.into_iter().flatten() {
            writer.remember(short(hash));
        }
        for block in self.blocks.into_values() {
            writer.remember(fingerprint(&block));
        }
    }
}

/// Repeated metadata must agree. Only payload fields concatenate.
fn append_block(previous: &mut Value, part: &Value) -> Option<()> {
    let object = previous.as_object_mut()?;
    for (name, value) in part.as_object()? {
        let slot = object.entry(name).or_insert(Value::Null);
        if slot.is_null() {
            *slot = value.clone();
        } else if matches!(name.as_str(), "text" | "thinking" | "signature" | "data" | "summary") {
            let Value::String(text) = slot else { return None };
            text.push_str(value.as_str()?);
        } else if slot != value {
            return None;
        }
    }
    Some(())
}

struct Observer {
    inner: Box<dyn Read + Send>,
    writer: Writer,
    stream: bool,
    buffer: Vec<u8>,
    pending: HashMap<u64, Choice>,
    room: usize,
    stopped: bool,
}

impl Observer {
    fn event(&mut self) -> Option<()> {
        let line = std::str::from_utf8(&self.buffer).ok()?.trim();
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Some(()) };
        if data == "[DONE]" {
            for (_, choice) in self.pending.drain() {
                choice.finish(&self.writer);
            }
            return None;
        }
        let event: Value = serde_json::from_str(data).ok()?;
        if !event["error"].is_null() {
            return None;
        }
        if let Some(choices) = event["choices"].as_array() {
            for (i, choice) in choices.iter().enumerate() {
                let index = choice["index"].as_u64().unwrap_or(i as u64);
                if self.pending.len() >= MAX_PARTS && !self.pending.contains_key(&index) {
                    return None;
                }
                self.pending.entry(index).or_default().add(&choice["delta"], &mut self.room, data.len())?;
                if !choice["finish_reason"].is_null() {
                    self.pending.remove(&index)?.finish(&self.writer);
                }
            }
        }
        Some(())
    }

    fn feed(&mut self, bytes: &[u8]) -> Option<()> {
        if bytes.is_empty() {
            if !self.stream {
                let answer: Value = serde_json::from_slice(&self.buffer).ok()?;
                if answer["error"].is_null() {
                    for choice in answer["choices"].as_array()? {
                        self.writer.record(&choice["message"]);
                    }
                }
            } else if !self.buffer.is_empty() {
                self.event()?;
            }
            return None;
        }
        if !self.stream {
            if self.buffer.len() + bytes.len() > MAX_BYTES {
                return None;
            }
            self.buffer.extend_from_slice(bytes);
            return Some(());
        }
        for chunk in bytes.split_inclusive(|b| *b == b'\n') {
            if self.buffer.len() + chunk.len() > MAX_BYTES {
                return None;
            }
            self.buffer.extend_from_slice(chunk);
            if chunk.ends_with(b"\n") {
                self.event()?;
                self.buffer.clear();
            }
        }
        Some(())
    }
}

impl Read for Observer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if !self.stopped && !buf.is_empty() && self.feed(&buf[..n]).is_none() {
            self.stopped = true;
            self.pending.clear();
            self.buffer.clear();
        }
        Ok(n)
    }
}
