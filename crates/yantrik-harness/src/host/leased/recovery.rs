//! Reconnect the original attempt. No replacement or prompt replay here.
use super::*;
use crate::host::durable::{Resolution, Target};
use crate::protocol::Resume;

pub(in crate::host) struct Survivor {
    old: LeaseBinding,
    pub(in crate::host) id: LeaseId,
    input: Box<Turn>,
    secret: String,
}

impl Host {
    /// Verify continuity before resolving a saved role or installing a reach.
    /// The final decision is checked again under the store's write lock.
    pub(in crate::host) fn survivors(
        &self,
        attach: &Attach,
        raw: &Value,
        session: &str,
        peer: Peer,
    ) -> HashMap<u64, Survivor> {
        let mut out = HashMap::new();
        let (Some(store), Some(inputs)) = (self.runs.current.get(), self.inputs.as_ref()) else {
            return out;
        };
        if self.paused().is_some() {
            return out;
        }
        for (index, r) in attach.resume.iter().enumerate() {
            let Some(run) = r.turn_id else { continue };
            let lease = &raw["resume"][index]["lease"];
            let Some(generation) = lease["generation"].as_u64() else {
                continue;
            };
            let id = LeaseId {
                run_id: run,
                generation,
            };
            let Ok(old) = binding(
                lease["session"].as_str().unwrap_or(""),
                lease["proof"].as_str().unwrap_or(""),
                &r.agent_token,
                peer,
            ) else {
                continue;
            };
            let Ok(Some(row)) = store.run(run) else { continue };
            if row.harness != attach.id
                || row.conversation != r.conversation
                || store.check_survivor(id, &old, (self.boot_clock)()).is_err()
            {
                continue;
            }
            let Ok(Some(turn)) = store.turn(run) else { continue };
            let Ok(Some(task)) = store.task(turn.task_id) else {
                continue;
            };
            if !task.permits(&turn) {
                continue;
            }
            let target = Target {
                agent: AgentId::new(&attach.id, &r.conversation),
                pid: peer.pid,
                uid: peer.uid,
                token: r.agent_token.clone(),
                earlier: Vec::new(),
                keys: None,
                fresh: None,
                session: session.into(),
                restoring: true,
            };
            let Resolution::Ready(input) = inputs.resolve(&target, &turn, &task) else {
                continue;
            };
            let Ok(secret) = random_hex(32) else { continue };
            out.insert(run, Survivor { old, id, input, secret });
        }
        out
    }

    pub(in crate::host) fn transfer(
        &self,
        state: &mut State,
        key: &str,
        r: &Resume,
        proof: Survivor,
        kept: &mut HashMap<u64, Flight>,
        keys: Keys,
    ) -> Result<Value, String> {
        let run = proof.id.run_id;
        let h = state.attached.get_mut(key).ok_or(STALE)?;
        let peer = Peer { pid: h.pid, uid: h.uid };
        if !h.leased
            || self.paused().is_some()
            || h.in_flight.contains_key(&run)
            || (!kept.contains_key(&run) && !state.frozen.contains_key(&run))
        {
            return Err(STALE.into());
        }
        let next = binding(&h.session, &proof.secret, &r.agent_token, peer)?;
        let db = self.runs.current.get().ok_or(PAUSED)?;
        let pending = db.pending_requests(run).map_err(|_| PAUSED)?;
        let lease = db
            .resume_lease(proof.id, &proof.old, &next, &run.to_string(), (self.boot_clock)())
            .map_err(|_| STALE)?;
        let agent = AgentId::new(key, &r.conversation);
        let mut flight = match kept.remove(&run) {
            Some(f) => f,
            None => {
                let tx = state.frozen.remove(&run).and_then(|f| f.tx).unwrap_or_else(|| {
                    let (tx, answer) = mpsc::channel();
                    state.resumed.push(Resumed {
                        agent: agent.clone(),
                        prompt: proof.input.text.clone(),
                        answer,
                    });
                    tx
                });
                let mut f = Flight::new(r.conversation.clone(), tx);
                f.models = crate::host::model_calls::Models::new(&proof.input.text);
                f.asked = proof.input.witness();
                f.origin = proof.input.origin;
                for (request_id, prompt) in pending {
                    if let Ok(event) = serde_json::from_value(json!({"kind":"request","request_id":request_id,
                        "prompt":prompt["prompt"],"options":prompt["options"]}))
                    {
                        if let Some(tx) = &f.tx {
                            let _ = tx.send(Chunk::Event(event));
                        }
                    }
                }
                f
            }
        };
        flight.right = Some(Right {
            id: lease.id,
            binding: next,
            expires: lease.expires,
            receipt: digest(&proof.secret),
        });
        h.in_flight.insert(run, flight);
        let mut live = Agent::with_keys(keys);
        live.turns = 1;
        h.agents.insert(r.conversation.clone(), live);
        state.issued.insert(r.conversation.clone());
        Ok(json!({"was":run,"turn_id":run,"generation":lease.id.generation,"proof":proof.secret}))
    }
}
