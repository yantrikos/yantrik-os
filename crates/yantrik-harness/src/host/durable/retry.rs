//! A retry is a live, local capability of the shell. Reopening may restore
//! the question, never a previous shell's button, card or press.
use super::*;
use run_store::LeaseId;

#[derive(Clone, Copy)]
pub enum RetryControl {
    Lens,
    Agents,
    Card,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryOffer {
    pub agent: AgentId,
    pub run: u64,
    pub generation: u64,
    key: String,
}
impl RetryOffer {
    pub fn key(&self) -> String {
        self.key.clone()
    }
}

pub(in crate::host) struct WaitingPress {
    pub(super) id: LeaseId,
    pub(super) old_session: String,
    pub(super) until: i64,
    pub(super) pressed: bool,
    pub(super) withdrawn: bool,
    /// The turn's answer was cut off after text, rather than the harness stopping.
    pub(super) cut: bool,
    pub(super) key: String,
    wall_end: i64,
}
impl Pending {
    pub(in crate::host) fn wait_for_press(
        agent: AgentId,
        tx: Sender<Chunk>,
        id: LeaseId,
        old_session: String,
        until: i64,
        now: i64,
        asked: Asked,
    ) -> Self {
        Self {
            agent,
            asked: Some(asked),
            tx: Some(tx),
            rejoined: None,
            recovery_token: Default::default(),
            waiting: None,
            retry: Some(WaitingPress {
                id,
                old_session,
                until,
                pressed: false,
                withdrawn: false,
                cut: false,
                key: format!("{}:{}", id.run_id, id.generation),
                wall_end: run_store::now_ms().saturating_add(until.saturating_sub(now)),
            }),
        }
    }
    /// The turn's answer was cut off after text: the offer says so, and is otherwise the same.
    pub(in crate::host) fn cut(mut self) -> Self {
        if let Some(o) = self.retry.as_mut() {
            o.cut = true;
        }
        self
    }
    /// The saved display was rejoined by the input owner. There is no
    /// session from the old host in this process. Every claim still needs
    /// a verified, leased attachment and a fresh resolution of the input.
    pub(in crate::host) fn cold_retry(
        agent: AgentId,
        tx: Sender<Chunk>,
        id: LeaseId,
        until: i64,
        now: i64,
        nonce: String,
    ) -> Self {
        let mut p = Self::wait_for_press(agent, tx, id, String::new(), until, now, Asked::default());
        p.asked = None;
        p.rejoined = Some("Pi".into());
        p.retry.as_mut().unwrap().key = format!("{}:{}:{nonce}", id.run_id, id.generation);
        p
    }
}

impl Host {
    pub fn retry_offers(&self) -> Vec<RetryOffer> {
        let mut state = self.lock();
        self.reap(&mut state);
        if state.pending.values().any(|p| p.retry.is_some()) {
            self.expire_retries(&mut state, Some((self.boot_clock)().elapsed_ms));
        }
        state
            .pending
            .iter()
            .filter_map(|(&run, p)| {
                let o = p.retry.as_ref()?;
                (!o.pressed && !o.withdrawn).then(|| RetryOffer {
                    agent: p.agent.clone(),
                    run,
                    generation: o.id.generation,
                    key: o.key.clone(),
                })
            })
            .collect()
    }

    /// Only the shell's pointer callbacks or a fresh, spent approval card.
    pub fn press_retry(&self, key: &str, control: RetryControl) -> Result<(), String> {
        let mut state = self.lock();
        self.reap(&mut state);
        let stale = "That retry is no longer available.";
        if key.starts_with("provider:") || key.starts_with("shorten:") {
            if self.paused().is_some() || matches!(control, RetryControl::Card) || !state.press_model_retry(key) {
                return Err(stale.into());
            }
            return Ok(());
        }
        // A quiet answer's Try again (#1888): the same pointer-only rule, one press.
        if key.starts_with("quiet:") {
            if self.paused().is_some() || matches!(control, RetryControl::Card) || !state.press_quiet(self, key) {
                return Err(stale.into());
            }
            return Ok(());
        }
        if self.paused().is_some() {
            return Err(stale.into());
        }
        let (run, _) = key.split_once(':').ok_or(stale)?;
        let run = run.parse::<u64>().map_err(|_| stale)?;
        let p = state.pending.get_mut(&run).ok_or(stale)?;
        let o = p.retry.as_mut().ok_or(stale)?;
        if o.withdrawn || o.pressed || o.key != key {
            return Err(stale.into());
        }
        let source = match control {
            RetryControl::Lens => "lens",
            RetryControl::Agents => "agents",
            RetryControl::Card => "card",
        };
        self.runs
            .current
            .get()
            .ok_or(stale)?
            .press_retry(o.id, (self.boot_clock)(), o.until, source)
            .map_err(|_| stale)?;
        o.pressed = true;
        let mind = p.agent.harness().to_string();
        if let Some(h) = state.attached.get(&mind) {
            h.wake.notify()
        }
        Ok(())
    }

    pub(in crate::host) fn expire_retries(&self, state: &mut State, elapsed: Option<i64>) {
        // No extra timer, disk access or clock read at idle. The existing
        // reaper checks a wall cutoff for cleanup; claim checks boot time too.
        if !state.pending.values().any(|p| p.retry.is_some()) {
            return;
        }
        let paused = self.paused().is_some();
        let now = run_store::now_ms();
        let Some(db) = self.runs.current.get() else { return };
        state.pending.retain(|_, p| {
            let Some(o) = p.retry.as_mut() else { return true };
            if !paused && now < o.wall_end && elapsed.is_none_or(|ms| ms < o.until) && !o.withdrawn {
                return true;
            }
            o.withdrawn = true;
            if db.close_fenced(o.id).is_err() {
                return true;
            }
            self.runs.retired();
            if let Some(tx) = p.tx.take() {
                let _ = tx.send(Chunk::Failed(
                    if paused {
                        "Private mode ended the retry."
                    } else {
                        "The time to try again has passed."
                    }
                    .into(),
                ));
            }
            false
        })
    }
}
