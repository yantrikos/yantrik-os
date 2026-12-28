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
    /// A tool call had started: a half call is never carried on by another model.
    pub tools: bool,
}

/// Whether an event's JSON is an error that means the account's allowance is spent.
fn says_spent(v: &Value) -> bool {
    let e = &v["error"];
    let words = format!("{} {} {}", e["code"], e["type"], e["message"]).to_ascii_lowercase();
    e.is_object() && ["rate_limit", "quota", "rate limit", "too many requests", "429"].iter().any(|k| words.contains(k))
}

/// The text a complete event adds, and whether it is the end or a spent-allowance error.
fn read_event(event: &str) -> (String, bool, bool, bool) {
    let (mut text, mut done, mut spent, mut tools) = (String::new(), false, false, false);
    for data in event.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim) {
        if data == "[DONE]" {
            done = true;
        } else if let Ok(v) = serde_json::from_str::<Value>(data) {
            spent |= says_spent(&v);
            let delta = &v["choices"][0]["delta"];
            tools |= !delta["tool_calls"].is_null() || !delta["function_call"].is_null();
            if let Some(t) = delta["content"].as_str() {
                text.push_str(t);
            }
        }
    }
    (text, done, spent, tools)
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
            let (added, done, spent, tools) = read_event(event);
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
            seen.tools |= tools;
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
        (call.prompt_tokens, call.completion_tokens, call.cached_tokens) = (p, c, crate::usage::cached(&tail));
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
        // Only a refusal that says the day is spent is carried on, and only when no tool call had
        // started. A cut connection or a per-minute limit ends as it always did: the person is not
        // told their free use for today is spent when it is not.
        let spent = seen.refused.as_ref().is_some_and(|e| self.day_is_spent(target, None, &String::from_utf8_lossy(e)));
        if !spent || seen.done || seen.tools {
            if let Some(rest) = seen.refused.as_ref().or(seen.cut.as_ref()) {
                let _ = out.write_all(rest).and_then(|_| out.flush());
            }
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
            let answered = self.answer_once(grant, target, (id, to, true), &body, call, cause);
            // The move gave back the estimate: what the account really spent on its part stays, whether
            // or not the next one answers.
            self.record_partial_spend(target, pristine, &seen.text, call);
            answered.ok()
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

    /// Whether the refusal means today's allowance is spent, not a busy minute or a broken
    /// connection: the account has a known day limit, and the ledger says it cannot take another
    /// call, or the provider's own retry time is longer than a call waits ([`crate::wait::BUDGET`]),
    /// or its words name the day. A per-minute limit is waited out, as before.
    pub(crate) fn day_is_spent(&self, target: &Target, retry_after: Option<Duration>, said: &str) -> bool {
        let daily = self.accounts.daily(&target.account, &target.model);
        if daily.is_none() {
            // An account whose day is not published has the one its refusal said.
            if !said.is_empty() {
                self.learn_said(target, retry_after, said);
            }
            return self.said_standing(target).is_some();
        }
        let said = said.to_ascii_lowercase();
        // Words about a minute are about a minute, whatever else they say ("quota ... per minute").
        let minute = ["per minute", "per-minute", "rpm", "tpm"].iter().any(|k| said.contains(k));
        !daily.takes(&self.today_of(target, &daily), crate::day::MIN_ANSWER)
            || retry_after.is_some_and(|d| d > crate::wait::BUDGET)
            || (!minute && ["per day", "per-day", "tpd", "rpd", "daily", "quota"].iter().any(|k| said.contains(k)))
    }

    /// The tokens the account that ran out really spent on the part of the answer it gave, added to
    /// its day (the move gave back the estimate): the prompt and what was streamed.
    fn record_partial_spend(&self, target: &Target, pristine: &Value, text: &str, call: &Call) {
        let daily = self.accounts.daily(&target.account, &target.model);
        if daily.is_none() {
            return;
        }
        let tokens = crate::fit::estimate(pristine).saturating_add(text.len() as u64 / 4);
        let rid = crate::log::new_rid();
        let itself = crate::asked::by_itself(&Grant { harness: call.harness.clone(), private_context: false }, call.asked.as_deref());
        self.holds.day.reserve(rid, &daily.key(&target.account, &target.model), daily.end, tokens, itself);
        self.holds.day.settle(rid, Some(tokens));
    }

    /// A 429 after the send, before any byte. When the day is spent: the options held for the
    /// person's choice, or the automatic switch they asked for. Any other 429 (a minute's limit)
    /// is not "spent": a gateway with nobody to ask moves it as it always did, the desktop leaves
    /// it with the account, and the caller is told how long to wait.
    pub(crate) fn after_429(&self, grant: &Grant, target: &Target, pristine: &Value, call: &mut Call, cause: &Cause) -> Option<(String, Target, bool)> {
        let need = cause.need.unwrap_or_else(|| crate::day::needed(pristine));
        let mark = call.asked.clone();
        if self.said_standing(target).is_some() {
            // The account said its day is spent: another model of it with room, else the person's others.
            if let Some((id, to)) = self.model_with_room(grant, target, need, pristine, mark.as_deref(), true) {
                return Some((id, to, true));
            }
        }
        if !self.day_is_spent(target, cause.retry_after, "") {
            if self.accounts.asks_the_person() {
                return None;
            }
            return self.model_with_room(grant, target, need, pristine, mark.as_deref(), false).map(|(i, t)| (i, t, true));
        }
        let daily = self.accounts.daily(&target.account, &target.model);
        let mut today = self.today_of(target, &daily);
        if let Some(st) = self.said_standing(target) {
            today.resets_in = st.resets_in.unwrap_or(st.kept_for);
        }
        let moved = self.move_on(grant, target, need, pristine, call, &daily, &today).ok()?;
        Some((moved.0, moved.1, true))
    }
}
