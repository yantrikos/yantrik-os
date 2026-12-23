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

    /// Let go of the open calls without stopping them: the turn is over, the answer being written is not.
    pub(super) fn forget_calls(&mut self) {
        self.open.clear();
        self.quiet = None;
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub(super) fn new(text: &str) -> Self {
        let text = text.trim();
        Self {
            prompt: (!text.is_empty()).then(|| (text.len(), Sha256::digest(text).into())),
            open: Vec::new(),
            offer: None,
            quiet: None,
            legs: Vec::new(),
            stopped: false,
        }
    }

    // Pi can prepend desktop notes. Compare the end of the user message,
    // without copying prompts into the connection registry or the journal.
    fn matches(&self, user: &str) -> bool {
        let Some((len, digest)) = self.prompt else { return false };
        let bytes = user.trim_end().as_bytes();
        let Some(start) = bytes.len().checked_sub(len) else { return false };
        (start == 0 || bytes[start - 1] == b'\n') && <[u8; 32]>::from(Sha256::digest(&bytes[start..])) == digest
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

impl Drop for Models {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Host {
    /// An unrelated background request has no agent. Never pick an arbitrary
    /// sibling when two conversations are running under one harness.
    pub fn model_call(
        &self,
        harness: &str,
        user: Option<&str>,
        cancel: Arc<Cancel>,
    ) -> Result<Option<ModelCall>, &'static str> {
        let mut state = self.lock();
        let Some(h) = state.attached.get_mut(harness) else { return Ok(None) };
        if h.in_flight.is_empty() {
            return Ok(None);
        }
        let mut matching = h.in_flight.iter().filter(|(_, f)| {
            h.in_flight.len() == 1 || user.is_some_and(|text| f.models.matches(text))
        });
        // Attribution is optional. A shared brief or an unrecognised message
        // still has its harness grant and the gateway's global Private cut.
        // No sibling gets a Stop handle (or a delivery record) by guesswork.
        let Some((&run, _)) = matching.next() else { return Ok(None) };
        if matching.next().is_some() {
            return Ok(None);
        }
        let f = h.in_flight.get_mut(&run).unwrap();
        if f.models.stopped {
            return Err("This turn has stopped.");
        }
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
