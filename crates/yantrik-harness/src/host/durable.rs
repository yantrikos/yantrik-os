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
    pub(super) retry: Option<retry::WaitingPress>,
    // No listener survives a restart. Rejoin via take_resumed only after a successful claim.
    tx: Option<Sender<Chunk>>,
    rejoined: Option<String>,
    // Reuse the proposed identity if polls race or a claim rolls back.
    // Otherwise each retry publishes a new role binding before delivery. Also the new
    // token of a turn that was asked in another way than the last.
    recovery_token: std::sync::OnceLock<String>,
    // How it was asked. `None` for one of an earlier shell: the owner kept that with the input.
    asked: Option<Asked>,
    waiting: Option<(&'static str, String)>,
}

/// Ephemeral snapshot for the trusted shell. Never serialize or log this.
pub struct Target {
    pub agent: AgentId,
    pub pid: Option<u32>,
    pub uid: Option<u32>,
    pub session: String,
    /// The token the agent has now.
    pub token: String,
    /// The ones it had before, which still name it.
    pub earlier: Vec<String>,
    /// All it answers to, as it stands now. `None` for an agent that is still to be made.
    pub(super) keys: Option<Keys>,
    /// The token this turn will carry instead, when it was asked in another way than the last.
    pub(super) fresh: Option<String>,
    /// A proposed fresh token for a conversation missing after restart.
    pub restoring: bool,
}

/// A temporary lack of authority must not consume the first attempt.
pub enum Resolution {
    Ready(Box<Turn>),
    Deferred,
    /// The adapter returned but does not own this input.
    Unbound,
    /// Permanently erased or revoked. Fail the turn without delivering it.
    Withdrawn,
}

/// Installed by the input owner. The input callbacks run without the host or database lock.
/// The inherited reach comparison is pure and runs inside the store transaction.
pub trait Inputs: Authority + Send + Sync + std::any::Any {
    /// Required-mode owners can retry an unavailable store on the next send.
    fn reopen(&self) -> Result<Arc<RunStore>, String> {
        Err(NOT_SAVED.into())
    }

    /// The acceptance attempt ended, including a rollback. The owner may now
    /// reconcile this object against committed records. Called outside locks.
    /// Attach a desktop listener to an accepted turn without claiming or authorizing it.
    fn rejoin(&self, _id: u64, _agent: &AgentId) -> Option<(String, Sender<Chunk>)> { None }
    fn submitted(&self, _input_ref: &str) {}

    /// Synchronous revocation hook. Must not reenter the host.
    fn fenced(&self, _agent: &AgentId) {}

    /// Stage immutable input and verify the caller, parent and policy before returning.
    /// Use an opaque reference. Reconcile unlinked staging objects with the store.
    fn stage(&self, target: &Target, turn: Turn) -> Result<Submission, AcceptError>;

    /// Recheck the target's binding (including on reattach), input visibility, reach,
    /// labels, budget and mode. Install the role before returning Ready. An agent name
    /// or conversation alone is never sufficient to restore authority.
    fn resolve(&self, target: &Target, turn: &run_store::Turn, task: &Task) -> Resolution;
}

struct Staged<'a>(&'a dyn Inputs, &'a str);

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        self.0.submitted(self.1);
    }
}

mod parent;
pub(super) mod retry;
mod storage;
pub(super) use storage::Stores;
pub use parent::Parent;

pub enum Admission {
    New { task_id: u64, run_id: u64, answer: Answer },
    Existing { task_id: u64, run_id: u64 },
}

pub(super) struct Prepared {
    run_id: u64,
    target: Target,
    input: Result<Box<Turn>, &'static str>,
    deadline: Option<i64>,
    asked: Asked,
}

impl Prepared {
    pub(super) fn ready(&self) -> bool {
        self.input.is_ok()
    }
}

/// A completed poll can be idle (no waiting turn).
pub(super) type Delivery<'a> = (&'a mut Attached, Option<Waiting>, String, Option<leased::Right>);

const UNREADABLE: &str = "The saved turn or its task could not be read.";
const REFUSED: &str = "The saved turn is no longer eligible for its first attempt.";

