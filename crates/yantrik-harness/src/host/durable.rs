//! Durable delivery for attached harnesses. Only the input owner may stage or
//! restore content. The host keeps IDs and listeners, never a second transcript.
use super::*;
use crate::run_store::{self, AcceptError, Authority, ClaimError, Submission, Task};
use std::collections::BTreeMap;

const NOT_SAVED: &str = "Not started: could not be saved.";
const UNKNOWN: &str = "Could not confirm whether the turn was saved. Check its status before retrying.";
const NOT_CLAIMED: &str = "Could not claim the saved turn.";

pub(super) type Queue = BTreeMap<u64, Pending>;

pub(super) struct Pending {
    pub(super) agent: AgentId,
    // No listener survives a restart. Rejoin via take_resumed only after a successful claim.
    tx: Option<Sender<Chunk>>,
}

/// Ephemeral snapshot for the trusted shell. Never serialize or log this.
pub struct Target {
    pub agent: AgentId,
    pub pid: Option<u32>,
    pub uid: Option<u32>,
    pub session: String,
    pub token: String,
    /// A proposed fresh token for a conversation missing after restart.
    pub restoring: bool,
}

/// A temporary lack of authority must not consume the first attempt.
pub enum Resolution {
    Ready(Box<Turn>),
    Deferred,
    /// Permanently erased or revoked. Fail the turn without delivering it.
    Withdrawn,
}

/// Installed by the input owner. Both callbacks run without the host or database lock.
/// The inherited reach comparison is pure and runs inside the store transaction.
pub trait Inputs: Authority + Send + Sync {
    /// Stage immutable input and verify the caller, parent and policy before returning.
    /// Use an opaque reference. Reconcile unlinked staging objects with the store.
    fn stage(&self, target: &Target, turn: Turn) -> Result<Submission, AcceptError>;

    /// Recheck the target's binding (including on reattach), input visibility, reach,
    /// labels, budget and mode. Install the role before returning Ready. An agent name
    /// or conversation alone is never sufficient to restore authority.
    fn resolve(&self, target: &Target, turn: &run_store::Turn, task: &Task) -> Resolution;
}

pub enum Admission {
    New { task_id: u64, run_id: u64, answer: Answer },
    Existing { task_id: u64, run_id: u64 },
}

pub(super) struct Prepared {
    run_id: u64,
    target: Target,
    input: Turn,
    deadline: Option<i64>,
}

fn recover(store: &RunStore) -> Result<(Queue, u64), RunError> {
    store.orphan_unfinished()?;
    let mut queue = Queue::new();
    let mut after = 0;
    loop {
        let page = store.accepted(64, after)?;
        if page.is_empty() {
            break;
        }
        for row in page {
            after = row.run_id;
            let agent = AgentId::new(&row.harness, &row.conversation);
            queue.insert(after, Pending { agent, tx: None });
        }
    }
    Ok((queue, store.next_run_id()?))
}

impl Host {
    /// Configure a fresh host before sharing it. Missing storage or a failed recovery
    /// disables attached submissions and claims. Call once at startup, never on reconnect.
    pub fn with_required_runs(mut self, store: Option<Arc<RunStore>>, inputs: Arc<dyn Inputs>) -> Self {
        self.inputs = Some(inputs);
        self.runs = store.and_then(|store| match recover(&store) {
            Ok((queue, next)) => {
                let mut state = self.lock();
                state.next_turn = state.next_turn.max(next);
                state.issued.extend(queue.values().map(|p| p.agent.conversation().to_owned()));
                state.pending = queue;
                Some(store)
            }
            Err(e) => {
                tracing::error!(error = %e, "could not recover accepted turns");
                None
            }
        });
        self
    }

