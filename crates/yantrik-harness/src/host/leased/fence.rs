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
                            let (tx, asked) = (flight.tx.take().unwrap(), flight.asked);
                            state.pending.insert(
                                run,
                                durable::Pending::wait_for_press(
                                    agent,
                                    tx,
                                    id,
                                    h.session.clone(),
                                    until,
                                    now.elapsed_ms,
                                    asked,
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

    /// The answer of the call behind `cancel` was cut after text or a tool call (#1888), or the person
    /// pressed Try again on it while it was quiet (`pressed`). The turn ends here: the half answer stays
    /// as it is, with one line, and nothing is replayed or joined. When the run took no action the
    /// person is offered a new attempt of the turn from their own message, the offer a harness that
    /// died before any action gets, durable across a restart; a press asks for it at once. When it
    /// acted, there is no button and the line says so.
    ///
    /// Only a call that carries the turn's own message is the turn's answer: a helper's cut (a title,
    /// a compaction) ends nothing and answers `false`. `true` means this turn ended here.
    pub fn answer_cut(&self, cancel: &Arc<dyn Fn() + Send + Sync>, pressed: bool) -> bool {
        let mut state = self.lock();
        let handle = Arc::downgrade(cancel);
        let Some((name, run)) = state.attached.iter().find_map(|(name, h)| {
            h.in_flight
                .iter()
                .find(|(_, f)| f.models.open_has(&handle) && f.models.is_own(&handle))
                .map(|(&run, _)| (name.clone(), run))
        }) else {
            return false;
        };
        let (Some(store), now) = (self.runs.current.get(), (self.boot_clock)()) else { return false };
        let Some(h) = state.attached.get_mut(&name) else { return false };
        let session = h.session.clone();
        let Some(flight) = h.in_flight.get_mut(&run) else { return false };
        let Some(id) = flight.right.as_ref().map(|r| r.id) else { return false };
        if !h.leased || now.elapsed_ms < 0 || flight.models.is_stopped() || self.paused().is_some() {
            return false;
        }
        if store.fence_lease(id, now, true).is_err() {
            return false;
        }
        let prompt = flight.models.prompt();
        let local = flight.tx.is_some() && !flight.origin.as_ref().is_some_and(|o| o.remote);
        let acted = store.saw_action(run);
        if local && !acted {
            if let Ok(Some(until)) = store.retry_window(id, now) {
                let agent = AgentId::new(&name, &flight.conversation);
                let (tx, asked) = (flight.tx.take().unwrap(), flight.asked);
                // The call that was cut is still being answered to the harness (its error is still to be
                // written): ending the flight must not stop it. Its helpers are not spared.
                flight.models.forget_call(&handle);
                state.pending.insert(
                    run,
                    durable::Pending::wait_for_press(agent, tx, id, session, until, now.elapsed_ms, asked).cut(),
                );
                remember_cut(&mut state, &name, prompt);
                self.retire_turn(&mut state, run, "The answer was cut off.");
                drop(state);
                if pressed {
                    let key = format!("{}:{}", id.run_id, id.generation);
                    let _ = self.press_retry(&key, durable::retry::RetryControl::Agents);
                }
                return true;
            }
        }
        if store.close_fenced(id).is_ok() {
            self.runs.retired();
            if let Some(f) = state.attached.get_mut(&name).and_then(|h| h.in_flight.get_mut(&run)) {
                f.models.forget_call(&handle);
            }
            remember_cut(&mut state, &name, prompt);
            let why = if acted {
                "The answer was cut off, after an action. Check what finished before trying again."
            } else {
                "The answer was cut off. Check what finished before trying again."
            };
            self.retire_turn(&mut state, run, why);
            return true;
        }
        false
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
                    // Withdraw the agent credential along with this generation, and the earlier
                    // ones: none of them names anybody from here on.
                    if let Some(agent) = h.agents.get_mut(&f.conversation) {
                        agent.memory = None;
                        agent.keys = Keys::fresh(mint_token().unwrap_or_default());
                    }
                    if let Some(i) = &self.inputs {
                        i.fenced(&AgentId::new(name, &f.conversation))
                    }
                }
            }
        }
    }
}

/// The turn's words are remembered for a few minutes, so a late request of it is never attributed to
/// another turn of the same harness.
fn remember_cut(state: &mut State, harness: &str, prompt: Option<(usize, [u8; 32])>) {
    let Some(prompt) = prompt else { return };
    state.cut_prompts.retain(|c| c.at.elapsed() < crate::host::model_calls::CUT_MEMORY && !(c.harness == harness && c.prompt == prompt));
    if state.cut_prompts.len() >= 16 {
        state.cut_prompts.remove(0);
    }
    state.cut_prompts.push(crate::host::CutPrompt { harness: harness.into(), prompt, at: std::time::Instant::now() });
}
