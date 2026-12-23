//! Associate a model connection with the turn that can stop it. This
//! correlation grants no authority. The gateway still authenticates the
//! harness, and only the host owns the run and its lease.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::Weak;

mod retry;

pub const INTERRUPTED: &str = "Reply interrupted. Check the answer before using it.";
type Cancel = dyn Fn() + Send + Sync;
pub type ModelCall = (AgentId, Box<dyn FnOnce()>);

#[derive(Default)]
pub(super) struct Models {
    prompt: Option<(usize, [u8; 32])>,
    open: Vec<Weak<Cancel>>,
    /// The open calls that carry the turn's own message as the person's last word: only these are
    /// the turn's answer. Any other (a title, a compaction) is a helper, and its cut ends nothing.
    own: Vec<Weak<Cancel>>,
    /// This run has sent a labelled request: from then on a request of it without a label is a
    /// helper's, never the turn's own by its words. Another run, one that never labelled, is judged
    /// by its words as before.
    labelled: bool,
    offer: Option<retry::Offer>,
    /// A call that has gone quiet: the turn's line counts, and Try again may be offered (#1888).
    quiet: Option<retry::Quiet>,
    /// Hermes calls of this shell that have not ended, by the start they wrote. A call the gateway
    /// dropped without a delivery is gone from here, so its start counts as cut.
    legs: Vec<(Weak<Cancel>, i64)>,
    stopped: bool,
}

impl Models {
    pub(super) fn open_has(&self, handle: &Weak<Cancel>) -> bool {
        self.open.iter().any(|c| c.ptr_eq(handle))
    }

    pub(super) fn is_own(&self, handle: &Weak<Cancel>) -> bool {
        self.own.iter().any(|c| c.ptr_eq(handle))
    }

    /// Let go of the one call that was cut, without stopping it: the turn is over, the answer being
    /// written is not. Its other calls (helpers) stay, so Stop reaches them or they end with the turn.
    pub(super) fn forget_call(&mut self, handle: &Weak<Cancel>) {
        self.open.retain(|c| !c.ptr_eq(handle));
        self.own.retain(|c| !c.ptr_eq(handle));
        self.quiet = None;
    }

    /// The turn's own message, as a fingerprint, for the cut turns that are remembered.
    pub(super) fn prompt(&self) -> Option<(usize, [u8; 32])> {
        self.prompt
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub(super) fn new(text: &str) -> Self {
        let text = text.trim();
        Self {
            prompt: (!text.is_empty()).then(|| (text.len(), Sha256::digest(text).into())),
            open: Vec::new(),
            own: Vec::new(),
            labelled: false,
            offer: None,
            quiet: None,
            legs: Vec::new(),
            stopped: false,
        }
    }

    // Pi can prepend desktop notes. Compare the end of the user message,
    // without copying prompts into the connection registry or the journal.
    fn matches(&self, user: &str) -> bool {
        self.prompt.is_some_and(|p| suffix_is(p, user))
    }

    /// The starts whose calls are still running.
    pub(super) fn running(&self) -> Vec<i64> {
        self.legs.iter().filter(|(c, _)| c.strong_count() != 0).map(|(_, start)| *start).collect()
    }

    pub(super) fn stop(&mut self) {
        self.stopped = true;
        self.offer = None;
        self.quiet = None;
        for call in self.open.drain(..).filter_map(|c| c.upgrade()) {
            call();
        }
    }
}

fn suffix_is((len, digest): (usize, [u8; 32]), user: &str) -> bool {
    let bytes = user.trim_end().as_bytes();
    let Some(start) = bytes.len().checked_sub(len) else { return false };
    (start == 0 || bytes[start - 1] == b'\n') && <[u8; 32]>::from(Sha256::digest(&bytes[start..])) == digest
}

/// Whether a user message holds the turn's words: at its start, after a line break or after a colon
/// and a space (Hermes puts recalled memory after the words, and a reset's preface before them).
/// The words end their line: "ok" is not in "Status: ok, clock changed".
fn holds_goal((len, digest): (usize, [u8; 32]), text: &str) -> bool {
    let bytes = text.as_bytes();
    if len == 0 || bytes.len() < len {
        return false;
    }
    let ends = |end: usize| {
        let rest = &bytes[end..];
        matches!(rest.first(), None | Some(b'\n')) || rest.starts_with(b"\r\n") || rest.trim_ascii().is_empty()
    };
    (0..=bytes.len() - len).any(|start| {
        ends(start + len)
            && (start == 0 || bytes[start - 1] == b'\n' || (start >= 2 && &bytes[start - 2..start] == b": "))
            && <[u8; 32]>::from(Sha256::digest(&bytes[start..start + len])) == digest
    })
}

/// How long the words of a turn that was cut stay known: a late request of it is never taken for a
/// sibling's or a helper's.
pub(super) const CUT_MEMORY: std::time::Duration = std::time::Duration::from_secs(300);

impl Drop for Models {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Host {
    /// A main request of the turn that carries a tool's result after the person's message: whatever
    /// that tool did, it did. The run counts as acted, as one that used the desktop's door does.
    /// Only the run's own request counts (labelled so, or matched by its words where there is no
    /// label): a helper's call that carries tool results (a review) marks nothing.
    pub fn note_tool_result(&self, cancel: &Arc<Cancel>) {
        let state = self.lock();
        let handle = Arc::downgrade(cancel);
        let Some((id, binding, now)) = state.attached.values().find_map(|h| {
            h.in_flight.values().find(|f| f.models.is_own(&handle)).and_then(|f| f.holder(self))
        }) else {
            return;
        };
        if let Some(db) = self.runs.current.get() {
            let _ = db.desktop_action(id, binding, now);
        }
    }

