//! Negotiated v1 turn leases. Only the two adapters that speak this protocol
//! opt in. Their own tool loops make replay unsafe, even before the first event.
use super::*;
use crate::run_store::{Lease, LeaseBinding, LeaseClock, LeaseId};
use serde_json::{json, Value};

mod fence;
pub(super) mod recovery;

const STALE: &str = "This turn is no longer held by this adapter.";
pub(super) const PAUSED: &str = "I can’t keep a record right now, so I’ve paused.";
const OFFER_MS: i64 = 10_000;

/// Linux reports boot uptime including suspend. A missing clock never grants
/// an attempt. Legacy adapters do not depend on this clock.
pub(super) fn clock() -> LeaseClock {
    LeaseClock::current().unwrap_or(LeaseClock {
        boot: [0; 16],
        elapsed_ms: -1,
    })
}

impl LeaseClock {
    /// Read the host clock used for lease comparisons, including suspend.
    pub fn current() -> Option<LeaseClock> {
        static BOOT: std::sync::OnceLock<[u8; 16]> = std::sync::OnceLock::new();
        let boot = match BOOT.get() {
            Some(id) => *id,
            None => {
                let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
                let bytes = u128::from_str_radix(&id.trim().replace('-', ""), 16)
                    .ok()?
                    .to_be_bytes();
                *BOOT.get_or_init(|| bytes)
            }
        };
        let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
        let (seconds, hundredths) = uptime.split_whitespace().next()?.split_once('.')?;
        Some(LeaseClock {
            boot,
            elapsed_ms: seconds.parse::<i64>().ok()? * 1000 + hundredths.parse::<i64>().ok()? * 10,
        })
    }
}

pub(super) struct Offer {
    run: u64,
    nonce: String,
    until: i64,
}

pub(super) struct Right {
    pub(super) id: LeaseId,
    binding: LeaseBinding,
    expires: i64,
    // Hash of the claim secret, for receipt lookup before the adapter has
    // even learned its conversation token. Never return executable input twice.
    receipt: [u8; 32],
}

pub(super) struct Frozen {
    pub(super) agent: AgentId,
    pub(super) lease: Lease,
    pub(super) tx: Option<Sender<Chunk>>,
}

fn digest(s: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).into()
}

fn binding(session: &str, secret: &str, token: &str, peer: Peer) -> Result<LeaseBinding, String> {
    if secret.len() != 64 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) || !well_formed_token(token) {
        return Err(STALE.into());
    }
    let pid = peer.pid.ok_or(STALE)?;
    let uid = peer.uid.ok_or(STALE)?;
    LeaseBinding::new(session, &format!("{uid}:{pid}:{token}:{secret}")).ok_or_else(|| STALE.into())
}

impl Attached {
    fn exact_peer(&self, peer: Peer) -> bool {
        self.leased && self.pid == peer.pid && self.uid == peer.uid
    }

    pub(super) fn offer_or_claim(
        &mut self,
        run: u64,
        params: &Value,
        peer: Peer,
        now: LeaseClock,
    ) -> Result<bool, String> {
        if !self.exact_peer(peer) || now.elapsed_ms < 0 {
            return Err(STALE.into());
        }
        let old = self.offer.as_ref().filter(|o| o.run == run && now.elapsed_ms < o.until);
        if let Some(claim) = params.get("claim") {
            let offer = old.ok_or(STALE)?;
            if claim["turn_id"].as_u64() != Some(run)
                || !same_secret(&offer.nonce, claim["offer"].as_str().unwrap_or(""))
            {
                return Err(STALE.into());
            }
            self.offer = None;
            return Ok(true);
        }
        if old.is_none() {
            self.offer = Some(Offer {
                run,
                nonce: random_hex(24)?,
                until: now.elapsed_ms + OFFER_MS,
            });
        }
        Ok(false)
    }

    pub(super) fn offer_reply(&self) -> Value {
        self.offer
            .as_ref()
            .map_or_else(|| json!({}), |o| json!({"offer":{"turn_id":o.run,"offer":o.nonce}}))
    }

    fn receipt(&self, status: &Value, peer: Peer) -> Result<Value, String> {
        let run = status["turn_id"].as_u64().ok_or(STALE)?;
        let right = self.in_flight.get(&run).and_then(|f| f.right.as_ref()).ok_or(STALE)?;
        if !self.exact_peer(peer) || digest(status["proof"].as_str().unwrap_or("")) != right.receipt {
            return Err(STALE.into());
        }
        Ok(json!({"claimed":run,"generation":right.id.generation}))
    }
}

impl Host {
    /// A conversation credential authenticates the agent, not a flight.
    /// On a negotiated connection, check the current holder again at the
    /// tool door, including when an approval releases a queued call.
    pub(super) fn can_act(&self, h: &Attached, conversation: &str) -> bool {
        if !h.leased || conversation == AgentId::GATEWAY {
            return true;
        }
        h.in_flight.values().any(|f| {
            if f.conversation != conversation || f.tx.is_none() {
                return false;
            }
            let Some((id, binding, now)) = f.holder(self) else {
                return false;
            };
            // Any harness: the first use of the conversation's credential at the door is an act of
            // the run, recorded before it is granted, so no later cut offers Try again after it.
            self.runs.current.get().is_some_and(|db| db.desktop_action(id, binding, now).is_ok())
        })
    }

