//! Reconnect the shell's own display to the original answer channel. This never
//! creates an attempt or hands the adapter its input. Those still require resolve + claim.
use super::*;
use std::collections::VecDeque;
use std::sync::{mpsc, Mutex};
use yantrik_harness::{Chunk, run_store::RunState};

#[derive(Serialize, Deserialize)]
pub(super) struct Display {
    pub prompt: String,
    pub mind: String,
    pub lens: bool,
}

pub(crate) struct Restored {
    pub id: u64,
    pub agent: AgentId,
    pub key: String,
    pub prompt: String,
    pub mind: String,
    pub lens: bool,
    pub answer: Answer,
}

#[derive(Default)]
pub(super) struct Recovery {
    stops_checked: std::sync::OnceLock<()>,
    messages: Mutex<VecDeque<Restored>>,
    initial: Mutex<Vec<(u64, AgentId)>>,
}

impl Recovery {
    /// Session files can lag behind the committed Stop. Reconcile on first open and
    /// on queue changes, never on idle ticks. Do not hold the session lock across IO.
    pub(super) fn settle_stops(&self, db: &RunStore, retired: bool) {
        let startup = self.stops_checked.set(()).is_ok();
        if !startup && !retired {
            return;
        }
        let sessions = super::super::store();
        let candidates = sessions.read(|s| s.unsettled_submissions(startup));
        for (id, n, key) in candidates {
            if matches!(db.cancelled_before_delivery(&scope(&id), &key), Ok(true)) {
                sessions.lock().settle_saved_stop(&id, n, &key);
            }
        }
    }
}

impl Owner {
    pub(super) fn listen(&self, id: u64, agent: &AgentId) -> Option<(String, mpsc::Sender<Chunk>)> {
        let recovery = &self.recovery;
        recovery.initial.lock().unwrap_or_else(|e| e.into_inner()).push((id, agent.clone()));
        let (vault, db) = self.storage()?;
        let turn = db.turn(id).ok()??;
        let saved = vault.read(&turn.input_ref).ok()?;
        if saved.agent != *agent || saved.key != turn.key || saved.origin.as_ref().is_some_and(|o| o.remote) {
            return None;
        }
        // Never infer a Lens message from :main, or show a decorated adapter prompt.
        let display = saved.display?;
        let mind = crate::notification_groups::mind_name(&display.mind);
        let (tx, answer) = mpsc::channel();
        recovery.messages.lock().unwrap_or_else(|e| e.into_inner()).push_back(Restored {
            id, agent: agent.clone(), key: saved.key, prompt: display.prompt, mind: mind.clone(),
            lens: display.lens && agent.conversation() == AgentId::MAIN, answer,
        });
        Some((mind, tx))
    }
}

fn ready(host: &Host) -> Option<(&Recovery, Arc<RunStore>)> {
    let db = host.run_store()?;
    if host.paused().is_some() || crate::private_mode::is_on() {
        return None;
    }
    Some((&host.input_owner().and_then(owner)?.recovery, db))
}

pub(crate) fn take_restored(host: &Host) -> Vec<Restored> {
    let Some((recovery, db)) = ready(host) else { return Vec::new() };
    let mut queue = recovery.messages.lock().unwrap_or_else(|e| e.into_inner());
    let mut batch = Vec::new();
    // Submit at most one turn per conversation until its reader has settled.
    for _ in 0..queue.len() {
        let Some(message) = queue.pop_front() else { break };
        if batch.iter().any(|r: &Restored| r.agent == message.agent)
            || super::super::store().read(|s| s.agent(&message.agent).is_some_and(|a| a.open_turn().is_some()))
        {
            queue.push_back(message);
            continue;
        }
        match db.run(message.id) {
            Ok(Some(r)) if r.state != RunState::Cancelled => batch.push(message),
            Err(_) => queue.push_back(message),
            _ => {} // Stopped or erased before the UI tick.
        }
    }
    batch
}

fn name(recovery: &Recovery, id: &AgentId) -> String {
    if let Some(r) = recovery.messages.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| &r.agent == id) {
        return r.mind.clone();
    }
    super::super::store().read(|s| s.agent(id).map(|a| crate::notification_groups::mind_name(&a.meta.mind)))
        .unwrap_or_else(|| id.harness().to_string())
}

pub(crate) fn saved_notice(host: &Host) -> Option<(AgentId, String)> {
    let (recovery, db) = ready(host)?;
    let mut initial = recovery.initial.lock().unwrap_or_else(|e| e.into_inner());
    if initial.is_empty() {
        return None;
    }
    let mut waiting = Vec::new();
    for (id, agent) in initial.iter() {
        if db.run(*id).ok()?.is_some_and(|r| r.state == RunState::Accepted) {
            waiting.push(agent.clone());
        }
    }
    initial.clear();
    let first = waiting.first()?;
    let title = match waiting.len() {
        1 => format!("1 saved message is waiting for {}", name(recovery, first)),
        n => format!("{n} saved messages are waiting"),
    };
    Some((first.clone(), title))
}
