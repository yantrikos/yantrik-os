use super::*;

/// Proof of a single running parent, held only between verification and submission.
pub struct Parent {
    target: Target,
    pub(super) run_id: u64,
}

impl Parent {
    pub fn run_id(&self) -> u64 {
        self.run_id
    }

    pub(super) fn live(&self, state: &State) -> bool {
        state.attached.get(self.target.agent.harness()).is_some_and(|h| {
            self.target.matches(h) && h.in_flight.get(&self.run_id).is_some_and(|f| {
                f.tx.is_some() && f.conversation == self.target.agent.conversation()
            })
        })
    }
}

impl Host {
    /// The caller has already passed the shell's peer check. Tie that same
    /// token to exactly one live flight, never the newest queued turn.
    pub fn parent_flight(&self, agent: &AgentId, token: &str) -> Option<Parent> {
        let mut state = self.lock();
        self.reap(&mut state);
        let h = state.attached.get(agent.harness())?;
        let live = h.agents.get(agent.conversation())?;
        if !same_secret(live.keys.now(), token) {
            return None;
        }
        let mut flights = h.in_flight.iter().filter(|(_, f)| f.tx.is_some() && f.conversation == agent.conversation());
        let run_id = *flights.next()?.0;
        if flights.next().is_some() {
            return None;
        }
        Some(Parent { target: Target::snapshot(agent.clone(), h, Some(live)).ok()?, run_id })
    }
}
