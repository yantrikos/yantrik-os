//! How a turn closes: finished, failed, or stopped by the person.

use super::*;

impl Store {
    /// The turn ended — completed (`ok`) or failed.
    pub fn close_turn(&mut self, id: &AgentId, ok: bool) {
        self.close_turn_as(id, ok, false)
    }

    /// The turn ended because the person stopped it: failed as a turn (it did not finish), but the
    /// agent reads `stopping` until the host says the harness heard it, never `failed` or at rest.
    pub fn close_turn_stopped(&mut self, id: &AgentId) {
        self.close_turn_as(id, false, true)
    }

    /// A saved Stopping session loads as idle if the shell died before settlement.
    pub(crate) fn unsettled_submissions(&self, startup: bool) -> Vec<(AgentId, u64, String)> {
        self.agents().iter().filter_map(|a| {
            let (n, key) = a.meta.submission.as_ref()?;
            let turn = a.turns.iter().rev().find(|t| t.n == *n)?;
            let interrupted = startup && (turn.lost || (a.state == State::Idle && turn.ok == Some(false)));
            let unsettled = matches!(a.state, State::Stopping | State::StoppedWaiting | State::HarnessGone);
            (turn.open() || interrupted || unsettled).then(|| (a.meta.id.clone(), *n, key.clone()))
        }).collect()
    }

    /// Only a matching, never-delivered cancellation can settle without a harness.
    /// Stop notes can occupy a trailing row outside the submitted turn.
    pub(crate) fn settle_saved_stop(&mut self, id: &AgentId, n: u64, key: &str) {
        let Some(i) = self.index(id) else { return };
        let now = self.now();
        let agent = &mut self.agents[i];
        if agent.meta.submission.as_ref().is_none_or(|(num, k)| *num != n || k != key)
            || agent.turns.iter().any(|t| t.n > n && (t.open() || !t.prompt.is_empty()))
            || agent.cards().any(Card::running)
        {
            return;
        }
        settle_turn(agent, false, now, None);
        let Some(turn) = agent.turns.iter_mut().find(|t| t.n == n) else { return };
        turn.lost = false;
        turn.items.retain(|item| !matches!(item, Item::Note(text) if text == INTERRUPTED || text == HARNESS_GONE));
        if !turn.items.iter().any(|item| matches!(item, Item::Note(s) if s.starts_with("Stop asked"))) {
            turn.items.push(Item::Note("Stop asked before delivery.".into()));
        }
        agent.status.clear();
        set_state(agent, State::Stopped, now);
        self.mark(i);
    }

    fn close_turn_as(&mut self, id: &AgentId, ok: bool, stopped: bool) {
        let Some(i) = self.index(id) else { return };
        let now = self.now();
        let agent = &mut self.agents[i];
        if agent.open_turn().is_none() {
            return;
        }
        settle_turn(agent, ok, now, None);
        agent.status.clear();
        let next = if agent.state == State::HarnessGone {
            State::HarnessGone
        } else if stopped {
            // The person stopped it; whether the harness heard is settled by the host's word
            // (`agents/stopped.rs`), even while a command the shell owns is still running.
            State::Stopping
        } else if agent.cards().any(Card::running) {
            // A command the shell owns outlives the turn that asked for it.
            State::RunningTool
        } else if ok {
            State::Done
        } else {
            State::Failed
        };
        set_state(agent, next, now);
        compact(agent);
        self.mark(i);
    }
}
