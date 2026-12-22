//! Expiry is driven by the existing host reaper. An idle host does not
//! read a clock or run SQL for leases.
use super::*;

impl Host {
    pub(in crate::host) fn freeze_runs(
        &self,
        store: &RunStore,
        retries: &mut durable::Queue,
    ) -> Result<HashMap<u64, Frozen>, RunError> {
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
                    let waiting = self.inputs.as_ref().and_then(|i| i.rejoin(run, &agent));
                    if let Some((_, tx)) = &waiting {
                        if let Some(p) = self.cold_offer(store, &agent, tx, lease.id, now)? {
                            retries.insert(run, p);
                            if let Some(i) = &self.inputs {
                                i.fenced(&agent);
                            }
                            continue;
                        }
                    }
                    store.close_fenced(lease.id)?;
                    if let Some((_, tx)) = waiting {
                        let reason = if h == "hermes" && store.model_interrupted(run, &[])? {
                            crate::host::model_calls::INTERRUPTED
                        } else {
                            "The adapter disconnected. Check what finished before trying again."
                        };
                        let _ = tx.send(Chunk::Failed(reason.into()));
                    }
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

    /// Only the trusted owner's rejoined display can receive a cold
    /// offer. No saved prompt is read or sent by the lease reaper.
    fn cold_offer(
        &self,
        store: &RunStore,
        agent: &AgentId,
        tx: &Sender<Chunk>,
        id: LeaseId,
        now: LeaseClock,
    ) -> Result<Option<durable::Pending>, RunError> {
        if agent.harness() != "pi" || self.paused().is_some() {
            return Ok(None);
        }
        let Some(until) = store.retry_window(id, now)? else { return Ok(None) };
        let nonce = random_hex(16).map_err(|_| RunError::Storage(PAUSED.into()))?;
        Ok(Some(durable::Pending::cold_retry(
            agent.clone(), tx.clone(), id, until, now.elapsed_ms, nonce,
        )))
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
        let Some(store) = self.runs.current.get() else { return };
        let mut expired = Vec::new();
        for f in state.frozen.values() {
            if f.lease.boot != now.boot || f.lease.resume_until.unwrap_or(f.lease.expires) <= now.elapsed_ms {
                expired.push((f.lease.id, false, None));
            }
        }
        for (name, h) in &state.attached {
            if !h.leased || h.in_flight.is_empty() {
                continue;
            }
            let dead = h.pid.is_some_and(|pid| !(self.liveness)(pid));
            for flight in h.in_flight.values() {
                if let Some(r) = &flight.right {
                    if dead || r.expires <= now.elapsed_ms {
                        expired.push((r.id, dead, Some(name.clone())));
                    }
                }
            }
        }
        for (id, dead, name) in expired {
            let run = id.run_id;
            if store.fence_lease(id, now, dead).is_err()
                && !matches!(store.lease(run),Ok(Some(l)) if l.fenced && l.id==id)
            {
                continue;
            }
            let mut reason = "The adapter disconnected. Check what finished before trying again.";
            // No survivor proved its lease in time. The fence already
            // committed, so a late resume cannot race the new offer.
            if let Some(f) = state.frozen.get_mut(&run) {
                if let Some(tx) = &f.tx {
                    match self.cold_offer(store, &f.agent, tx, id, now) {
                        Ok(Some(p)) => {
                            f.tx = None;
                            state.pending.insert(run, p);
                            self.retire_turn(state, run, reason);
                            continue;
                        }
                        Ok(None) => {}
                        Err(_) => continue, // Try again with the same fence and deadline.
                    }
                }
            }
            if let Some(name) = name {
                if name == "pi" {
                    let h = state.attached.get_mut(&name).unwrap();
                    let flight = h.in_flight.get_mut(&run).unwrap();
                    if self.paused().is_none()
                        && flight.tx.is_some()
                        && !flight.origin.as_ref().is_some_and(|o| o.remote)
                    {
                        if let Ok(Some(until)) = store.retry_window(id, now) {
                            let agent = AgentId::new(&name, &flight.conversation);
                            let tx = flight.tx.take().unwrap();
                            state.pending.insert(
                                run,
                                durable::Pending::wait_for_press(
                                    agent,
                                    tx,
                                    id,
                                    h.session.clone(),
                                    until,
                                    now.elapsed_ms,
                                ),
                            );
                            self.retire_turn(state, run, reason);
                            continue;
                        }
                    }
                    reason = if store.saw_action(run) {
                        "Pi stopped after it started an action. Check what finished before trying again."
                    } else if matches!(store.lease(run),Ok(Some(l)) if l.attempt_no>1) {
                        "Pi stopped again. Start a new task to try again."
                    } else {
                        "Pi stopped. Check what finished before trying again."
                    };
                } else if name == "hermes" {
                    reason = "Hermes stopped. Check what finished before trying again.";
                }
            }
            if store.close_fenced(id).is_ok() {
                self.runs.retired();
                self.retire_turn(state, run, reason);
            }
        }
    }

    /// Called under the host lock, only after the store decision committed.
    pub(in crate::host) fn retire_turn(&self, state: &mut State, run: u64, reason: &str) {
        let reason = if self.runs.current.get().is_some_and(|db| db.model_interrupted(run, &[]).unwrap_or(false)) {
            crate::host::model_calls::INTERRUPTED
        } else {
            reason
        };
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
