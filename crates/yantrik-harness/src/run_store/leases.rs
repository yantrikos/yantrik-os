//! Store side of the lease protocol. The host supplies verified peer bindings
//! and a boot clock (milliseconds including suspend). No adapter opts in here.
//! An immediate writer transaction serializes decisions across host processes.
use super::*;
use sha2::{Digest, Sha256};

const LIFETIME: i64 = 60_000;
const REJOIN: i64 = 30_000;

pub(super) const DDL: &str = "
CREATE TABLE IF NOT EXISTS leases (
    run_id INTEGER NOT NULL,
    generation INTEGER NOT NULL CHECK(generation > 0),
    attempt_no INTEGER NOT NULL,
    boot BLOB NOT NULL,
    issued INTEGER NOT NULL,
    expires INTEGER NOT NULL,
    resume_until INTEGER,
    session_tag TEXT NOT NULL,
    proof_hash BLOB NOT NULL,
    replay_blocked INTEGER NOT NULL CHECK(replay_blocked IN (0,1)),
    fenced INTEGER NOT NULL DEFAULT 0 CHECK(fenced IN (0,1)),
    PRIMARY KEY(run_id, generation),
    UNIQUE(run_id, proof_hash),
    FOREIGN KEY(run_id, attempt_no) REFERENCES attempts(run_id, attempt_no)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS leases_one_holder ON leases(run_id) WHERE fenced=0;
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaseClock {
    pub boot: [u8; 16],
    pub elapsed_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaseId {
    pub run_id: u64,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub id: LeaseId,
    pub attempt_no: u32,
    pub boot: [u8; 16],
    pub issued: i64,
    pub expires: i64,
    pub resume_until: Option<i64>,
    pub replay_blocked: bool,
    pub fenced: bool,
}

/// Call only with a verified session and an independently minted, fresh lease
/// secret. Neither bearer value is persisted, returned in snapshots or logged.
#[derive(Clone, PartialEq, Eq)]
pub struct LeaseBinding {
    session_tag: String,
    proof_hash: [u8; 32],
}

pub(super) fn session_tag(session: &str) -> String {
    format!("lease:{:x}", Sha256::digest(session.as_bytes()))
}

pub(crate) type Holder<'a> = (LeaseId, &'a LeaseBinding, LeaseClock);

pub(super) fn authorize(tx: &Transaction<'_>, run: u64, lease: Option<Holder<'_>>) -> Result<(), RunError> {
    match lease {
        Some((id, binding, now)) if id.run_id == run => verify(tx, id, binding, now, false).map(|_| ()),
        Some(_) => Err(RunError::LeaseRefused(run)),
        None => require_legacy(tx, run),
    }
}

mod lifecycle;
mod personal;

impl LeaseBinding {
    pub fn new(session: &str, proof: &str) -> Option<Self> {
        if session.is_empty() || proof.is_empty() || session == proof {
            return None;
        }
        Some(Self {
            session_tag: session_tag(session),
            proof_hash: Sha256::digest(proof.as_bytes()).into(),
        })
    }
}

pub(super) fn require_legacy(db: &Connection, id: u64) -> Result<(), RunError> {
    if db
        .prepare_cached("SELECT 1 FROM leases WHERE run_id=?1")?
        .exists([id])?
    {
        return Err(RunError::LeaseRefused(id));
    }
    Ok(())
}

fn latest(db: &Connection, run: u64) -> Result<Option<Lease>, RunError> {
    Ok(db
        .query_row(
            "SELECT generation,attempt_no,boot,issued,expires,resume_until,replay_blocked,fenced
         FROM leases WHERE run_id=?1 ORDER BY generation DESC LIMIT 1",
            [run],
            |row| {
                Ok(Lease {
                    id: LeaseId {
                        run_id: run,
                        generation: row.get(0)?,
                    },
                    attempt_no: row.get(1)?,
                    boot: row.get(2)?,
                    issued: row.get(3)?,
                    expires: row.get(4)?,
                    resume_until: row.get(5)?,
                    replay_blocked: row.get(6)?,
                    fenced: row.get(7)?,
                })
            },
        )
        .optional()?)
}

fn matches(db: &Connection, id: LeaseId, binding: &LeaseBinding) -> Result<bool, RunError> {
    Ok(db
        .prepare_cached("SELECT 1 FROM leases WHERE run_id=? AND generation=? AND session_tag=? AND proof_hash=?")?
        .exists(params![
            id.run_id,
            id.generation,
            binding.session_tag,
            binding.proof_hash
        ])?)
}

fn current(tx: &Transaction<'_>, id: LeaseId) -> Result<Lease, RunError> {
    latest(tx, id.run_id)?
        .filter(|l| l.id == id && !l.fenced)
        .ok_or(RunError::LeaseRefused(id.run_id))
}

fn once(n: usize, id: u64) -> Result<(), RunError> {
    if n != 1 {
        return Err(RunError::LeaseRefused(id));
    }
    Ok(())
}

fn expiry(tx: &Transaction<'_>, id: u64, clock: LeaseClock) -> Result<i64, RunError> {
    let deadline: Option<i64> = tx
        .query_row(
            "SELECT k.deadline FROM tasks k JOIN turns t USING(task_id) JOIN runs r USING(run_id)
         WHERE t.run_id=? AND k.state IN ('queued','running') AND r.state IN ('running','waiting-on-person')",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(RunError::LeaseRefused(id))?;
    let remaining = deadline.map_or(LIFETIME, |d| d.saturating_sub(now_ms()).min(LIFETIME));
    if remaining <= 0 || clock.elapsed_ms < 0 {
        return Err(RunError::LeaseRefused(id));
    }
    clock
        .elapsed_ms
        .checked_add(remaining)
        .ok_or(RunError::LeaseRefused(id))
}

fn verify(
    tx: &Transaction<'_>,
    id: LeaseId,
    holder: &LeaseBinding,
    clock: LeaseClock,
    resume: bool,
) -> Result<Lease, RunError> {
    let lease = current(tx, id)?;
    let frozen = lease.resume_until.is_some_and(|end| !resume || clock.elapsed_ms >= end);
    if frozen
        || lease.boot != clock.boot
        || clock.elapsed_ms < lease.issued
        || clock.elapsed_ms >= lease.expires
        || !matches(tx, id, holder)?
    {
        return Err(RunError::LeaseRefused(id.run_id));
    }
    expiry(tx, id.run_id, clock)?;
    Ok(lease)
}

fn issue(
    tx: &Transaction<'_>,
    id: LeaseId,
    attempt: u32,
    holder: &LeaseBinding,
    clock: LeaseClock,
    blocked: bool,
) -> Result<Lease, RunError> {
    let expires = expiry(tx, id.run_id, clock)?;
    once(
        tx.execute(
            "INSERT INTO leases(run_id,generation,attempt_no,boot,issued,expires,session_tag,proof_hash,replay_blocked)
         VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                id.run_id,
                id.generation,
                attempt,
                clock.boot,
                clock.elapsed_ms,
                expires,
                holder.session_tag,
                holder.proof_hash,
                blocked
            ],
        )?,
        id.run_id,
    )?;
    latest(tx, id.run_id)?.ok_or(RunError::LeaseRefused(id.run_id))
}

fn revoke(tx: &Transaction<'_>, id: LeaseId) -> Result<(), RunError> {
    once(
        tx.execute(
            "UPDATE leases SET fenced=1 WHERE run_id=? AND generation=? AND fenced=0",
            params![id.run_id, id.generation],
        )?,
        id.run_id,
    )
}

impl RunStore {
    fn write_lease<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T, RunError>) -> Result<T, RunError> {
        self.with(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let value = f(&tx)?;
            tx.commit()?;
            Ok(value)
        })
    }

    /// Read back the winner after a lost commit reply. A snapshot alone conveys no authority.
    pub fn lease(&self, run: u64) -> Result<Option<Lease>, RunError> {
        self.with(|db| latest(db, run))
    }

    /// Commit attempt 1 and its lease together. The caller blocks replay up front
    /// unless it can account for every effect a harness could start.
    pub fn claim_leased(
        &self,
        run: u64,
        holder: &LeaseBinding,
        wire: &str,
        clock: LeaseClock,
        replay_blocked: bool,
    ) -> Result<Lease, ClaimError> {
        self.with(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if wire.is_empty() {
                return Ok(Err(ClaimError::NotClaimable));
            }
            let attempt = match records::claim_first_in(&tx, run, &holder.session_tag, wire) {
                Ok(a) => a,
                Err(e) => return Ok(Err(e)),
            };
            let lease = issue(
                &tx,
                LeaseId {
                    run_id: run,
                    generation: 1,
                },
                attempt.attempt_no,
                holder,
                clock,
                replay_blocked,
            )?;
            tx.commit()?;
            Ok(Ok(lease))
        })?
    }

    /// Validate a claimed generation without renewing it. A later write must
    /// check the generation again in its own transaction.
    pub fn check_lease(&self, id: LeaseId, holder: &LeaseBinding, clock: LeaseClock) -> Result<(), RunError> {
        self.with(|db| {
            let tx = db.transaction()?;
            verify(&tx, id, holder, clock, false)?;
            Ok(())
        })
    }

    pub fn renew_lease(&self, id: LeaseId, holder: &LeaseBinding, clock: LeaseClock) -> Result<i64, RunError> {
        self.write_lease(|tx| {
            verify(tx, id, holder, clock, false)?;
            let until = expiry(tx, id.run_id, clock)?;
            once(
                tx.execute(
                    "UPDATE leases SET expires=? WHERE run_id=? AND generation=?",
                    params![until, id.run_id, id.generation],
                )?,
                id.run_id,
            )?;
            Ok(until)
        })
    }

    /// Commit before starting any work outside the receipt path. Monotone
    /// even when the same attempt moves to another session.
    pub fn block_replay(&self, id: LeaseId, holder: &LeaseBinding, clock: LeaseClock) -> Result<(), RunError> {
        self.write_lease(|tx| {
            verify(tx, id, holder, clock, false)?;
            once(
                tx.execute(
                    "UPDATE leases SET replay_blocked=1 WHERE run_id=? AND generation=?",
                    params![id.run_id, id.generation],
                )?,
                id.run_id,
            )
        })
    }

    /// On reopen, suspend execution before any adapter can dispatch. Another
    /// restart may shorten the window, never extend it.
    pub fn freeze_leases(&self, clock: LeaseClock) -> Result<usize, RunError> {
        self.write_lease(|tx| {
            let live: usize = tx.query_row("SELECT count(*) FROM leases WHERE fenced=0", [], |r| r.get(0))?;
            let frozen = tx.execute(
                "UPDATE leases SET resume_until=CASE WHEN boot!=?1 OR issued>?2 THEN 0
                 ELSE min(expires, coalesce(resume_until,expires), ?3) END WHERE fenced=0",
                params![clock.boot, clock.elapsed_ms, clock.elapsed_ms.saturating_add(REJOIN)],
            )?;
            if frozen != live {
                return Err(RunError::Storage("could not suspend all active leases".into()));
            }
            Ok(frozen)
        })
    }

    pub(crate) fn check_survivor(&self, id: LeaseId, holder: &LeaseBinding, clock: LeaseClock) -> Result<(), RunError> {
        self.with(|db| verify(&db.transaction()?, id, holder, clock, true).map(|_| ()))
    }

    /// A verified survivor keeps the same attempt, questions and retry budget.
    pub fn resume_lease(
        &self,
        id: LeaseId,
        old: &LeaseBinding,
        new: &LeaseBinding,
        wire: &str,
        clock: LeaseClock,
    ) -> Result<Lease, RunError> {
        self.write_lease(|tx| {
            if wire.is_empty() {
                return Err(RunError::LeaseRefused(id.run_id));
            }
            let was = verify(tx, id, old, clock, true)?;
            revoke(tx, id)?;
            once(
                tx.execute(
                    "UPDATE attempts SET session=?,wire_id=? WHERE run_id=? AND attempt_no=? AND ended_at IS NULL",
                    params![new.session_tag, wire, id.run_id, was.attempt_no],
                )?,
                id.run_id,
            )?;
            once(
                tx.execute(
                    "UPDATE runs SET owner=? WHERE run_id=?",
                    params![new.session_tag, id.run_id],
                )?,
                id.run_id,
            )?;
            let next = LeaseId {
                generation: id.generation + 1,
                ..id
            };
            append_in(
                tx,
                id.run_id,
                "lease_transferred",
                &json!({"generation":next.generation}),
                now_ms(),
            )?;
            issue(tx, next, was.attempt_no, new, clock, was.replay_blocked)
        })
    }

    /// A trusted death observation can revoke immediately. A timeout decision
    /// rechecks expiry under the write lock in case a renewal won the race.
    pub fn fence_lease(&self, id: LeaseId, clock: LeaseClock, confirmed_dead: bool) -> Result<(), RunError> {
        self.write_lease(|tx| {
            let was = current(tx,id)?;
            if !confirmed_dead && was.boot == clock.boot && clock.elapsed_ms < was.resume_until.unwrap_or(was.expires) {
                return Err(RunError::LeaseRefused(id.run_id));
            }
            revoke(tx,id)?;
            let at = now_ms();
            once(tx.execute(
                "UPDATE attempts SET ended_at=?,end_reason='fenced' WHERE run_id=? AND attempt_no=? AND ended_at IS NULL",
                params![at,id.run_id,was.attempt_no],
            )?,id.run_id)?;
            tx.execute("UPDATE requests SET state='expired' WHERE run_id=? AND state='pending'",[id.run_id])?;
            // Anchor the offer to this fence on the lease's boot. A later
            // shell cannot grant another five minutes by reopening runs.db.
            append_in(tx,id.run_id,"fenced",&json!({
                "generation":id.generation,
                "elapsed_ms":clock.elapsed_ms
            }),at)?;
            Ok(())
        })
    }

    /// A fenced turn is inert until a verified replacement wins this transaction.
    /// The host must first resolve the saved input and revalidate current authority.
    pub fn retry_leased(
        &self,
        id: LeaseId,
        new: &LeaseBinding,
        wire: &str,
        clock: LeaseClock,
    ) -> Result<Lease, RunError> {
        self.replace_fenced(id, new, wire, clock, None)
    }

    fn replace_fenced(
        &self,
        id: LeaseId,
        new: &LeaseBinding,
        wire: &str,
        clock: LeaseClock,
        personal: Option<i64>,
    ) -> Result<Lease, RunError> {
        let run = id.run_id;
        self.write_lease(|tx| {
            if let Some(until) = personal {
                personal::verify_press(tx, id, clock, until)?;
            }
            let was = latest(tx, run)?
                .filter(|l| l.id == id && l.fenced && l.replay_blocked == personal.is_some()
                    && (personal.is_none() || l.boot == clock.boot) && l.attempt_no == 1)
                .ok_or(RunError::LeaseRefused(run))?;
            if wire.is_empty() || state_in(tx, run)? != RunState::Running {
                return Err(RunError::LeaseRefused(run));
            }
            let turn = records::read_turn(tx, run)?.ok_or(RunError::LeaseRefused(run))?;
            let (state, labels): (String, String) =
                tx.query_row("SELECT state,labels FROM tasks WHERE task_id=?", [turn.task_id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            if !records::permits_claim(&state, &records::from_json(&labels)?, &turn.labels) {
                return Err(RunError::LeaseRefused(run));
            }
            once(
                tx.execute(
                    "UPDATE turns SET retries_left=retries_left-1 WHERE run_id=? AND retries_left=1",
                    [run],
                )?,
                run,
            )?;
            let at = now_ms();
            let attempt = was.attempt_no + 1;
            once(
                tx.execute(
                    "INSERT INTO attempts(run_id,attempt_no,session,wire_id,started_at) VALUES(?,?,?,?,?)",
                    params![run, attempt, new.session_tag, wire, at],
                )?,
                run,
            )?;
            once(
                tx.execute("UPDATE runs SET owner=? WHERE run_id=?", params![new.session_tag, run])?,
                run,
            )?;
            let next = LeaseId {
                generation: id.generation + 1,
                ..id
            };
            append_in(
                tx,
                run,
                "redelivered",
                &json!({"attempt":attempt,"generation":next.generation}),
                at,
            )?;
            if personal.is_some() {
                append_in(tx, run, "reply_restarted", &json!({ "attempt": attempt }), at)?;
            }
            // No further automatic delivery, even if a later policy changes.
            issue(tx, next, attempt, new, clock, true)
        })
    }

    pub fn finish_leased(
        &self,
        id: LeaseId,
        holder: &LeaseBinding,
        clock: LeaseClock,
        to: RunState,
    ) -> Result<(), RunError> {
        self.settle_lease(id, holder, clock, to, None)
    }

    pub(crate) fn settle_lease(&self, id: LeaseId, holder: &LeaseBinding, clock: LeaseClock, to: RunState, why: Option<&str>) -> Result<(), RunError> {
        self.write_lease(|tx| {
            if !matches!(to, RunState::Done | RunState::Failed) {
                return Err(RunError::LeaseRefused(id.run_id));
            }
            verify(tx, id, holder, clock, false)?;
            if let Some(why) = why {
                append_in(tx, id.run_id, "failure", &json!({"why":why}), now_ms())?;
            }
            revoke(tx, id)?;
            transition_in(tx, id.run_id, to, now_ms())?;
            Ok(())
        })
    }

    /// Erase and delivery serialize on the same writer. Only an undelivered
    /// turn needs withdrawal. An active holder may finish, but its input is
    /// retired before the vault sweeps, even across a crash or transfer.
    pub(crate) fn erase_saved_input(&self, run: u64) -> Result<bool, RunError> {
        self.write_lease(|tx| {
            let state = state_in(tx, run)?;
            if state.is_final() {
                return Ok(false);
            }
            if let Some(lease) = latest(tx, run)? {
                if !lease.fenced {
                    once(
                        tx.execute(
                            "UPDATE leases SET replay_blocked=1 WHERE run_id=? AND generation=?",
                            params![run, lease.id.generation],
                        )?,
                        run,
                    )?;
                    // The immutable request stays intact for submission deduplication.
                    once(tx.execute("UPDATE turns SET input_ref='' WHERE run_id=?", [run])?, run)?;
                    return Ok(false);
                }
            } else if state != RunState::Accepted {
                // Legacy delivery already retired the input while Erase searched.
                return Ok(false);
            }
            transition_in(tx, run, RunState::Cancelled, now_ms())?;
            Ok(true)
        })
    }

    /// Trusted Stop wins even between fence and retry,
    /// or before a disconnected turn has rejoined the host's in-memory queue.
    pub fn withdraw_leased(&self, run: u64) -> Result<bool, RunError> {
        self.write_lease(|tx| {
            let Some(lease) = latest(tx, run)? else {
                return Ok(false);
            };
            if state_in(tx, run)?.is_final() {
                return Ok(false);
            }
            if !lease.fenced {
                revoke(tx, lease.id)?;
            }
            transition_in(tx, run, RunState::Cancelled, now_ms())?;
            Ok(true)
        })
    }

    /// One private log record per late chunk. Never release its text via events().
    /// After an erasure keep counting without reintroducing conversation text.
    pub fn record_fenced_output(&self, id: LeaseId, old: &LeaseBinding, delta: &str) -> Result<(), RunError> {
        self.write_lease(|tx| {
            if !matches(tx, id, old)?
                || !tx
                    .prepare_cached("SELECT 1 FROM leases WHERE run_id=? AND generation=? AND fenced=1")?
                    .exists(params![id.run_id, id.generation])?
            {
                return Err(RunError::LeaseRefused(id.run_id));
            }
            let erased = tx
                .prepare_cached(
                    "SELECT 1 FROM runs r JOIN runs q USING(harness,conversation)
                 JOIN redactions e ON q.run_id=e.run_id WHERE r.run_id=? AND e.used_up=0",
                )?
                .exists([id.run_id])?;
            let payload = json!({"generation":id.generation,"delta":if erased { "" } else { delta }});
            append_in(tx, id.run_id, "fenced_output", &payload, now_ms())?;
            Ok(())
        })
    }

    pub fn fenced_output_count(&self, run: u64) -> Result<u64, RunError> {
        self.with(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM events WHERE run_id=? AND kind='fenced_output'",
                [run],
                |row| row.get(0),
            )?)
        })
    }
}
