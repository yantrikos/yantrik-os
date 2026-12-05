//! A quota refusal after the send (#1532): the most common way a free tier ends. Before any byte
//! reached the person, the call is held and the card asked, as for a predicted run-out
//! ([`Gateway::after_429`]). After some text was streamed, the same card offers to continue: the
//! request goes again to the chosen model with the partial answer as context, and what it writes
//! follows on in the same stream, so the person reads one answer ([`Gateway::pump_continuing`]).
//!
//! Only an event stream is handled event by event; every complete event is written as it arrives,
//! and one that says the account is rate-limited is held back, not written.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::{json, Value};

use crate::fall::Cause;
use crate::log::Call;
use crate::policy::Target;
use crate::server::Gateway;
use crate::tokens::Grant;
use crate::upstream::Reply;

/// What reached the person from a stream, and how it ended.
#[derive(Default)]
pub(crate) struct Seen {
    /// The answer's text so far, from the events written.
    pub text: String,
    /// The event that said the account is rate-limited or out of quota, not written.
    pub refused: Option<Vec<u8>>,
    /// The connection broke; what had arrived of the event it broke in.
    pub cut: Option<Vec<u8>>,
    /// The stream's own end (`[DONE]`) was written.
    pub done: bool,
}

/// Whether an event's JSON is an error that means the account's allowance is spent.
fn says_spent(v: &Value) -> bool {
    let e = &v["error"];
    let words = format!("{} {} {}", e["code"], e["type"], e["message"]).to_ascii_lowercase();
    e.is_object() && ["rate_limit", "quota", "rate limit", "too many requests", "429"].iter().any(|k| words.contains(k))
}

/// The text a complete event adds, and whether it is the end or a spent-allowance error.
fn read_event(event: &str) -> (String, bool, bool) {
    let (mut text, mut done, mut spent) = (String::new(), false, false);
    for data in event.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim) {
        if data == "[DONE]" {
            done = true;
        } else if let Ok(v) = serde_json::from_str::<Value>(data) {
            spent |= says_spent(&v);
            if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
                text.push_str(t);
            }
        }
    }
    (text, done, spent)
}

/// Copy an event stream through event by event, keeping its text.
fn pump_events(mut body: Box<dyn Read + Send>, out: &mut impl Write, call: &mut Call) -> Seen {
    let (mut seen, mut pending, mut buf) = (Seen::default(), Vec::<u8>::new(), [0u8; 16 * 1024]);
    let mut tail = Vec::new();
    'read: loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                call.outcome = "upstream_cut_off".into();
                seen.cut = Some(std::mem::take(&mut pending));
                break;
            }
        };
        pending.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&pending).replace("\r\n", "\n");
        // Complete events only: the last, unfinished one waits for the rest of it.
        let Some(end) = text.rfind("\n\n").map(|i| i + 2) else { continue };
        for event in text[..end].split("\n\n").filter(|e| !e.trim().is_empty()) {
            let (added, done, spent) = read_event(event);
            if spent {
                seen.refused = Some(format!("{event}\n\n").into_bytes());
                pending.clear();
                break 'read;
            }
            let bytes = format!("{event}\n\n");
            if out.write_all(bytes.as_bytes()).and_then(|_| out.flush()).is_err() {
                call.outcome = "harness_left".into();
                return seen;
            }
            seen.text.push_str(&added);
            seen.done |= done;
            tail.extend_from_slice(bytes.as_bytes());
            if tail.len() > 64 * 1024 {
                tail.drain(..tail.len() - 32 * 1024);
            }
        }
        pending = text[end..].as_bytes().to_vec();
    }
    if seen.cut.is_none() && seen.refused.is_none() && !pending.is_empty() {
        let _ = out.write_all(&pending).and_then(|_| out.flush());
        tail.extend_from_slice(&pending);
    }
    if let Some((p, c)) = crate::usage::usage(&tail) {
        (call.prompt_tokens, call.completion_tokens) = (p, c);
    }
    seen
}

/// The request again, with the answer so far as the model's own words and a nudge to go on.
pub(crate) fn continued(pristine: &Value, text: &str) -> Value {
    let mut body = pristine.clone();
    if !text.is_empty() {
        if let Some(messages) = body["messages"].as_array_mut() {
            messages.push(json!({"role": "assistant", "content": text}));
            messages.push(json!({"role": "user", "content": "Carry on from exactly where your last message stopped. Do not repeat anything."}));
        }
    }
    body
}

impl Gateway {
    /// Copy the reply to `out`. An event stream that ends in a spent allowance, before its end, is
    /// carried on by another model when the person (or their automatic setting) says so.
    pub(crate) fn pump_continuing(&self, grant: &Grant, target: &Target, pristine: Option<&Value>, reply: Reply, out: &mut impl Write, call: &mut Call) {
        let (Some(pristine), true) = (pristine, reply.content_type.contains("event-stream")) else {
            return crate::server::pump(reply.body, out, call);
        };
        let seen = pump_events(reply.body, out, call);
        let held = seen.refused.clone().or_else(|| seen.cut.clone());
        if (seen.refused.is_none() && seen.cut.is_none()) || seen.done {
            return;
        }
        let body = continued(pristine, &seen.text);
        let daily = self.accounts.daily(&target.account, &target.model);
        let mut today = self.today_of(target, &daily);
        if daily.is_none() {
            today.resets_in = Duration::from_secs(60);
        }
        let moved = self.move_on(grant, target, crate::day::needed(&body), &body, call, &daily, &today).ok();
        let carried = moved.and_then(|(id, to)| {
            call.outcome.clear();
            let cause = Cause { status: Some(429), retry_after: None, need: None };
            self.answer_once(grant, target, (id, to, true), &body, call, cause).ok()
        });
        match carried {
            Some(fall) if (200..300).contains(&fall.reply.status) => crate::server::pump(fall.reply.body, out, call),
            _ => {
                // Nobody to carry on: what the account said or the cut left, as it would have gone.
                if let Some(rest) = held {
                    let _ = out.write_all(&rest).and_then(|_| out.flush());
                }
                if seen.cut.is_some() {
                    call.outcome = "upstream_cut_off".into();
                }
            }
        }
    }

    /// The spent allowance after the send, before any byte: the options, held for the person's
    /// choice, or the automatic switch they asked for. `None` when it stays with the account.
    pub(crate) fn after_429(&self, grant: &Grant, target: &Target, pristine: &Value, call: &mut Call, cause: &Cause) -> Option<(String, Target, bool)> {
        let need = cause.need.unwrap_or_else(|| crate::day::needed(pristine));
        let mark = call.asked.clone();
        if !self.accounts.asks_the_person() {
            return self.model_with_room(grant, target, need, pristine, mark.as_deref(), false).map(|(i, t)| (i, t, true));
        }
        let daily = self.accounts.daily(&target.account, &target.model);
        let mut today = self.today_of(target, &daily);
        if daily.is_none() {
            today.resets_in = cause.retry_after.unwrap_or(Duration::from_secs(60));
        }
        let moved = self.move_on(grant, target, need, pristine, call, &daily, &today).ok()?;
        Some((moved.0, moved.1, true))
    }
}
