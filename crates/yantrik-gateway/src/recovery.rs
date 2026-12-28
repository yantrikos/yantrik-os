//! A single personal resend before headers reach the adapter. Keep the
//! original call open so the client has neither an error nor a reason to
//! retry underneath the question. No request data crosses into the shell.
use crate::http::Request;
use crate::log::Call;
use crate::server::ProviderOffer;
use crate::upstream::Reply;
use crate::{fit, interrupt, Gateway, Grant, Refusal, Target};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The same five minutes a stopped turn's Try again stays (#1857): to a person it is one button.
const HOLD: Duration = Duration::from_secs(300);
/// Left of the client's own limit when the offer ends, so it is told before it gives up.
const RESERVE: Duration = Duration::from_secs(30);

/// The shortest time the client at hand waits for headers. Pi 0.99.1 ends an idle connection after
/// 300 s (its adapter after 420 s); Hermes reads for 1,800 s on loopback.
fn patience(harness: &str) -> Duration {
    Duration::from_secs(if harness == "hermes" { 1800 } else { 300 })
}

/// Calls held at once. Each keeps a connection of the gateway's `MAX_CONNECTIONS`; past these a
/// refusal goes back as it came, so questions nobody answers never close the door to other calls.
const MAX_HELD: usize = 16;
static HELD: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Held;
impl Held {
    pub(crate) fn take() -> Option<Held> {
        HELD.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < MAX_HELD).then_some(n + 1)).ok().map(|_| Held)
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn deadline(start: Instant, harness: &str, req: &Request) -> Instant {
    let told = req
        .header("x-stainless-read-timeout")
        .and_then(|v| v.parse::<f64>().ok())
        .and_then(|s| Duration::try_from_secs_f64(s).ok());
    let limit = told.map_or(patience(harness), |t| t.min(patience(harness)));
    // A client that waits only seconds keeps most of them for the question.
    let reserve = if limit > RESERVE * 2 { RESERVE } else { Duration::from_secs(5) };
    (start + limit.saturating_sub(reserve)).min(Instant::now() + HOLD)
}

// Pi can encode plain text as an array of content parts.
fn plain(message: &Value) -> bool {
    let content = &message["content"];
    let text = content.is_string() || content.as_array().is_some_and(|parts| {
        !parts.is_empty() && parts.iter().all(|p| p["type"] == "text" && p["text"].is_string())
    });
    text && message["tool_calls"].is_null() && message["function_call"].is_null()
}

// Only omit complete, plain earlier exchanges. Never separate a tool
// request from its result, drop instructions, or edit the current goal.
fn shorter(body: &Value, limit: Option<u64>) -> Option<Value> {
    let messages = body.get("messages")?.as_array()?;
    let first = messages.iter().position(|m| m["role"] == "user")?;
    let last = messages.len().checked_sub(1)?;
    if messages[last]["role"] != "user" || last <= first || (last - first) % 2 != 0 {
        return None;
    }
    for pair in messages[first..last].chunks_exact(2) {
        if pair[0]["role"] != "user" || pair[1]["role"] != "assistant" || !pair.iter().all(plain) {
            return None;
        }
    }
    let mut candidate = body.clone();
    candidate["messages"].as_array_mut()?.drain(first..last);
    let size = fit::estimate(&candidate);
    if size >= fit::estimate(body) || limit.is_some_and(|limit| size > limit) {
        return None;
    }
    Some(candidate)
}

pub(crate) fn stopped(why: &str) -> Refusal {
    // Do not forward another retryable HTTP status to the client's retry loop.
    Refusal::new(400, "request_ended", why)
}