    /// Whether the harness has this run in flight: a label naming one that is not is not believed.
    pub fn run_in_flight(&self, harness: &str, run: u64) -> bool {
        self.lock().attached.get(harness).is_some_and(|h| h.in_flight.contains_key(&run))
    }

    /// The words of the turn the call behind `cancel` is for, as a test of a user message: whether it
    /// ends with them. For a labelled request to find the person's goal by the run's own words.
    pub fn goal_words(&self, cancel: &Arc<Cancel>) -> Option<Box<dyn Fn(&str) -> bool + Send>> {
        let state = self.lock();
        let handle = Arc::downgrade(cancel);
        let prompt = state.attached.values().find_map(|h| {
            h.in_flight.values().find(|f| f.models.open_has(&handle)).and_then(|f| f.models.prompt())
        })?;
        Some(Box::new(move |text| holds_goal(prompt, text)))
    }

    /// An unrelated background request has no agent. Never pick an arbitrary
    /// sibling when two conversations are running under one harness.
    pub fn model_call(
        &self,
        harness: &str,
        user: Option<&str>,
        cancel: Arc<Cancel>,
    ) -> Result<Option<ModelCall>, &'static str> {
        self.model_call_labelled(harness, user, None, cancel)
    }

    /// [`Host::model_call`] for a harness that says which run a request belongs to (Hermes, by a
    /// label the gateway has checked). The label grants nothing: it only says which of this harness's
    /// own runs the request is for.
    /// - `run_label`: that run's own request, whatever its text (memory after the words, a reset's preface,
    ///   a continuation). A run that is not in flight (it was cut) has no call to track: `None`.
    /// - no label, and the run it is tied to has already sent a labelled request: a helper's, tracked
    ///   for Stop when one run is in flight, never the turn's own. Per run, with no clock.
    /// - no label, and no such run: the person's words decide, as for a harness that does not label (Pi).
    pub fn model_call_labelled(
        &self,
        harness: &str,
        user: Option<&str>,
        run_label: Option<u64>,
        cancel: Arc<Cancel>,
    ) -> Result<Option<ModelCall>, &'static str> {
        let mut state = self.lock();
        state.cut_prompts.retain(|c| c.at.elapsed() < CUT_MEMORY);
        // The words of a turn that was cut are its own: with one turn left in flight they are still
        // not that turn's, whatever "the only one left" would say.
        let of_a_cut_turn = user.is_some_and(|text| {
            state.cut_prompts.iter().any(|c| c.harness == harness && suffix_is(c.prompt, text))
        });
        let Some(h) = state.attached.get_mut(harness) else { return Ok(None) };
        if h.in_flight.is_empty() {
            return Ok(None);
        }
        let chosen = match run_label {
            Some(run) => h.in_flight.contains_key(&run).then_some(run),
            None => {
                let mut matching = h.in_flight.iter().filter(|(_, f)| {
                    (h.in_flight.len() == 1 && !of_a_cut_turn)
                        || (!f.models.labelled && user.is_some_and(|text| f.models.matches(text)))
                });
                let first = matching.next().map(|(&run, _)| run);
                // Attribution is optional. A shared brief or an unrecognised message
                // still has its harness grant and the gateway's global Private cut.
                // No sibling gets a Stop handle (or a delivery record) by guesswork.
                if matching.next().is_some() { None } else { first }
            }
        };
        let Some(run) = chosen else { return Ok(None) };
        let run_named = run_label.is_some();
        let f = h.in_flight.get_mut(&run).unwrap();
        if f.models.stopped {
            return Err("This turn has stopped.");
        }
        let helper_of_a_labelled_run = !run_named && f.models.labelled;
        let agent = AgentId::new(harness, &f.conversation);
        let record = if harness == "hermes" {
            let db = self.runs.current.get().ok_or(leased::PAUSED)?;
            let holder = f.holder(self);
            let attempt = db.lease(run).map_err(|_| leased::PAUSED)?.map_or(1, |l| l.attempt_no);
            let start = db.append_bound(run, "model_started", &serde_json::json!({"attempt":attempt}), holder)
                .map_err(|_| leased::PAUSED)?;
            Some((self.clone(), start))
        } else {
            None
        };
        f.models.open.retain(|c| c.strong_count() != 0);
        f.models.open.push(Arc::downgrade(&cancel));
        f.models.own.retain(|c| c.strong_count() != 0);
        // A label names the turn's own request; without one, a run that has labelled has none.
        if run_named {
            f.models.labelled = true;
        }
        if run_named || (!helper_of_a_labelled_run && user.is_some_and(|text| f.models.matches(text))) {
            f.models.own.push(Arc::downgrade(&cancel));
        }
        f.models.legs.retain(|(c, _)| c.strong_count() != 0);
        if let Some((_, start)) = &record {
            f.models.legs.push((Arc::downgrade(&cancel), *start as i64));
        }
        Ok(Some((agent, Box::new(move || {
            if let Some((host, start)) = record {
                let state = host.lock();
                if let Some(f) = state.attached.get("hermes").and_then(|h| h.in_flight.get(&run)) {
                    host.record("model delivery", run, |db| {
                        db.append_bound(run, "model_delivered", &serde_json::json!({"start":start}), f.holder(&host))
                    });
                }
            }
            drop(cancel);
        }))))
    }
}
