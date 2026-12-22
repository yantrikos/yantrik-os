//! The gateway's side of an answer that stalls or is cut off ([`crate::quiet`]): which streams are
//! watched, what is kept when one ends badly, and the single question before a harness's second ask.
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;

use crate::http::Request;
use crate::log::Call;
use crate::quiet::{self, Cut, End, Note, Quiet, SendWatch, Watched};
use crate::recovery::{deadline, stopped, Held};
use crate::server::ProviderOffer;
use crate::upstream::Reply;
use crate::{interrupt, Gateway, Grant, Refusal, Target};

/// Pi and Hermes both ask again by themselves after a cut.
fn watched_harness(harness: &str) -> bool {
    matches!(harness, "pi" | "hermes")
}

fn id(target: &Target) -> String {
    format!("{}/{}", target.account, target.model)
}

impl Gateway {
    /// Wrap an event stream for a turn the desktop knows, so quiet and cut are seen. Any other reply,
    /// and any other caller, is passed on as it was.
    pub(crate) fn watch(&self, harness: &str, target: &Target, mut reply: Reply) -> (Reply, Option<Arc<Note>>) {
        let tracked = interrupt::current().is_some_and(|c| c.tracked());
        if !tracked
            || !watched_harness(harness)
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
            retries_after_text: true,
            replaces: interrupt::pinned().is_some(),
            connected: Arc::new(|| interrupt::current().is_none_or(|c| c.connected())),
            end_upstream: Arc::new(interrupt::end_upstream_of_current),
            cancelled: Arc::new(interrupt::cancelled),
        };
        let (watched, note) = Watched::new(body, cfg);
        reply.body = Box::new(watched);
        (reply, Some(note))
    }

    /// The quiet watch over the send itself, before response headers.
    pub(crate) fn watch_send(&self, harness: &str, target: &Target) -> Option<SendWatch> {
        let tracked = interrupt::current().is_some_and(|c| c.tracked());
        if !tracked || !watched_harness(harness) {
            return None;
        }
        let call = interrupt::current()?;
        let cancel = interrupt::cancel_handle()?;
        Some(SendWatch::start(
            self.holds.cuts.patience(target.local).first,
            self.accounts.clone(),
            cancel,
            Arc::new(move || call.cut_upstream()),
        ))
    }

    /// Keep a cut so the harness's second ask is held for the person. The body is what the turn first
    /// asked, in memory, until the press or the end of the turn.
    pub(crate) fn keep_cut(&self, target: &Target, _rewritten: &Value, shown: bool, pressed: bool) {
        let Some(body) = interrupt::original() else { return };
        let body = &body;
        let (Some(agent), Some(digest), Some(requested)) =
            (interrupt::agent(), quiet::digest(body), interrupt::requested())
        else {
            return;
        };
        let drops = if shown { 0 } else { interrupt::chain().saturating_add(1) };
        self.holds.cuts.record(Cut {
            agent,
            run: self.accounts.turn_of(interrupt::cancel_handle().as_ref()),
            digest,
            body: body.clone(),
            requested,
            answered: id(target),
            base_url: target.base_url.clone(),
            pressed,
            shown,
            drops,
            at: Instant::now(),
        });
    }

    /// After the copy: log why it ended, count what the cut call used, and keep the cut.
    pub(crate) fn after_stream(&self, note: &Note, target: &Target, body: &Value, call: &mut Call) {
        use std::sync::atomic::Ordering::SeqCst;
        let end = note.end().unwrap_or(End::ClientGone);
        let pressed = note.pressed.load(SeqCst);
        if end != End::Finished {
            // Stop is logged as Stop, whatever the copy saw of the socket going.
            call.outcome = if end == End::QuietEnded && !pressed && interrupt::cancelled() {
                "quiet_ended".into()
            } else {
                end.outcome().into()
            };
        }
        if matches!(end, End::ProviderCut | End::QuietEnded) {
            // What the cut call used is counted: its prompt as sent, and the answer that reached the
            // harness. The day settles on these, and the second send reserves its own.
            if call.prompt_tokens == 0 {
                call.prompt_tokens = crate::fit::estimate(body);
                call.completion_tokens = note.bytes.load(SeqCst) / 4;
            }
        }
        let kept = match end {
            End::ProviderCut => Some(false),
            End::QuietEnded if pressed => Some(true),
            _ => None,
        };
        if let (Some(pressed), false) = (kept, interrupt::cancelled()) {
            self.keep_cut(target, body, note.answered.load(SeqCst), pressed);
        }
    }

    /// A harness asking again for an answer that was cut. Nothing is sent unless the person pressed:
    /// on the quiet line before, or on this question now. A drop before anything was shown is the
    /// harness's own ordinary retry and goes through once. One press is one send, of what the turn first
    /// asked, to the model that was answering. `Ok` goes on to send; `Err` is the harness's answer.
    pub(crate) fn after_cut(&self, grant: &Grant, req: &Request, agent: &str, body: &mut Value) -> Result<(), Refusal> {
        let run = self.accounts.turn_of(interrupt::cancel_handle().as_ref());
        let Some(cut) = self.holds.cuts.take(agent, run, body) else { return Ok(()) };
        let ended = || stopped("The offer ended. Nothing was sent again.");
        let pin = interrupt::Pin { requested: cut.requested.clone(), answered: cut.answered.clone(), base_url: cut.base_url.clone() };
        if !cut.pressed {
            // Nothing had shown yet and this is the first drop: the harness's own retry, asking the
            // model again repeats no action. A second drop, or one after text, is asked about.
            if !cut.shown && cut.drops <= 1 {
                interrupt::note_chain(cut.drops);
                return Ok(());
            }
            // A gateway with nobody to ask carries on as it always has.
            if !self.accounts.asks_after_a_cut() {
                return Ok(());
            }
            let Some(socket) = interrupt::current() else { return Err(ended()) };
            let (Some(cancel), Some(_held)) = (interrupt::cancel_handle(), Held::take()) else {
                return Err(ended());
            };
            let until = deadline(socket.started, &grant.harness, req);
            let connected = || socket.connected();
            let yes = self.accounts.cut_retry(ProviderOffer {
                cancel: &cancel,
                line: "The answer was cut off.",
                shorten: false,
                send_window: Instant::now()..until,
                connected: &connected,
            });
            if yes != Some(true) || !connected() || self.accounts.private_mode() || interrupt::cancelled() {
                return Err(ended());
            }
        }
        interrupt::pin(pin);
        *body = cut.body;
        Ok(())
    }

    /// The one send after a press goes to what the call named, as it was named.
    pub(crate) fn check_requested_named(&self, account: &str, model: &str) -> Result<(), Refusal> {
        let Some(pin) = interrupt::pinned() else { return Ok(()) };
        if pin.requested != format!("{account}/{model}") {
            return Err(stopped("The model changed. Nothing was sent again."));
        }
        Ok(())
    }

    /// And, after any move to the private lane or a sibling, to what answered before: the same model
    /// of the same account at the same address.
    pub(crate) fn check_answered(&self, target: &Target) -> Result<(), Refusal> {
        let Some(pin) = interrupt::pinned() else { return Ok(()) };
        if pin.answered != id(target) || pin.base_url != target.base_url {
            return Err(stopped("The model changed. Nothing was sent again."));
        }
        Ok(())
    }
}
