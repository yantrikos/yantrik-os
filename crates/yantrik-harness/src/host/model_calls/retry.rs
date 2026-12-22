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

impl State {
    pub(in crate::host) fn model_waits(
        &self,
        waiting: &mut HashMap<AgentId, String>,
        retries: &mut HashMap<AgentId, String>,
    ) {
        for (name, h) in &self.attached {
            for f in h.in_flight.values() {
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
}