impl Gateway {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn recover_refusal(
        &self,
        grant: &Grant,
        req: &Request,
        named: &str,
        target: &Target,
        body: &Value,
        call: &mut Call,
        reply: Reply,
    ) -> Result<(Reply, bool), Refusal> {
        if !matches!(reply.status, 429 | 503 | 413) || !matches!(grant.harness.as_str(), "pi" | "hermes") {
            return Ok((reply, false));
        }
        let Some(socket) = interrupt::current() else {
            return Ok((reply, false));
        };
        if !socket.tracked() {
            return Ok((reply, false));
        }
        let until = deadline(socket.started, &grant.harness, req);
        let Some(cancel) = interrupt::cancel_handle() else {
            return Ok((reply, false));
        };
        let mut candidate = if reply.status == 413 {
            let room = self.accounts.room(&target.account, &target.model);
            let limit = [call.limit, room.prompt_limit(fit::answer_asked(body))]
                .into_iter()
                .flatten()
                .min();
            let Some(smaller) = shorter(body, limit) else {
                // Hermes shortens its own chat when it is told 413; any other answer ends its turn.
                if grant.harness == "hermes" {
                    return Ok((reply, false));
                }
                return Err(stopped(
                    "The provider could not fit the request. Edit your message or start a new chat.",
                ));
            };
            smaller
        } else {
            body.clone()
        };
        let delay = reply.retry_after.unwrap_or_default();
        let line = match reply.status {
            413 => "The request is too long. Retrying leaves out earlier exchanges and keeps your latest message."
                .to_owned(),
            429 => "The provider reached its request limit.".to_owned(),
            _ => "The provider is unavailable.".to_owned(),
        };
        let line = if delay.is_zero() {
            line
        } else {
            format!("{line} The provider asks you to wait {} seconds.", delay.as_secs())
        };
        let Some(ready) = Instant::now().checked_add(delay).filter(|at| *at < until) else {
            return Err(stopped(&format!("{line} Please try again later.")));
        };
        let Some(_held) = Held::take() else {
            return Ok((reply, false));
        };
        let connected = || socket.connected();
        let Some(pressed) = self.accounts.provider_retry(ProviderOffer {
            cancel: &cancel,
            line: &line,
            shorten: reply.status == 413,
            send_window: ready..until,
            connected: &connected,
        }) else {
            return Ok((reply, false));
        };
        if !pressed && reply.status == 413 && grant.harness == "hermes" && connected() {
            // Nobody pressed: it does what it does without the question.
            return Ok((reply, false));
        }
        if !pressed {
            return Err(stopped("The offer ended. Nothing was sent again."));
        }
        drop(reply);
        let closed = || stopped("The request changed or ended. Nothing was sent again.");
        let live = || {
            connected()
                && (ready..until).contains(&Instant::now())
                && !self.accounts.private_mode()
                && req.bearer().and_then(|t| self.tokens.verify(t)).as_ref() == Some(grant)
        };
        if !live() {
            return Err(closed());
        }
        let fresh = self.resolve_again(grant, named, target).map_err(|_| closed())?;
        if fresh.base_url != target.base_url
            || fresh.local != target.local
            || fresh.forwards != target.forwards
            || fresh.unasked != target.unasked
            || fresh.key != target.key
            || self.share_refusal(grant, call.asked.as_deref(), &fresh).is_some()
        {
            return Err(closed());
        }
        // Settle the refused leg before reserving the next. Its request
        // counts, but it generated no answer. Minute corrections use a
        // distinct request id so they never replace the first estimate.
        self.holds.day.settle(call.rid, Some(0));
        let key = format!("{}/{}", fresh.account, fresh.model);
        let room = self.accounts.room(&fresh.account, &fresh.model);
        let prompt = fit::estimate(&candidate);
        let daily = self.accounts.daily(&fresh.account, &fresh.model);
        if self.minute_spent(&fresh.account, &fresh.model)
            || room
                .prompt_limit(fit::answer_asked(&candidate))
                .is_some_and(|n| prompt > n)
            || room
                .per_minute
                .is_some_and(|n| self.holds.used_last_minute(&key).saturating_add(prompt) > n)
            || (!daily.is_none() && !daily.takes(&self.today_of(&fresh, &daily), crate::day::needed(&candidate)))
        {
            return Err(stopped(
                "This request no longer fits the account limit. Nothing was sent again.",
            ));
        }
        call.rid = crate::log::new_rid();
        self.day_fit(grant, &fresh, &mut candidate, prompt, call);
        let bytes = serde_json::to_vec(&candidate).map_err(|_| closed())?;
        if !live() {
            return Err(closed());
        }
        self.holds.note_request(&key);
        if room.per_minute.is_some() {
            self.holds.spend(&key, call.rid, prompt);
        }
        // Go straight to the transport. Never recurse through wait, fall,
        // refit, or a second question after the person's one press.
        let mut next = self
            .upstream
            .chat(&fresh.base_url, fresh.key.as_deref(), &bytes)
            .map_err(|_| stopped("The provider could not be reached on the second try."))?;
        self.learn_from_reply(&fresh, &mut next, call.rid);
        if !(200..300).contains(&next.status) {
            return Err(stopped(match next.status {
                413 => "The shorter request still did not fit. Please edit your message.",
                429 => "The provider still cannot accept another request. Please try later.",
                503 => "The provider is still unavailable. Please try later.",
                _ => "The provider declined the second request.",
            }));
        }
        Ok((next, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_shorten_button_for_a_single_goal_tools_or_an_impossible_limit() {
        let goal = json!({"role":"user","content":"Current request"});
        let mut body = json!({"messages":[goal]});
        assert!(shorter(&body, None).is_none());
        body["messages"] = json!([
            {"role":"system","content":"Instructions"},
            {"role":"user","content":"Earlier request"},
            {"role":"assistant","content":"Previous answer"},
            goal
        ]);
        let original = body.clone();
        assert!(shorter(&body, Some(1)).is_none());
        assert_eq!(
            shorter(&body, None).unwrap()["messages"],
            json!([body["messages"][0], goal])
        );
        assert_eq!(body, original);
        body["messages"][1]["content"] = json!([{"type":"image_url","image_url":{"url":"omitted"}}]);
        assert!(shorter(&body, None).is_none());
        body["messages"][1]["content"] = json!([{"type":"text","text":"Earlier request"}]);
        assert!(shorter(&body, None).is_some());
        body["messages"][2]["tool_calls"] = json!([{"id":"first"}]);
        assert!(shorter(&body, None).is_none());
    }

    #[test]
    fn a_slow_upstream_and_a_short_client_timeout_both_reduce_the_hold() {
        let mut req = Request {
            method: "POST".into(),
            path: "/".into(),
            headers: vec![],
            body: vec![],
        };
        // Pi: 30 s before its 300 s, counted from when it began to wait. Hermes: the five minutes.
        let start = Instant::now() - Duration::from_secs(35);
        assert_eq!(deadline(start, "pi", &req), start + Duration::from_secs(270));
        let before = Instant::now();
        let hermes = deadline(start, "hermes", &req);
        assert!(hermes >= before + HOLD && hermes <= Instant::now() + HOLD);
        req.headers.push(("X-Stainless-Read-Timeout".into(), "600".into()));
        assert_eq!(deadline(start, "pi", &req), start + Duration::from_secs(270), "never past what Pi itself waits");
        req.headers.clear();
        req.headers.push(("X-Stainless-Read-Timeout".into(), "12.0".into()));
        let now = Instant::now();
        assert_eq!(deadline(now, "pi", &req), now + Duration::from_secs(7));
        req.headers[0].1 = "4".into();
        assert_eq!(deadline(now, "pi", &req), now);
    }

    #[test]
    fn only_so_many_calls_are_held_and_an_ended_one_gives_its_place_back() {
        let mut held: Vec<Held> = std::iter::from_fn(Held::take).collect();
        assert!(held.len() <= MAX_HELD && Held::take().is_none());
        held.pop();
        assert!(Held::take().is_some());
        assert!(MAX_HELD * 2 < crate::server::MAX_CONNECTIONS, "most connections stay for calls that are not waiting");
    }
}
