//! The gateway's side of an answer that stalls or is cut off ([`crate::quiet`]): which streams are
//! watched, what is kept when one ends badly, and the single question before a harness's second ask.
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;

use crate::http::Request;
use crate::log::Call;
use crate::quiet::{self, Cut, End, Label, Note, Quiet, SendWatch, Watched};
use crate::recovery::{deadline, stopped, Held};
use crate::server::ProviderOffer;
use crate::upstream::Reply;
use crate::{interrupt, Gateway, Grant, Refusal, Target};

/// Pi and Hermes both ask again by themselves after a cut.
fn watched_harness(harness: &str) -> bool {
    matches!(harness, "pi" | "hermes")
}

/// The request header a harness names the run of its request with. A label, never an authority.
pub const RUN_HEADER: &str = "x-yantrik-run";

fn id(target: &Target) -> String {
    format!("{}/{}", target.account, target.model)
}

impl Gateway {
    /// Wrap an event stream for a turn the desktop knows, so quiet and cut are seen. Any other reply,
    /// and any other caller, is passed on as it was.
    pub(crate) fn watch(&self, harness: &str, target: &Target, body: &Value, mut reply: Reply) -> (Reply, Option<Arc<Note>>) {
        let tracked = interrupt::current().is_some_and(|c| c.tracked());
        if !tracked
            || !watched_harness(harness)
            || !(200..300).contains(&reply.status)
            || !reply.content_type.contains("event-stream")
        {
            return (reply, None);
        }
        let Some(cancel) = interrupt::cancel_handle() else { return (reply, None) };
        let stream = std::mem::replace(&mut reply.body, Box::new(std::io::empty()));
        // What a cut leaves behind is set before the harness reads the error that ends the answer, so
        // its very next ask already finds it.
        let (holds, accounts, harness, goal) = (self.holds.clone(), self.accounts.clone(), harness.to_string(), body.clone());
        let (answered, base_url) = (id(target), target.base_url.clone());
        let label = interrupt::run();
        let on_cut = move |shown: bool, pressed: bool| {
            if interrupt::cancelled() {
                return;
            }
            let handle = interrupt::cancel_handle();
            let turn = accounts.turn_of(handle.as_ref());
            if shown {
                // After text or a tool call: the turn ends here and the host offers a new attempt, but
                // only for the call that carries the turn's own message. A helper's cut (a title, a
                // compaction) ends nothing and marks nothing. Both are done before the harness reads the
                // error that ends the answer, so its very next ask already finds the mark.
                if let Some(cancel) = &handle {
                    if accounts.answer_cut(cancel, pressed) {
                        holds.cuts.mark(&harness, &goal, turn, label);
                    }
                }
            } else if let (Some(agent), Some(digest), Some(requested)) =
                (interrupt::agent(), quiet::digest(&goal), interrupt::requested())
            {
                holds.cuts.record(Cut {
                    agent, turn, digest, requested, answered: answered.clone(), base_url: base_url.clone(), pressed,
                    drops: interrupt::chain().saturating_add(1), at: Instant::now(),
                });
            }
        };
        let cfg = Quiet {
            on_cut: Arc::new(on_cut),
            patience: self.holds.cuts.patience(target.local),
            accounts: self.accounts.clone(),
            cancel,
            connected: Arc::new(|| interrupt::current().is_none_or(|c| c.connected())),
            end_upstream: Arc::new(interrupt::end_upstream_of_current),
            cancelled: Arc::new(interrupt::cancelled),
        };
        let (watched, note) = Watched::new(stream, cfg);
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

    /// A drop before anything was shown, kept so the harness's own second ask is dealt with: the
    /// first goes through, a further one is held for the person. Only a hash of the goal is kept.
    pub(crate) fn keep_cut(&self, target: &Target, body: &Value, pressed: bool) {
        let (Some(agent), Some(digest), Some(requested)) =
            (interrupt::agent(), quiet::digest(body), interrupt::requested())
        else {
            return;
        };
        self.holds.cuts.record(Cut {
            agent,
            turn: self.turn(),
            digest,
            requested,
            answered: id(target),
            base_url: target.base_url.clone(),
            pressed,
            drops: interrupt::chain().saturating_add(1),
            at: Instant::now(),
        });
    }

    /// The run the request says it belongs to, when the harness is the one that has it: in flight, or
    /// cut by this gateway. Anything else (another harness's run, a finished one, garbage) is as if it
    /// were not there.
    pub(crate) fn run_label(&self, grant: &Grant, req: &Request) -> Option<Label> {
        // Only Hermes labels. From another harness the header is ignored.
        if grant.harness != "hermes" {
            return None;
        }
        let label = Label::parse(req.header(RUN_HEADER)?.trim())?;
        (self.accounts.run_in_flight(&grant.harness, label.turn) || self.holds.cuts.has_run(&grant.harness, label.turn))
            .then_some(label)
    }

    fn turn(&self) -> Option<(u64, u32)> {
        self.accounts.turn_of(interrupt::cancel_handle().as_ref())
    }

    /// After the copy: log why it ended, count what the cut call used, and deal with the cut. After
    /// text or a tool call the turn is marked cut and the host takes over (its own new attempt of the
    /// turn, offered to the person); nothing is held, replayed or replaced here. Before that, the cut
    /// is kept for the harness's own second ask.
    pub(crate) fn after_stream(&self, note: &Note, body: &Value, call: &mut Call) {
        use std::sync::atomic::Ordering::SeqCst;
        let end = note.end().unwrap_or(End::ClientGone);
        if end != End::Finished {
            call.outcome = end.outcome().into();
        }
        if matches!(end, End::ProviderCut | End::QuietEnded) {
            if !note.shown.load(SeqCst) && !note.tools.load(SeqCst) {
                interrupt::note_unshown();
            }
            // What the cut call used is counted: its prompt as sent, and the answer that reached the
            // harness. The day settles on these, and any later send reserves its own.
            if call.prompt_tokens == 0 {
                call.prompt_tokens = crate::fit::estimate(body);
                call.completion_tokens = note.bytes.load(SeqCst) / 4;
            }
        }
    }

    /// A request of a turn whose answer was cut after text ends at once, plainly: the harness ends its
    /// turn and the host offers the person a new attempt. A helper call without the goal passes.
    pub(crate) fn refuse_after_cut(&self, grant: &Grant, label: Option<Label>, body: &Value) -> Result<(), Refusal> {
        if self.holds.cuts.is_marked(&grant.harness, self.turn(), label, body) {
            return Err(stopped("The answer was cut off. Nothing was sent again."));
        }
        Ok(())
    }

    /// A harness asking again after a drop before anything was shown. The first drop is its own
    /// ordinary retry and goes through. A further drop, and any drop of a call a press started, is
    /// held for the person as a refused call is. A press sends this ask once, to the model that was
    /// answering. `Ok` goes on to send; `Err` is the harness's answer and nothing was sent.
    pub(crate) fn after_cut(&self, grant: &Grant, req: &Request, agent: &str, body: &Value) -> Result<(), Refusal> {
        let Some(cut) = self.holds.cuts.take(agent, self.turn(), body) else { return Ok(()) };
        let ended = || stopped("The offer ended. Nothing was sent again.");
        let pin = interrupt::Pin { requested: cut.requested.clone(), answered: cut.answered.clone(), base_url: cut.base_url.clone() };
        if !cut.pressed {
            if cut.drops <= 1 {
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
            let yes = self.accounts.provider_retry(ProviderOffer {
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
        // A call a press started that drops again is asked about again, not retried.
        interrupt::note_chain(1);
        interrupt::pin(pin);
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
