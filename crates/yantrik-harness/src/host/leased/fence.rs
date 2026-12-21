//! Expiry is driven by the existing host reaper. An idle host does not
//! read a clock or run SQL for leases.
use super::*;

impl Host {
    pub(in crate::host) fn freeze_runs(&self, store: &RunStore) -> Result<HashMap<u64, Frozen>, RunError> {
        let mut frozen = HashMap::new();
        if store.unfinished_leases()?.is_empty() {
            return Ok(frozen);
        }
        let now = (self.boot_clock)();
        if now.elapsed_ms < 0 {
            return Err(RunError::Storage(PAUSED.into()));
        }
        store.freeze_leases(now)?;
        for (h, c, lease) in store.unfinished_leases()? {
            let agent = AgentId::new(&h, &c);
            let run = lease.id.run_id;
            if lease.fenced {
                if lease.replay_blocked {
                    store.close_fenced(lease.id)?;
                    self.runs.retired();
                    if let Some(i) = &self.inputs {
                        i.fenced(&agent)
                    }
                }
                continue;
            }
            let tx = self
                .inputs
                .as_ref()
                .and_then(|i| i.rejoin(run, &agent))
                .map(|(_, tx)| tx);
            frozen.insert(run, Frozen { agent, lease, tx });
        }
        Ok(frozen)
    }

    fn expire_one(&self, id: LeaseId, now: LeaseClock, dead: bool) -> bool {
        let Some(store) = self.runs.current.get() else {
            return false;
        };
        if store.fence_lease(id, now, dead).is_err()
            && !matches!(store.lease(id.run_id),Ok(Some(l)) if l.fenced && l.id==id)
        {
            return false;
        }
        // Never replay work whose adapter can act outside the OS.
        if store.close_fenced(id).is_err() {
            return false;
        }
        self.runs.retired();
        true
    }

    pub(in crate::host) fn expire_rights(&self, state: &mut State) {
        if state.frozen.is_empty()
            && !state
                .attached
                .values()
                .any(|h| h.in_flight.values().any(|f| f.right.is_some()))
        {
            return;
        }
        let now = (self.boot_clock)();
        if now.elapsed_ms < 0 {
            return;
        }
        let mut expired = Vec::new();
        for (&run, f) in &state.frozen {
            if (f.lease.boot != now.boot || f.lease.resume_until.unwrap_or(f.lease.expires) <= now.elapsed_ms)
                && self.expire_one(f.lease.id, now, false)
            {
                expired.push(run);
            }
        }
        for h in state.attached.values() {
            if !h.leased || h.in_flight.is_empty() {
                continue;
            }
            let dead = h.pid.is_some_and(|pid| !(self.liveness)(pid));
            for (&run, f) in &h.in_flight {
                if let Some(r) = &f.right {
                    if (dead || r.expires <= now.elapsed_ms) && self.expire_one(r.id, now, dead) {
                        expired.push(run);
                    }
                }
            }
        }
        for run in expired {
            self.retire_turn(
                state,
                run,
                "The adapter disconnected. Check what finished before trying again.",
            );
        }
    }

    /// Called under the host lock, only after the store decision committed.
    pub(in crate::host) fn retire_turn(&self, state: &mut State, run: u64, reason: &str) {
        if let Some(f) = state.frozen.remove(&run) {
            if let Some(tx) = f.tx {
                let _ = tx.send(Chunk::Failed(reason.into()));
            }
            if let Some(i) = &self.inputs {
                i.fenced(&f.agent)
            }
        }
        for (name, h) in &mut state.attached {
            if h.offer.as_ref().is_some_and(|o| o.run == run) {
                h.offer = None;
            }
            h.answers.retain(|a| a["turn_id"].as_u64() != Some(run));
            if let Some(mut f) = h.in_flight.remove(&run) {
                h.cancelled.push(run);
                h.wake.notify();
                f.settle(Some(reason.into()));
                if f.right.is_some() {
                    // Retire the agent credential along with this generation.
                    if let Some(agent) = h.agents.get_mut(&f.conversation) {
                        agent.memory = None;
                        agent.token = mint_token().unwrap_or_default();
                    }
                    if let Some(i) = &self.inputs {
                        i.fenced(&AgentId::new(name, &f.conversation))
                    }
                }
            }
        }
    }
}
