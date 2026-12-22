//! One question on a still open model request. The gateway retains the
//! request. Only this host's local shell callback can release the waiter.
use super::*;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub(super) struct Offer {
    key: String,
    line: String,
    until: Instant,
    press: Option<Sender<()>>,
}

/// A call with no answer byte for its threshold. It lives while the gateway holds the call quiet
/// and goes with the guard: no clock, no timer, no sweep.
pub(super) struct Quiet {
    key: String,
    since: Instant,
    /// Try again, when the harness will ask again by itself and no tool call had begun.
    press: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Held by the gateway for as long as the call is quiet. Dropping it takes the line away.
pub struct QuietGuard {
    host: Host,
    name: String,
    run: u64,
    key: String,
}

impl Drop for QuietGuard {
    fn drop(&mut self) {
        let mut state = self.host.lock();
        if let Some(f) = state.attached.get_mut(&self.name).and_then(|h| h.in_flight.get_mut(&self.run)) {
            if f.models.quiet.as_ref().is_some_and(|q| q.key == self.key) {
                f.models.quiet = None;
            }
        }
    }
}

impl Flight {
    fn may_retry(&self, host: &Host) -> bool {
        !self.models.stopped
            && !self.origin.as_ref().is_some_and(|o| o.remote)
            && self.holder(host).is_some_and(|(id, binding, clock)| {
                host.runs
                    .current
                    .get()
                    .is_some_and(|db| db.check_lease(id, binding, clock).is_ok())
            })
    }
}

impl Host {
    /// Match the very same cancellation handle registered by model_call.
    /// A name, prompt, or conversation alone cannot claim another socket.
    pub fn wait_for_model_retry(
        &self,
        cancel: &Arc<Cancel>,
        line: &str,
        shorten: bool,
        send_window: std::ops::Range<Instant>,
        connected: &dyn Fn() -> bool,
    ) -> Option<bool> {
        self.wait_for_press(cancel, line, shorten, false, send_window, connected)
    }

    /// The same one question for a harness that is asking again after its answer was cut off. A turn
    /// whose journal shows an action (a tool call, a request, a desktop action) is never offered it:
    /// asking again must not do anything twice.
    pub fn wait_for_cut_retry(
        &self,
        cancel: &Arc<Cancel>,
        line: &str,
        send_window: std::ops::Range<Instant>,
        connected: &dyn Fn() -> bool,
    ) -> Option<bool> {
        self.wait_for_press(cancel, line, false, true, send_window, connected)
    }

    fn wait_for_press(
        &self,
        cancel: &Arc<Cancel>,
        line: &str,
        shorten: bool,
        after_cut: bool,
        send_window: std::ops::Range<Instant>,
        connected: &dyn Fn() -> bool,
    ) -> Option<bool> {
        let until = send_window.end;
        let (tx, rx) = mpsc::channel();
        let tag = if shorten { "shorten" } else { "provider" };
        let key = format!("{tag}:{}", random_hex(16).ok()?);
        let (name, run) = {
            let mut state = self.lock();
            let handle = Arc::downgrade(cancel);
            let (name, run, f) = state
                .attached
                .iter_mut()
                .filter(|(name, _)| matches!(name.as_str(), "pi" | "hermes"))
                .find_map(|(name, h)| {
                    h.in_flight
                        .iter_mut()
                        .find(|(_, f)| f.models.open.iter().any(|c| c.ptr_eq(&handle)))
                        .map(|(&run, f)| (name.clone(), run, f))
                })?;
            f.models.open.retain(|c| c.strong_count() > 0);
            // Several calls at once (a helper, a side question): one question per turn, and only for the
            // call the turn is waiting on. The others get the provider's own answer, as before there
            // was any question, and their client deals with it.
            if f.models.open.len() != 1 || f.models.offer.is_some() {
                return None;
            }
            if self.paused().is_some()
                || !f.may_retry(self)
                || !connected()
                || Instant::now() >= until
                || (after_cut && self.runs.current.get().is_none_or(|db| db.saw_action(run)))
            {
                return Some(false);
            }
            f.models.offer = Some(Offer {
                key: key.clone(),
                line: line.into(),
                until,
                press: Some(tx),
            });
            (name, run)
        };
        // Only a held gateway worker waits. No host lock, timer or idle sweep.
        let pressed = loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || !connected() {
                break false;
            }
            match rx.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(()) => break true,
                Err(RecvTimeoutError::Disconnected) => break false,
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        // Delay an early press until Retry-After. Keep the same call
        // reserved and check the lease *after* the wait, before sending.
        while pressed && Instant::now() < send_window.start.min(until) && connected() {
            std::thread::sleep(
                send_window
                    .start
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(100)),
            );
        }
        let mut state = self.lock();
        let Some(f) = state.attached.get_mut(&name).and_then(|h| h.in_flight.get_mut(&run)) else {
            return Some(false);
        };
        if f.models.offer.as_ref().is_none_or(|o| o.key != key) {
            return Some(false);
        }
        f.models.offer = None;
        Some(pressed && Instant::now() < until && self.paused().is_none() && connected() && f.may_retry(self))
    }
}

impl Host {
    /// The run of the turn the call behind `cancel` belongs to.
    pub fn run_of(&self, cancel: &Arc<Cancel>) -> Option<u64> {
        let state = self.lock();
        let handle = Arc::downgrade(cancel);
        state
            .attached
            .values()
            .find_map(|h| h.in_flight.iter().find(|(_, f)| f.models.open.iter().any(|c| c.ptr_eq(&handle))).map(|(&r, _)| r))
    }

