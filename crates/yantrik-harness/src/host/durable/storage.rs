//! Publish storage and the recovered queue together, including on a later send.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

#[derive(Default)]
pub(in crate::host) struct Stores {
    pub(in crate::host) current: OnceLock<Arc<RunStore>>,
    opening: Mutex<()>,
    retry: Mutex<Option<std::time::Instant>>,
    pub(super) claimed: Mutex<Vec<AgentId>>,
    dirty: AtomicBool,
}

impl From<Arc<RunStore>> for Stores {
    fn from(store: Arc<RunStore>) -> Self {
        Self { current: OnceLock::from(store), ..Self::default() }
    }
}

impl Stores {
    pub(in crate::host) fn retired(&self) {
        self.dirty.store(true, Ordering::Release);
    }
}

impl Host {
    /// Configure a fresh host before sharing it. Missing storage or a failed recovery
    /// disables attached submissions and claims. Call once at startup, never on reconnect.
    pub fn with_required_runs(mut self, store: Option<Arc<RunStore>>, inputs: Arc<dyn Inputs>) -> Self {
        self.inputs = Some(inputs);
        self.runs = Default::default();
        if let Some(store) = store {
            if let Err(e) = self.publish_runs(store) {
                tracing::error!(error = %e, "could not recover accepted turns");
            }
        }
        self
    }

    pub fn take_retired_inputs(&self) -> bool {
        self.runs.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn with_retryable_runs(self, inputs: Arc<dyn Inputs>) -> Self {
        let host = self.with_required_runs(None, inputs.clone());
        if let Err(why) = host.ensure_runs(inputs.as_ref()) {
            tracing::warn!(%why, "storage unavailable, will retry on poll or send");
        }
        host
    }

    pub(super) fn publish_runs(&self, store: Arc<RunStore>) -> Result<(), RunError> {
        let mut retries = Queue::new();
        let frozen = self.freeze_runs(&store, &mut retries)?;
        let (mut queue, next) = recover(&store)?;
        if let Some(inputs) = &self.inputs {
            for (&id, pending) in &mut queue {
                if let Some((name, tx)) = inputs.rejoin(id, &pending.agent) {
                    pending.tx = Some(tx);
                    pending.rejoined = Some(name);
                }
            }
        }
        // Already rejoined by freeze_runs. A second listener would
        // produce another answer row for the very same submission.
        queue.append(&mut retries);
        let mut state = self.lock();
        state.next_turn = state.next_turn.max(next);
        state.issued.extend(queue.values().map(|p| p.agent.conversation().to_owned()));
        state.issued.extend(frozen.values().map(|f| f.agent.conversation().to_owned()));
        state.frozen = frozen;
        state.pending = queue;
        self.runs.current.set(store).map_err(|_| RunError::Storage("store already open".into()))
    }

    pub(super) fn ensure_runs(&self, inputs: &dyn Inputs) -> Result<&Arc<RunStore>, String> {
        if let Some(store) = self.runs.current.get() {
            return Ok(store);
        }
        let _guard = self.runs.opening.lock().unwrap_or_else(|e| e.into_inner());
        if self.runs.current.get().is_none() {
            self.publish_runs(inputs.reopen()?).map_err(|e| {
                tracing::warn!(error = %e, "could not recover queued turns");
                "Could not restore saved messages. Check disk space and try sending again."
            })?;
        }
        self.runs.current.get().ok_or_else(|| NOT_SAVED.into())
    }

    /// A recovered listener can be present before delivery. Start its role clock only on claim.
    pub fn take_rejoined_claims(&self) -> Vec<AgentId> {
        std::mem::take(&mut *self.runs.claimed.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn poll_runs(&self, inputs: &dyn Inputs) -> Result<&Arc<RunStore>, String> {
        use std::time::{Duration, Instant};
        let mut retry = self.runs.retry.lock().unwrap_or_else(|e| e.into_inner());
        if self.runs.current.get().is_none() && retry.is_some_and(|at| Instant::now() < at) {
            return Err(NOT_SAVED.into());
        }
        let result = self.ensure_runs(inputs);
        if result.is_err() {
            *retry = Some(Instant::now() + Duration::from_secs(5));
        }
        result
    }

    /// The first queued turn in each conversation, including before reattach.
    /// Read only in-memory state. Never expose peer or session identifiers.
    pub fn waiting_turns(&self) -> HashMap<AgentId, String> {
        self.waiting_snapshot().0
    }

    /// A single coherent view for the Agents sweep, following list().
    /// Never reap a second time just to draw the button.
    pub fn waiting_snapshot(&self) -> (HashMap<AgentId, String>, HashMap<AgentId, String>) {
        let paused = self.paused().is_some();
        let state = self.lock();
        let mut retries = HashMap::new();
        let mut waiting = HashMap::new();
        for f in state.frozen.values() {
            waiting.insert(
                f.agent.clone(),
                format!("Waiting for {} to reconnect.", f.agent.harness()),
            );
        }
        for p in state.pending.values() {
            if waiting.contains_key(&p.agent) {
                continue;
            }
            if let Some(o) = &p.retry {
                if !o.withdrawn && !o.pressed {
                    retries.insert(p.agent.clone(), o.key.clone());
                }
                let line = if o.withdrawn {
                    leased::PAUSED
                } else if o.pressed {
                    "Reconnecting…"
                } else if o.cut {
                    "The answer was cut off."
                } else {
                    "Pi stopped before it started any action."
                };
                waiting.insert(p.agent.clone(), line.into());
                continue;
            }
            let mind = p.agent.harness();
            let why = if paused {
                "Paused by private mode.".into()
            } else if let Some(h) = state.attached.get(mind) {
                match &p.waiting {
                    Some((why, session)) if session == &h.session => (*why).to_string(),
                    _ if busy(h, p.agent.conversation()) => "Waiting for the current turn to finish.".into(),
                    _ => format!("Waiting for {} to pick up the message.", h.announced.name),
                }
            } else {
                let name = p.rejoined.as_deref().unwrap_or(mind);
                format!("Saved. Waiting for {name} to reconnect.")
            };
            waiting.insert(p.agent.clone(), why);
        }
        state.model_waits(&mut waiting, &mut retries);
        (waiting, retries)
    }
}