fn fail_pending(store: &RunStore, pending: &mut Queue, id: u64, reason: &'static str) -> Result<(), String> {
    let failed = store.fail_accepted(id, reason).map_err(|_| NOT_CLAIMED)?;
    if let Some(tx) = pending.remove(&id).and_then(|p| p.tx) {
        let _ = tx.send(Chunk::Failed(if failed { reason } else { NOT_CLAIMED }.into()));
    }
    Ok(())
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
            queue.insert(after, Pending { retry: None, rejoined: None, agent, tx: None, recovery_token: Default::default(), asked: None, waiting: None });
        }
    }
    Ok((queue, store.next_run_id()?))
}

impl Host {
    pub fn input_owner(&self) -> Option<&dyn Inputs> {
        self.inputs.as_deref()
    }

    /// Submit through the trusted owner. A caller retrying a staged request can
    /// supply the same verified submission here, without staging the input twice.
    /// A replay brings no word of how it was asked: the owner has it with the input.
    pub fn accept_turn(
        &self,
        agent: &AgentId,
        stage: impl FnOnce(&Target, &dyn Inputs) -> Result<Submission, AcceptError>,
    ) -> Result<Admission, String> {
        self.admit(agent, None, false, None, stage)
    }

    /// A fresh send has a listener even when we had to confirm its commit by
    /// reading the key. Replays through accept_turn still only return IDs.
    /// `asked`: how the turn was asked ([`Turn::witness`]), for its token.
    pub fn send_staged(
        &self,
        agent: &AgentId,
        parent: Option<&Parent>,
        asked: Asked,
        stage: impl FnOnce(&Target, &dyn Inputs) -> Result<Submission, AcceptError>,
    ) -> Result<Answer, String> {
        match self.admit(agent, parent, true, Some(asked), stage)? {
            Admission::New { answer, .. } => Ok(answer),
            Admission::Existing { run_id, .. } => {
                let (tx, rx) = mpsc::channel();
                let _ = tx.send(Chunk::Text(format!("Accepted as run {run_id}.")));
                Ok(rx)
            }
        }
    }