    /// Submit through the trusted owner. A caller retrying a staged request can
    /// supply the same verified submission here, without staging the input twice.
    pub fn accept_turn(
        &self,
        agent: &AgentId,
        stage: impl FnOnce(&Target, &dyn Inputs) -> Result<Submission, AcceptError>,
    ) -> Result<Admission, String> {
        if let Some(why) = self.paused() {
            return Err(why);
        }
        let store = self.runs.as_ref().ok_or(NOT_SAVED)?;
        let inputs = self.inputs.as_deref().ok_or(NOT_SAVED)?;
        if agent.conversation() == AgentId::GATEWAY || self.builtin(agent.harness()).is_some() {
            return Err(format!("{agent} cannot take an attached turn"));
        }
        let target = {
            let mut state = self.lock();
            self.reap(&mut state);
            let h = state.attached.get_mut(agent.harness()).ok_or("The harness is no longer attached.")?;
            if !h.announced.takes_turns {
                return Err("This harness takes its turns in its terminal.".into());
            }
            if agent.conversation() == AgentId::MAIN && !h.agents.contains_key(AgentId::MAIN) {
                h.agents.insert(AgentId::MAIN.into(), Agent::new(mint_token()?));
            }
            let live = h.agents.get(agent.conversation()).ok_or("This agent is no longer running.")?;
            Target::snapshot(agent.clone(), h, Some(live))?
        };
        let submission = stage(&target, inputs).map_err(explain)?;
        let mut state = self.lock();
        self.reap(&mut state);
        if let Some(why) = self.paused() {
            return Err(why);
        }
        let h = state
            .attached
            .get_mut(agent.harness())
            .filter(|h| target.matches(h))
            .ok_or("The agent changed before this turn could be saved.")?;
        let result = store.accept(agent.harness(), agent.conversation(), &submission, inputs);
        let admission = match result {
            Ok(a) => a,
            Err(AcceptError::Storage(_)) => {
                // Never repeat an uncertain write. Only a confirmed absent key
                // lets the caller tell the person that nothing was accepted.
                match store.submission_id(&submission.scope, &submission.key) {
                    Ok(None) => return Err(NOT_SAVED.into()),
                    _ => return Err(UNKNOWN.into()),
                }
            }
            Err(e) => return Err(explain(e)),
        };
        let (task_id, run_id) = match admission {
            run_store::Admission::Existing { task_id, run_id } => return Ok(Admission::Existing { task_id, run_id }),
            run_store::Admission::New { task_id, run_id } => (task_id, run_id),
        };
        let (tx, answer) = mpsc::channel();
        let live = h.agents.get_mut(agent.conversation()).expect("binding rechecked");
        live.turns = live.turns.saturating_add(1);
        let wake = h.wake.clone();
        state.pending.insert(run_id, Pending { agent: agent.clone(), tx: Some(tx) });
        state.next_turn = state.next_turn.max(run_id + 1);
        wake.notify();
        Ok(Admission::New { task_id, run_id, answer })
    }

    pub(super) fn send_checked(
        &self,
        agent: &AgentId,
        turn: Turn,
        held: impl FnOnce(&str) -> bool,
    ) -> Result<Answer, String> {
        if self.inputs.is_none() {
            return self.legacy_send(agent, turn);
        }
        match self.accept_turn(agent, |target, inputs| {
            if !held(&target.token) {
                return Err(AcceptError::Invalid("the agent changed before the turn was sent"));
            }
            inputs.stage(target, turn)
        })? {
            Admission::New { answer, .. } => Ok(answer),
            Admission::Existing { run_id, .. } => Err(format!("Already accepted as run {run_id}.")),
        }
    }

    pub(super) fn stop_pending(&self, state: &mut State, agent: &AgentId, upto: u64) -> Result<bool, RunError> {
        let ids: Vec<_> = state.pending.range(..=upto).filter(|(_, p)| &p.agent == agent).map(|(&id, _)| id).collect();
        if ids.is_empty() {
            return Ok(false);
        }
        self.cancel_pending(state, &ids)?;
        Ok(true)
    }

    pub(super) fn cancel_pending(&self, state: &mut State, ids: &[u64]) -> Result<(), RunError> {
        let store = self.runs.as_ref().ok_or_else(|| RunError::Storage(NOT_SAVED.into()))?;
        store.end_accepted(ids, RunState::Cancelled)?;
        for id in ids {
            if let Some(tx) = state.pending.remove(id).and_then(|p| p.tx) {
                let _ = tx.send(Chunk::Failed(STOPPED.into()));
            }
        }
        Ok(())
    }

    // An adapter cannot promote queued work to a running flight by naming it
    // in an attach, or revive a turn that Stop cancelled before delivery.
    pub(super) fn can_resume(&self, id: u64, harness: &str, conversation: &str) -> bool {
        if self.inputs.is_none() {
            return true;
        }
        let Some(store) = &self.runs else { return false };
        matches!(store.run(id), Ok(Some(r)) if r.harness == harness && r.conversation == conversation
            && matches!(r.state, RunState::Running | RunState::Orphaned))
    }

