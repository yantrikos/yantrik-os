//! The gateway's side of an answer that stalls or is cut off ([`crate::quiet`]): which streams are
//! watched, what is kept when one ends badly, and the single question before a harness's second ask.
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;

use crate::http::Request;
use crate::log::Call;
use crate::quiet::{self, End, Note, Quiet, Watched};
use crate::recovery::{deadline, stopped, Held};
use crate::server::ProviderOffer;
use crate::upstream::Reply;
use crate::{interrupt, Gateway, Grant, Refusal, Target};

/// Pi asks again after any cut. Hermes asks again only when nothing was shown yet.
fn watched_harness(harness: &str) -> bool {
    matches!(harness, "pi" | "hermes")
}

impl Gateway {
    /// Wrap an event stream for a turn the desktop knows, so quiet and cut are seen. Any other reply,
    /// and any other caller, is passed on as it was.
    pub(crate) fn watch(&self, grant: &Grant, target: &Target, mut reply: Reply) -> (Reply, Option<Arc<Note>>) {
        let tracked = interrupt::current().is_some_and(|c| c.tracked());
        if !tracked
            || !watched_harness(&grant.harness)
            || !(200..300).contains(&reply.status)
            || !reply.content_type.contains("event-stream")
        {
            return (reply, None);
        }
        let Some(cancel) = interrupt::cancel_handle() else { return (reply, None) };
        let body = std::mem::replace(&mut reply.body, Box::new(std::io::empty()));
        let cfg = Quiet {
            patience: self.holds.cuts.patience(target.local),
            accounts: self.accounts.clone(),
            cancel,
            retries_after_text: grant.harness == "pi",
            replaces: interrupt::pinned().is_some(),
            connected: Arc::new(|| interrupt::current().is_none_or(|c| c.connected())),
            end_upstream: Arc::new(interrupt::end_upstream_of_current),
            cancelled: Arc::new(interrupt::cancelled),
        };
        let (watched, note) = Watched::new(body, cfg);
        reply.body = Box::new(watched);
        (reply, Some(note))
    }

    /// After the copy: log why it ended, count what the cut call used, and keep the cut so the
    /// harness's second ask is held for the person.
    pub(crate) fn after_stream(&self, note: &Note, target: &Target, body: &Value, call: &mut Call) {
        let end = note.end().unwrap_or(End::ClientGone);
        if matches!(end, End::ProviderCut | End::QuietEnded) {
            if call.outcome.is_empty() || call.outcome == "harness_left" {
                call.outcome = end.outcome().into();
            }
            // What the cut call used is counted: its prompt as sent, and the answer that reached the
            // harness. The day settles on these, and the second send reserves its own.
            if call.prompt_tokens == 0 {
                call.prompt_tokens = crate::fit::estimate(body);
                call.completion_tokens = note.bytes.load(std::sync::atomic::Ordering::SeqCst) / 4;
            }
        }
        use std::sync::atomic::Ordering::SeqCst;
        let pressed = note.pressed.load(SeqCst);
        let kept = match end {
            End::ProviderCut => Some(false),
            End::QuietEnded if pressed => Some(true),
            _ => None,
        };
        if let (Some(pressed), false, false) = (kept, note.tools.load(SeqCst), interrupt::cancelled()) {
            if let (Some(agent), Some(digest)) = (interrupt::agent(), quiet::digest(body)) {
                self.holds.cuts.record(&agent, digest, format!("{}/{}", target.account, target.model), pressed);
            }
        }
    }

    /// A harness asking again for an answer that was cut. Nothing is sent unless the person pressed:
    /// on the quiet line before, or on this question now. One press is one send, pinned to the model
    /// that was answering. `Ok` goes on to send; `Err` is the harness's answer and nothing was sent.
    pub(crate) fn after_cut(&self, grant: &Grant, req: &Request, agent: &str, body: &Value) -> Result<(), Refusal> {
        let Some(digest) = quiet::digest(body) else { return Ok(()) };
        let Some((model, pressed)) = self.holds.cuts.take(agent, digest) else { return Ok(()) };
        if pressed {
            interrupt::pin(model);
            return Ok(());
        }
        // A gateway with nobody to ask carries on as it always has.
        if !self.accounts.asks_after_a_cut() {
            return Ok(());
        }
        let Some(socket) = interrupt::current() else { return Err(stopped("The offer ended. Nothing was sent again.")) };
        let (Some(cancel), Some(_held)) = (interrupt::cancel_handle(), Held::take()) else {
            return Err(stopped("The offer ended. Nothing was sent again."));
        };
        let until = deadline(socket.started, &grant.harness, req);
        let connected = || socket.connected();
        let line = "The answer was cut off.";
        let yes = self.accounts.cut_retry(ProviderOffer {
            cancel: &cancel,
            line,
            shorten: false,
            send_window: Instant::now()..until,
            connected: &connected,
        });
        if yes != Some(true) || !connected() || self.accounts.private_mode() || interrupt::cancelled() {
            return Err(stopped("The offer ended. Nothing was sent again."));
        }
        interrupt::pin(model);
        Ok(())
    }

    /// The one send after a press goes to the model that was answering, with no move, no private
    /// lane, no fall, and nothing after a refusal: a second refusal is the harness's plain answer.
    pub(crate) fn check_pin(&self, target: &Target, to_lane: bool) -> Result<(), Refusal> {
        let Some(model) = interrupt::pinned() else { return Ok(()) };
        if to_lane || model != format!("{}/{}", target.account, target.model) {
            return Err(stopped("The model changed. Nothing was sent again."));
        }
        Ok(())
    }
}