    fn admit(
        &self,
        agent: &AgentId,
        parent: Option<&Parent>,
        listen: bool,
        asked: Option<Asked>,
        stage: impl FnOnce(&Target, &dyn Inputs) -> Result<Submission, AcceptError>,
    ) -> Result<Admission, String> {
        if let Some(why) = self.paused() {
            return Err(why);
        }
        let inputs = self.inputs.as_deref().ok_or(NOT_SAVED)?;
        let store = self.ensure_runs(inputs)?;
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
            asked.map_or(Ok(()), |asked| self.may_take(h, asked))?;
            if agent.conversation() == AgentId::MAIN && !h.agents.contains_key(AgentId::MAIN) {
                h.agents.insert(AgentId::MAIN.into(), Agent::new(mint_token()?));
            }
            let live = h.agents.get(agent.conversation()).ok_or("This agent is no longer running.")?;
            Target::snapshot(agent.clone(), h, Some(live))?
        };
        let submission = stage(&target, inputs).map_err(explain)?;
        let _staged = Staged(inputs, &submission.input_ref);
        let mut state = self.lock();
        self.reap(&mut state);
        if listen && (parent.map(|p| p.run_id) != submission.parent.map(|p| p.run_id)
            || parent.is_some_and(|p| !p.live(&state)))
        {
            return Err("The parent is no longer answering that turn.".into());
        }
        if let Some(why) = self.paused() {
            return Err(why);
        }
        if !state.attached.get(agent.harness()).is_some_and(|h| target.matches(h)) {
            return Err("The agent changed before this turn could be saved.".into());
        }
        let holder = parent.and_then(|p| state.attached.values()
            .find_map(|h| h.in_flight.get(&p.run_id))?.holder(self));
        let result = store.accept_bound(agent.harness(), agent.conversation(), &submission, inputs, holder);
        let admission = match result {
            Ok(a) => a,
            Err(AcceptError::Storage(_)) => {
                // Never retry an uncertain write. Only a matching request proves
                // that this turn was accepted, even if another caller reused its key.
                match store.confirm_submission(agent.harness(), agent.conversation(), &submission) {
                    Ok(Some(saved)) => saved,
                    Ok(None) => return Err(NOT_SAVED.into()),
                    Err(AcceptError::Storage(_)) => return Err(UNKNOWN.into()),
                    Err(e) => return Err(explain(e)),
                }
            }
            Err(e) => return Err(explain(e)),
        };
        let (run_id, tx, reply) = match admission {
            run_store::Admission::Existing { task_id, run_id } => {
                let reply = Admission::Existing { task_id, run_id };
                if state.pending.contains_key(&run_id)
                    || store.run(run_id).map_err(|_| UNKNOWN)?.ok_or(UNKNOWN)?.state != RunState::Accepted
                {
                    return Ok(reply);
                }
                if listen {
                    let (tx, answer) = mpsc::channel();
                    (run_id, Some(tx), Admission::New { task_id, run_id, answer })
                } else {
                    (run_id, None, reply)
                }
            }
            run_store::Admission::New { task_id, run_id } => {
                let (tx, answer) = mpsc::channel();
                (run_id, Some(tx), Admission::New { task_id, run_id, answer })
            }
        };
        let h = state.attached.get_mut(agent.harness()).expect("binding rechecked");
        let live = h.agents.get_mut(agent.conversation()).expect("binding rechecked");
        live.turns = live.turns.saturating_add(1);
        let wake = h.wake.clone();
        state.pending.insert(run_id, Pending { retry: None, rejoined: None, agent: agent.clone(), tx, recovery_token: Default::default(), asked, waiting: None });
        state.next_turn = state.next_turn.max(run_id + 1);
        wake.notify();
        Ok(reply)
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
        self.send_staged(agent, None, turn.witness(), |target, inputs| {
            if !held(&target.token) {
                return Err(AcceptError::Invalid("the agent changed before the turn was sent"));
            }
            inputs.stage(target, turn)
        })
    }

    pub(super) fn stop_pending(&self, state: &mut State, agent: &AgentId, upto: u64) -> Result<bool, RunError> {
        let Some(store) = self.runs.current.get() else { return Ok(false) };
        let ids = store.stop_tasks(agent.harness(), agent.conversation(), upto)?;
        if ids.is_empty() { return Ok(false) }
        self.retire_pending(state, &ids);
        for id in ids {
            self.retire_turn(state, id, STOPPED);
        }
        Ok(true)
    }

    pub(super) fn cancel_pending(&self, state: &mut State, ids: &[u64]) -> Result<(), RunError> {
        let store = self.runs.current.get().ok_or_else(|| RunError::Storage(NOT_SAVED.into()))?;
        store.cancel_accepted(ids)?;
        self.retire_pending(state, ids);
        Ok(())
    }

    /// Retire a matching input without sending Stop to a live turn. Recheck
    /// delivery under the queue lock because the search ran without it.
    pub fn erase_saved_input(&self, id: u64) -> Result<(), RunError> {
        let mut state = self.lock();
        let store = self.runs.current.get().ok_or_else(|| RunError::Storage(NOT_SAVED.into()))?;
        if store.erase_saved_input(id)? {
            self.retire_pending(&mut state, &[id]);
        }
        Ok(())
    }

    fn retire_pending(&self, state: &mut State, ids: &[u64]) {
        self.runs.retired();
        for id in ids {
            if let Some(tx) = state.pending.remove(id).and_then(|p| p.tx) {
                let _ = tx.send(Chunk::Failed(STOPPED.into()));
            }
        }
    }

    // An adapter cannot promote queued work to a running flight by naming it
    // in an attach, or revive a turn that Stop cancelled before delivery.
    pub(super) fn can_resume(&self, id: u64, harness: &str, conversation: &str) -> bool {
        if self.inputs.is_none() {
            return true;
        }
        let Some(store) = self.runs.current.get() else { return false };
        matches!(store.run(id), Ok(Some(r)) if r.harness == harness && r.conversation == conversation
            && matches!(r.state, RunState::Running | RunState::Orphaned))
            // A legacy resume has no proof for a leased flight.
            && matches!(store.lease(id), Ok(None))
    }

    // Snapshot candidates only after peer validation. Resolution may call into the
    // shell, so recheck the session, token, queue and busy state on return.
    pub(super) fn prepare_delivery(&self, params: &serde_json::Value, peer: Peer) -> Result<Option<Prepared>, String> {
        let Some(inputs) = self.inputs.as_deref() else { return Ok(None) };
        if self.paused().is_some() {
            return Ok(None);
        }
        let store = match self.runs.current.get() {
            Some(store) => store,
            None => {
                // Authenticate first. Reopening does disk IO outside the host lock.
                Self::touch(&mut self.lock().attached, params, peer, &*self.descends)?;
                self.poll_runs(inputs)?
            }
        };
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
                if let Some(offer) = &p.retry {
                    // A live adapter can outlast its lease. Its next empty
                    // poll must reconnect before it can claim the retry.
                    // Leave any other flights alone while they finish.
                    if offer.pressed && !offer.withdrawn && offer.old_session == h.session && h.in_flight.is_empty() {
                        return Err("Reconnect to claim a new attempt.".into());
                    }
                    if !offer.pressed || !h.leased || offer.old_session == h.session || offer.withdrawn {
                        heads.insert(conv);
                        continue;
                    }
                }
                let live = h.agents.get(conv);
                if conv == AgentId::GATEWAY
                    || (conv != AgentId::MAIN && (!h.announced.conversations || !well_formed_conversation(conv)))
                {
                    continue;
                }
                if state.frozen.values().any(|f| f.agent == p.agent) { continue; }
                let occupied = busy(h, conv);
                // Only an interrupt may pass earlier turns on a busy conversation.
                if !occupied && !heads.insert(conv) {
                    continue;
                }
                let mut target = Target::snapshot(p.agent.clone(), h, live)?;
                if target.restoring {
                    target.token = p.recovery_token.get_or_init(|| target.token.clone()).clone();
                }
                // Asked once the input is there, and held to what it says: an earlier shell's turn is read then.
                let takes = [Origin::Heard, Origin::Phone].map(|origin| self.may_take(h, origin.into()));
                candidates.push((id, target, occupied, p.asked, takes));
            }
            candidates
        };
        let mut deferred = HashSet::new();
        for (run_id, mut target, occupied, asked, [heard, phone]) in candidates {
            if deferred.contains(&target.agent) {
                continue;
            }
            let records = store.turn(run_id).and_then(|turn| match turn {
                Some(turn) => store.task(turn.task_id).map(|task| task.map(|task| (turn, task))),
                None => Ok(None),
            });
            let (turn, task) = match records {
                Ok(Some(pair)) => pair,
                Ok(None) | Err(RunError::UnreadableRecord) => {
                    return Ok(Some(Prepared { run_id, target, input: Err(UNREADABLE), deadline: None, asked: Asked::default() }));
                }
                Err(_) => return Err(NOT_CLAIMED.into()),
            };
            let deadline = task.spec.deadline;
            let input = if deadline.is_some_and(|d| d <= run_store::now_ms()) {
                Err("The deadline for the saved turn passed.")
            } else if !task.permits(&turn) {
                Err(REFUSED)
            } else {
                match inputs.resolve(&target, &turn, &task) {
                    Resolution::Ready(input) if !occupied || interrupts(&input.text) => Ok(input),
                    Resolution::Ready(_) => continue,
                    reason @ (Resolution::Deferred | Resolution::Unbound) => {
                        let why = if matches!(reason, Resolution::Unbound) {
                            "A different adapter connected. Waiting for the original one."
                        } else {
                            "Waiting for access to the saved message."
                        };
                        if let Some(p) = self.lock().pending.get_mut(&run_id) {
                            p.waiting = Some((why, target.session.clone()));
                        }
                        deferred.insert(target.agent);
                        continue;
                    }
                    Resolution::Withdrawn => Err("This saved input is no longer available."),
                }
            };
            let asked = asked.unwrap_or_else(|| input.as_ref().map(|input| input.witness()).unwrap_or_default());
            let input = input.and_then(|input| {
                match asked.origin {
                    Origin::Heard => heard?,
                    Origin::Phone => phone?,
                    Origin::Pressed | Origin::Program => {}
                }
                if !answered_by_the_harness(&input.text) {
                    let fresh = Keys::fresh(target.token.clone());
                    target.fresh = self
                        .fresh_for(&target.agent, target.keys.as_ref().unwrap_or(&fresh), asked, || self.propose_token(run_id))
                        .map_err(|_| keys::NOT_KEPT)?;
                }
                Ok(input)
            });
            return Ok(Some(Prepared { run_id, target, input, deadline, asked }));
        }
        Ok(None)
    }

    /// The one new token of a waiting turn, however often it is looked at before it goes.
    fn propose_token(&self, run_id: u64) -> Result<String, String> {
        let minted = mint_token()?;
        Ok(match self.lock().pending.get(&run_id) {
            Some(p) => p.recovery_token.get_or_init(|| minted).clone(),
            None => minted,
        })
    }

    /// None asks the caller to poll again after removing a failed or stale
    /// entry. Release the host lock before resolving the next candidate.
    pub(super) fn take_waiting<'a>(
        &self,
        state: &'a mut State,
        params: &serde_json::Value,
        peer: Peer,
        prepared: Option<Prepared>,
        carries_memory: Option<bool>,
    ) -> Result<Option<Delivery<'a>>, String> {
        let capacity = counted_live(&state.attached) < protocol::MAX_LIVE_AGENTS;
        let session = params["session"].as_str().unwrap_or_default();
        let key = state.attached.iter().find(|(_, h)| same_secret(&h.session, session)).map(|(key, _)| key.clone()).unwrap_or_default();
        let h = Self::touch(&mut state.attached, params, peer, &*self.descends)?;
        if self.inputs.is_none() {
            let (waiting, memory) = self.take_legacy(&key, h, carries_memory)?;
            return Ok(Some((h, waiting, memory, None)));
        }
        let Some(Prepared { run_id, target, input, deadline, asked }) = prepared else {
            h.offer = None;
            return Ok(Some((h, None, String::new(), None)));
        };
        let conversation = target.agent.conversation();
        if !state.pending.contains_key(&run_id)
            || !target.matches(h)
            || self.paused().is_some()
        {
            return Ok(Some((h, None, String::new(), None)));
        }
        let store = self.runs.current.get().ok_or(NOT_SAVED)?;
        let input = match input {
            Ok(input) => input,
            Err(reason) => {
                if let Some(offer) = &state.pending[&run_id].retry {
                    store.close_fenced(offer.id).map_err(|_| NOT_CLAIMED)?;
                    if let Some(tx) = state.pending.remove(&run_id).and_then(|p| p.tx) {
                        let _=tx.send(Chunk::Failed(reason.into()));
                    }
                } else {
                    fail_pending(store, &mut state.pending, run_id, reason)?;
                }
                self.runs.retired();
                return Ok(None);
            }
        };
        if deadline.is_some_and(|d| d <= run_store::now_ms())
            || (target.restoring && !capacity)
            || (busy(h, conversation) && !interrupts(&input.text))
        {
            return Ok(Some((h, None, String::new(), None)));
        }
        if !h.leased && params.get("claim").is_some() {
            return Err("This session cannot claim an offer.".into());
        }
        if h.leased && !h.offer_or_claim(run_id, params, peer, (self.boot_clock)())? {
            return Ok(Some((h, None, String::new(), None)));
        }
        let text = input.text;
        let mut restored = Agent::new(target.token.clone());
        let live = h.agents.get_mut(conversation).unwrap_or(&mut restored);
        let memory = match (&self.memory, carries_memory) {
            (Some(policy), Some(true)) => ensure_memory_credential(live, |s| (policy.hash)(s))?,
            _ => {
                live.memory = None;
                String::new()
            }
        };
        let retry = state.pending[&run_id].retry.as_ref();
        if retry.is_some_and(|o| !o.pressed || o.withdrawn || o.old_session == h.session || !h.leased) {
            return Err(NOT_CLAIMED.into());
        }
        let right = if h.leased {
            Some(self.claim_right(store, run_id, &target, params, peer, retry.map(|o| (o.id, o.until)))?)
        } else if let Err(err) = store.claim_first(run_id, &target.session, &run_id.to_string()) {
            let reason = match err {
                ClaimError::UnreadableRecord => UNREADABLE,
                ClaimError::NotClaimable => REFUSED,
                ClaimError::NoSession | ClaimError::Storage(_) => return Err(NOT_CLAIMED.into()),
            };
            fail_pending(store, &mut state.pending, run_id, reason)?;
            self.runs.retired();
            return Ok(None);
        } else {
            None
        };
        if target.restoring {
            restored.turns = 1;
            h.agents.insert(conversation.to_owned(), restored);
        }
        self.runs.retired();
        let pending = state.pending.remove(&run_id).expect("present through claim");
        let (agent_token, rekeyed) = h.hand_turn(conversation, &text, asked, target.fresh.clone()).expect("the agent is there");
        if pending.retry.is_some() {
            if let Some(tx) = &pending.tx {
                let _ = tx.send(Chunk::ReplyRestarted);
            }
        }
        if pending.rejoined.is_some() {
            self.runs.claimed.lock().unwrap_or_else(|e| e.into_inner()).push(pending.agent.clone());
        }
        let tx = pending.tx.unwrap_or_else(|| {
            let (tx, answer) = mpsc::channel();
            state.resumed.push(Resumed { agent: pending.agent, prompt: text.clone(), answer });
            tx
        });
        let assignment = Assignment {
            turn_id: run_id,
            text,
            context: input.context,
            conversation: conversation.to_owned(),
            agent_token,
            rekeyed,
            memory_credential: String::new(),
            memory_url: String::new(),
            origin: input.origin,
            options: input.options.filter(|o| !o.is_empty()),
        };
        Ok(Some((h, Some(Waiting { assignment, asked, tx }), memory, right)))
    }

    fn take_legacy(
        &self,
        key: &str,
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
        let Some(next) = next else { return Ok((None, memory_credential)) };
        let mut waiting = harness.queued.remove(next).expect("found above");
        let turn = &mut waiting.assignment;
        let fresh = match harness.agents.get(&turn.conversation).filter(|_| !answered_by_the_harness(&turn.text)) {
            None => Ok(None),
            Some(agent) => self.fresh_for(&AgentId::new(key, &turn.conversation), &agent.keys, waiting.asked, mint_token),
        };
        let Ok(fresh) = fresh else {
            let _ = waiting.tx.send(Chunk::Failed(keys::NOT_KEPT.into()));
            return Ok((None, String::new()));
        };
        if let Some((token, rekeyed)) = harness.hand_turn(&turn.conversation, &turn.text, waiting.asked, fresh) {
            (turn.agent_token, turn.rekeyed) = (token, rekeyed);
        }
        Ok((Some(waiting), memory_credential))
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
        let asked = turn.witness();
        self.may_take(harness, asked)?;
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

        let turn_id = st.next_turn;
        st.next_turn += 1;
        let (tx, rx) = mpsc::channel();
        harness.queued.push_back(Waiting {
            assignment: Assignment {
                turn_id,
                text: turn.text,
                context: turn.context,
                conversation,
                // Decided when the harness takes the turn, not now: see `poll`.
                agent_token: String::new(),
                rekeyed: false,
                memory_credential: String::new(),
                memory_url: String::new(),
                origin: turn.origin,
                options: turn.options.filter(|o| !o.is_empty()),
            },
            asked,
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
                Some(a) => a.keys.now().to_string(),
                None => mint_token()?,
            },
            earlier: live.map(|a| a.keys.all().skip(1).map(|(token, _)| token.clone()).collect()).unwrap_or_default(),
            keys: live.map(|a| a.keys.clone()),
            fresh: None,
            restoring: live.is_none(),
        })
    }

    /// The token the turn carries.
    pub(super) fn given(&self) -> &str {
        self.fresh.as_deref().unwrap_or(&self.token)
    }

    fn matches(&self, h: &Attached) -> bool {
        h.session == self.session
            && match h.agents.get(self.agent.conversation()) {
                Some(a) => !self.restoring && same_secret(a.keys.now(), &self.token),
                None => self.restoring,
            }
    }
}

#[cfg(test)]
mod tests;