    pub(super) fn claim_right(
        &self,
        store: &RunStore,
        run: u64,
        target: &durable::Target,
        params: &Value,
        peer: Peer,
        retry: Option<(LeaseId, i64)>,
    ) -> Result<Right, String> {
        let secret = params["claim"]["proof"].as_str().ok_or(STALE)?;
        let owner = binding(&target.session, secret, target.given(), peer)?;
        let now = (self.boot_clock)();
        let claim = match retry {
            Some((id, until)) => store.claim_pressed(id, &owner, now, until).map_err(|_| ()),
            None => store
                .claim_leased(run, &owner, &run.to_string(), now, true)
                .map_err(|_| ()),
        };
        let lease = match claim {
            Ok(l) => l,
            Err(_) => {
                // The commit reply may have been lost. Only our exact proof
                // can continue the committed claim. Never try a second claim.
                let id = LeaseId {
                    run_id: run,
                    generation: retry.map_or(1, |(id, _)| id.generation + 1),
                };
                store.check_lease(id, &owner, now).map_err(|_| PAUSED)?;
                store
                    .lease(run)
                    .map_err(|_| PAUSED)?
                    .filter(|l| l.id == id && !l.fenced)
                    .ok_or(PAUSED)?
            }
        };
        Ok(Right {
            id: lease.id,
            binding: owner,
            expires: lease.expires,
            receipt: digest(secret),
        })
    }

    // Never buffer these events. A tool can run only after the adapter
    // receives a positive acknowledgement of this exact committed write.
    pub(super) fn pi_guard(&self, h: &Attached, run: u64, kind: &str) -> Result<Value, String> {
        if !h.leased || h.announced.id != "pi" {
            return Err(STALE.into());
        }
        let holder = h
            .in_flight
            .get(&run)
            .filter(|f| f.tx.is_some())
            .and_then(|f| f.holder(self))
            .ok_or(STALE)?;
        let generation = holder.0.generation;
        self.runs
            .current
            .get()
            .ok_or(PAUSED)?
            .append_bound(run, kind, &json!({"generation":generation}), Some(holder))
            .map_err(|_| PAUSED)?;
        Ok(json!({"recorded":kind,"generation":generation}))
    }

    /// A replacement is a presentation change inside a proven flight. No
    /// prompt is reissued and no attempt or tool is started by the host.
    pub(super) fn restart_reply(&self, h: &Attached, run: u64) -> Result<Value, String> {
        if !h.leased || h.announced.id != "pi" {
            return Err(STALE.into());
        }
        let flight = h.in_flight.get(&run).ok_or(STALE)?;
        let tx = flight.tx.as_ref().ok_or(STALE)?;
        let holder = flight.holder(self).ok_or(STALE)?;
        self.runs
            .current
            .get()
            .ok_or(PAUSED)?
            .append_bound(run, "reply_restarted", &json!({}), Some(holder))
            .map_err(|_| "Check what finished before trying again.")?;
        tx.send(Chunk::ReplyRestarted).map_err(|_| STALE)?;
        Ok(json!({}))
    }

    pub(super) fn claim_status(&self, params: &Value, peer: Peer) -> Result<Value, String> {
        let mut state = self.lock();
        self.reap(&mut state);
        let h = Self::touch(&mut state.attached, params, peer, &*self.descends)?;
        h.receipt(&params["claim_status"], peer)
    }

    /// All turn-bearing messages, including heartbeats and tool events,
    /// must prove the generation. The store repeats verification inside each write.
    pub(super) fn authorize_turn(&self, h: &Attached, run: u64, p: &Value, peer: Peer) -> Result<(), String> {
        let Some(right) = h.in_flight.get(&run).and_then(|f| f.right.as_ref()) else {
            if p.get("lease").is_some()
                || (!h.in_flight.contains_key(&run)
                    && run != 0
                    && self
                        .runs
                        .current
                        .get()
                        .is_some_and(|db| !matches!(db.lease(run), Ok(None))))
            {
                return Err(STALE.into());
            }
            return Ok(());
        };
        let supplied = &p["lease"];
        if !h.exact_peer(peer)
            || supplied["generation"].as_u64() != Some(right.id.generation)
            || digest(supplied["proof"].as_str().ok_or(STALE)?) != right.receipt
        {
            return Err(STALE.into());
        }
        self.runs
            .current
            .get()
            .ok_or(PAUSED)?
            .check_lease(right.id, &right.binding, (self.boot_clock)())
            .map_err(|_| STALE.to_string())
    }

    /// A revoked, authenticated writer may only add to the private late log.
    pub(super) fn late_chunk(&self, p: &Value, peer: Peer, run: u64, delta: &str) -> bool {
        let l = &p["lease"];
        let Some(generation) = l["generation"].as_u64() else {
            return false;
        };
        let Ok(owner) = binding(
            p["session"].as_str().unwrap_or(""),
            l["proof"].as_str().unwrap_or(""),
            l["agent_token"].as_str().unwrap_or(""),
            peer,
        ) else {
            return false;
        };
        self.runs.current.get().is_some_and(|db| {
            !delta.is_empty()
                && db
                    .record_fenced_output(
                        LeaseId {
                            run_id: run,
                            generation,
                        },
                        &owner,
                        delta,
                    )
                    .is_ok()
        })
    }
}

impl Flight {
    pub(super) fn holder(&self, host: &Host) -> Option<(LeaseId, &LeaseBinding, LeaseClock)> {
        self.right.as_ref().map(|r| (r.id, &r.binding, (host.boot_clock)()))
    }
    pub(super) fn heartbeat(&mut self, host: &Host) -> Result<(), String> {
        if let Some(r) = self.right.as_mut() {
            r.expires = host
                .runs
                .current
                .get()
                .ok_or(PAUSED)?
                .renew_lease(r.id, &r.binding, (host.boot_clock)())
                .map_err(|_| STALE)?;
        }
        Ok(())
    }
}