    /// The one send a press paid for is about to answer: replace the half answer on the turn by the
    /// mark that exists for it, for Pi and Hermes alike. The journal refuses it after any action.
    pub fn restart_for_press(&self, cancel: &Arc<Cancel>) -> bool {
        let state = self.lock();
        let handle = Arc::downgrade(cancel);
        let Some((run, f)) = state
            .attached
            .iter()
            .filter(|(name, _)| matches!(name.as_str(), "pi" | "hermes"))
            .find_map(|(_, h)| {
                h.in_flight.iter().find(|(_, f)| f.models.open.iter().any(|c| c.ptr_eq(&handle))).map(|(&r, f)| (r, f))
            })
        else {
            return false;
        };
        let (Some(tx), Some(holder), Some(db)) = (f.tx.as_ref(), f.holder(self), self.runs.current.get()) else {
            return false;
        };
        // The half answer's call is replaced, not left as a seam: legs before this one no longer count
        // as an interruption. This leg, and any later cut of it, still do.
        let before = f.models.legs.iter().find(|(c, _)| c.ptr_eq(&handle)).map(|(_, start)| *start);
        let payload = before.map_or_else(|| serde_json::json!({}), |b| serde_json::json!({"before": b}));
        if f.models.stopped || self.paused().is_some() || db.append_bound(run, "reply_restarted", &payload, Some(holder)).is_err() {
            return false;
        }
        tx.send(Chunk::ReplyRestarted).is_ok()
    }

    /// The call behind `cancel` has been quiet since `since`: the turn's own line counts from it, and
    /// `press`, when there is one, makes Try again available. Match the very same handle model_call
    /// registered. The line goes when the guard is dropped.
    pub fn quiet_line(
        &self,
        cancel: &Arc<Cancel>,
        since: Instant,
        press: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Option<QuietGuard> {
        let key = format!("quiet:{}", random_hex(16).ok()?);
        let mut state = self.lock();
        let handle = Arc::downgrade(cancel);
        let (name, run, f) = state
            .attached
            .iter_mut()
            .filter(|(name, _)| matches!(name.as_str(), "pi" | "hermes"))
            .find_map(|(name, h)| {
                h.in_flight
                    .iter_mut()
                    .find(|(_, f)| f.models.open.iter().any(|c| c.ptr_eq(&handle)))
                    .map(|(&run, f)| (name.clone(), run, f))
            })?;
        if f.models.stopped || f.models.open.len() != 1 {
            return None;
        }
        // A run that already acted is never offered Try again, whatever this stream held; a store
        // that cannot say counts as acted.
        let acted = self.runs.current.get().is_none_or(|db| db.saw_action(run));
        f.models.quiet = Some(Quiet { key: key.clone(), since, press: press.filter(|_| !acted) });
        Some(QuietGuard { host: self.clone(), name, run, key })
    }
}

impl State {
    pub(in crate::host) fn model_waits(
        &self,
        waiting: &mut HashMap<AgentId, String>,
        retries: &mut HashMap<AgentId, String>,
    ) {
        for (name, h) in &self.attached {
            for f in h.in_flight.values() {
                if let Some(q) = &f.models.quiet {
                    // Counted when asked for, from the instant of the last answer byte: no timer here.
                    let agent = AgentId::new(name, &f.conversation);
                    waiting.insert(agent.clone(), no_reply(q.since.elapsed()));
                    if q.press.is_some() {
                        retries.insert(agent, q.key.clone());
                    }
                    continue;
                }
                let Some(o) = &f.models.offer else { continue };
                if o.press.is_some() && Instant::now() < o.until {
                    let agent = AgentId::new(name, &f.conversation);
                    retries.insert(agent.clone(), o.key.clone());
                    waiting.insert(agent, o.line.clone());
                }
            }
        }
    }

    pub(in crate::host) fn press_model_retry(&mut self, key: &str) -> bool {
        self.attached
            .values_mut()
            .flat_map(|h| h.in_flight.values_mut())
            .filter_map(|f| f.models.offer.as_mut())
            .find(|o| o.key == key && Instant::now() < o.until)
            .and_then(|o| o.press.take())
            .is_some_and(|tx| tx.send(()).is_ok())
    }

    /// Only for a call that is still quiet, whose turn the person has not stopped and whose lease is
    /// still held. A second press finds nothing.
    pub(in crate::host) fn press_quiet(&mut self, host: &Host, key: &str) -> bool {
        let press = self
            .attached
            .values_mut()
            .flat_map(|h| h.in_flight.iter_mut())
            .find(|(_, f)| f.models.quiet.as_ref().is_some_and(|q| q.key == key))
            .filter(|(run, f)| {
                f.may_retry(host) && host.runs.current.get().is_some_and(|db| !db.saw_action(**run))
            })
            .map(|(_, f)| f)
            .and_then(|f| f.models.quiet.as_mut())
            .and_then(|q| q.press.take());
        press.map(|p| p()).is_some()
    }
}

/// The turn's own line while a call is quiet.
pub(crate) fn no_reply(quiet: Duration) -> String {
    let s = quiet.as_secs();
    format!("No reply for {s} second{}.", if s == 1 { "" } else { "s" })
}