    // Snapshot candidates only after peer validation. Resolution may call into the
    // shell, so recheck the session, token, queue and busy state on return.
    pub(super) fn prepare_delivery(&self, params: &serde_json::Value, peer: Peer) -> Result<Option<Prepared>, String> {
        let Some(inputs) = self.inputs.as_deref() else { return Ok(None) };
        let store = self.runs.as_ref().ok_or(NOT_SAVED)?;
        if self.paused().is_some() {
            return Ok(None);
        }
        let candidates = {
            let mut state = self.lock();
            self.reap(&mut state);
            let session = Self::touch(&mut state.attached, params, peer, &*self.descends)?.session.clone();
            let (key, h) = state.attached.iter().find(|(_, h)| h.session == session).expect("touched session");
            if !h.announced.takes_turns {
                return Ok(None);
            }
            let mut candidates = Vec::new();
            let mut heads = HashSet::new();
            for (&id, p) in &state.pending {
                if p.agent.harness() != key {
                    continue;
                }
                let conv = p.agent.conversation();
                let live = h.agents.get(conv);
                if conv == AgentId::GATEWAY
                    || (conv != AgentId::MAIN && (!h.announced.conversations || !well_formed_conversation(conv)))
                {
                    continue;
                }
                let occupied = busy(h, conv);
                // Only an interrupt may pass earlier turns on a busy conversation.
                if !occupied && !heads.insert(conv) {
                    continue;
                }
                candidates.push((id, Target::snapshot(p.agent.clone(), h, live)?, occupied));
            }
            candidates
        };
        let mut deferred = HashSet::new();
        for (run_id, target, occupied) in candidates {
            if deferred.contains(&target.agent) {
                continue;
            }
            let turn = store.turn(run_id).map_err(|_| NOT_CLAIMED)?.ok_or(NOT_CLAIMED)?;
            let task = store.task(turn.task_id).map_err(|_| NOT_CLAIMED)?.ok_or(NOT_CLAIMED)?;
            let resolution = if task.spec.deadline.is_some_and(|d| d <= run_store::now_ms()) {
                Resolution::Withdrawn
            } else {
                inputs.resolve(&target, &turn, &task)
            };
            match resolution {
                Resolution::Ready(input) if !occupied || interrupts(&input.text) => {
                    return Ok(Some(Prepared { run_id, target, input: *input, deadline: task.spec.deadline }));
                }
                Resolution::Ready(_) => {}
                Resolution::Deferred => {
                    deferred.insert(target.agent);
                }
                Resolution::Withdrawn => {
                    let mut state = self.lock();
                    if state.pending.contains_key(&run_id)
                        && state.attached.get(target.agent.harness()).is_some_and(|h| target.matches(h))
                    {
                        store.end_accepted(&[run_id], RunState::Failed).map_err(|_| NOT_CLAIMED)?;
                        if let Some(tx) = state.pending.remove(&run_id).and_then(|p| p.tx) {
                            let _ = tx.send(Chunk::Failed("This saved input is no longer available.".into()));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    pub(super) fn take_waiting<'a>(
        &self,
        state: &'a mut State,
        params: &serde_json::Value,
        peer: Peer,
        prepared: Option<Prepared>,
        carries_memory: Option<bool>,
    ) -> Result<(&'a mut Attached, Option<Waiting>, String), String> {
        let capacity = counted_live(&state.attached) < protocol::MAX_LIVE_AGENTS;
        let h = Self::touch(&mut state.attached, params, peer, &*self.descends)?;
        if self.inputs.is_none() {
            let (waiting, memory) = self.take_legacy(h, carries_memory)?;
            return Ok((h, waiting, memory));
        }
        let Some(Prepared { run_id, target, input, deadline }) = prepared else { return Ok((h, None, String::new())) };
        let conversation = target.agent.conversation();
        if !state.pending.contains_key(&run_id)
            || !target.matches(h)
            || self.paused().is_some()
            || deadline.is_some_and(|d| d <= run_store::now_ms())
            || (target.restoring && !capacity)
            || (busy(h, conversation) && !interrupts(&input.text))
        {
            return Ok((h, None, String::new()));
        }
        let mut restored = Agent::new(target.token.clone());
        let live = h.agents.get_mut(conversation).unwrap_or(&mut restored);
        let memory = match (&self.memory, carries_memory) {
            (Some(policy), Some(true)) => ensure_memory_credential(live, |s| (policy.hash)(s))?,
            _ => {
                live.memory = None;
                String::new()
            }
        };
        let store = self.runs.as_ref().ok_or(NOT_SAVED)?;
        if let Err(err) = store.claim_first(run_id, &target.session, &run_id.to_string()) {
            if matches!(err, ClaimError::NotClaimable)
                && store.run(run_id).is_ok_and(|row| row.is_none_or(|r| r.state != RunState::Accepted))
            {
                if let Some(tx) = state.pending.remove(&run_id).and_then(|p| p.tx) {
                    let _ = tx.send(Chunk::Failed(NOT_CLAIMED.into()));
                }
                return Ok((h, None, String::new()));
            }
            return Err(NOT_CLAIMED.into());
        }
        if target.restoring {
            restored.turns = 1;
            h.agents.insert(conversation.to_owned(), restored);
        }
        let pending = state.pending.remove(&run_id).expect("present through claim");
        let tx = pending.tx.unwrap_or_else(|| {
            let (tx, answer) = mpsc::channel();
            state.resumed.push(Resumed { agent: pending.agent, prompt: input.text.clone(), answer });
            tx
        });
        let assignment = Assignment {
            turn_id: run_id,
            text: input.text,
            context: input.context,
            conversation: conversation.to_owned(),
            agent_token: target.token,
            memory_credential: String::new(),
            memory_url: String::new(),
            origin: input.origin,
            options: input.options.filter(|o| !o.is_empty()),
        };
        Ok((h, Some(Waiting { assignment, tx }), memory))
    }

    fn take_legacy(
        &self,
        harness: &mut Attached,
        carries_memory: Option<bool>,
    ) -> Result<(Option<Waiting>, String), String> {
        let next = match (&self.memory, carries_memory) {
            // A turn that became ready after the grants were asked waits for the next poll, a
            // fifth of a second, rather than going out with nothing decided about it.
            (Some(_), None) => None,
            _ => Self::next_waiting(harness),
        };

        // The credential is settled before the turn leaves the queue, so a failure to mint one
        // leaves the turn waiting rather than lost.
        let memory_credential = match (next, &self.memory, carries_memory) {
            (Some(i), Some(policy), Some(granted)) => {
                match harness.agents.get_mut(&harness.queued[i].assignment.conversation) {
                    Some(agent) if granted => ensure_memory_credential(agent, |s| (policy.hash)(s))?,
                    Some(agent) => {
                        // No grant now: whatever it was handed before is withdrawn, so the memory
                        // server finds nothing behind it.
                        agent.memory = None;
                        String::new()
                    }
                    None => String::new(),
                }
            }
            _ => String::new(),
        };
        Ok((next.and_then(|i| harness.queued.remove(i)), memory_credential))
    }

    fn legacy_send(&self, agent: &AgentId, turn: Turn) -> Result<Answer, String> {
        if let Some(why) = self.paused() {
            return Err(why);
        }
        let harness_id = agent.harness();
        if self.builtin(harness_id).is_some() {
            return Err(format!("`{harness_id}` is built into the shell and answers in the Lens; it holds no agents"));
        }
        let conversation = agent.conversation().to_string();
        if conversation == AgentId::GATEWAY {
            return Err(format!("`{agent}` is the gateway's own background work and takes no turns from the desktop"));
        }
        let mut state = self.lock();
        self.reap(&mut state);
        let st = &mut *state;
        let harness = st
            .attached
            .get_mut(harness_id)
            .ok_or_else(|| format!("`{harness_id}` is no longer attached, so `{agent}` cannot answer"))?;
        if !harness.announced.takes_turns {
            return Err(format!("`{harness_id}` takes its turns in its terminal; leave it a note instead"));
        }
        if !harness.agents.contains_key(&conversation) {
            if conversation != AgentId::MAIN {
                return Err(format!(
                    "there is no agent `{agent}` any more: it was stopped, or `{harness_id}` \
                     restarted since it began"
                ));
            }
            harness.agents.insert(conversation.clone(), Agent::new(mint_token()?));
        }
        let live = harness.agents.get_mut(&conversation).expect("present or just made");
        live.turns += 1;
        let agent_token = live.token.clone();

        let turn_id = st.next_turn;
        st.next_turn += 1;
        let (tx, rx) = mpsc::channel();
        harness.queued.push_back(Waiting {
            assignment: Assignment {
                turn_id,
                text: turn.text,
                context: turn.context,
                conversation,
                agent_token,
                // Decided when the harness takes the turn, not now: see `poll`.
                memory_credential: String::new(),
                memory_url: String::new(),
                origin: turn.origin,
                options: turn.options.filter(|o| !o.is_empty()),
            },
            tx,
        });
        harness.wake.notify();
        Ok(rx)
    }
}

fn explain(e: AcceptError) -> String {
    match e {
        AcceptError::Storage(_) => NOT_SAVED.into(),
        other => other.to_string(),
    }
}

fn busy(h: &Attached, conversation: &str) -> bool {
    h.in_flight.values().any(|f| f.conversation == conversation && f.holds_conversation())
}

impl Target {
    fn snapshot(agent: AgentId, h: &Attached, live: Option<&Agent>) -> Result<Self, String> {
        Ok(Self {
            agent,
            pid: h.pid,
            uid: h.uid,
            session: h.session.clone(),
            token: match live {
                Some(a) => a.token.clone(),
                None => mint_token()?,
            },
            restoring: live.is_none(),
        })
    }

    fn matches(&self, h: &Attached) -> bool {
        h.session == self.session
            && match h.agents.get(self.agent.conversation()) {
                Some(a) => !self.restoring && same_secret(&a.token, &self.token),
                None => self.restoring,
            }
    }
}

#[cfg(test)]
mod tests;
