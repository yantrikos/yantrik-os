//! The pump: one adapter into the one ingestion, a bounded number of batches at a time.

use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_brain::agenda::Switches;
use yantrik_brain::ingest;

use crate::adapter::{Adapter, SyncState};

/// The most signals one batch holds (the mail adapter answers at most this many).
pub const BATCH: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// The most batches this pump takes before it stops and leaves the rest for the next one.
    pub batches: usize,
    /// Whether the adapter is due a `sync` (the caller's timer decides).
    pub sync_due: bool,
    /// When the pump must be done, and how long one call of the adapter may take at most (its
    /// timeout). A step that calls the adapter is not begun unless a whole call still fits before
    /// the deadline, so the pump returns by it. `None`: no deadline.
    pub deadline: Option<Deadline>,
    /// Ask the adapter whether it is on before anything else. A caller whose own clock already knows
    /// (and which stops when a sync says off) leaves it out and spends no call on it.
    pub describe: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadline {
    pub at: Instant,
    pub call: Duration,
}

impl Deadline {
    fn passed(&self) -> bool {
        Instant::now() + self.call > self.at
    }
}

/// Where the pump was when it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Describe,
    Sync,
    Pending,
    Take,
    Ack,
}

/// Why the pump stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Nothing more is pending.
    Empty,
    /// The budget of batches is spent; more may be waiting.
    Budget,
    /// Private mode or the Brain switch: the adapter was not even asked.
    Switches,
    /// The deadline came before the work was done; more may be waiting.
    Deadline,
    /// The adapter's own switch is off: neither `sync` nor `pending` was called.
    Disabled,
    Failed(Step),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub synced: bool,
    pub batches: usize,
    /// Signals the ingestion has on disk from this pump, new and already-present alike.
    pub taken: usize,
    /// Signals the adapter settled.
    pub acked: usize,
    /// The most items one batch held that the adapter could not read (they stay pending).
    pub unreadable: usize,
    pub stop: Stop,
}

/// `sync` when due, then repeat `pending` → `take` → `ack` until nothing is pending, the budget
/// is spent, or a step fails.
///
/// Only what `take` returned is acknowledged. A failed `ack` is not undone: the next pump is
/// offered the same signals and `take` returns them again. Under Private mode or with the Brain
/// switch off the adapter is not asked at all, so it keeps everything. A disabled adapter is
/// asked nothing past `describe`.
pub fn pump(conn: &Connection, now: f64, switches: Switches, adapter: &dyn Adapter, budget: Budget) -> Report {
    pump_with(conn, now, switches, adapter, budget, &mut Vec::new())
}

/// [`pump`] with a carry: the identities that an earlier pump took and could not acknowledge in time.
/// They are acknowledged **before** `pending` is asked, and what this pump takes and cannot acknowledge
/// is added to them. Only identities (hashes the brain keeps), never a subject or an address. The caller
/// keeps the carry for the run it belongs to and drops it when the run ends. Under Private mode or with
/// the Brain switch off the adapter is asked nothing, the carry included.
pub fn pump_with(conn: &Connection, now: f64, switches: Switches, adapter: &dyn Adapter, budget: Budget, owed: &mut Vec<String>) -> Report {
    let mut r = Report { synced: false, batches: 0, taken: 0, acked: 0, unreadable: 0, stop: Stop::Empty };
    if switches.private || !switches.enabled {
        r.stop = Stop::Switches;
        return r;
    }
    let late = |mut r: Report| {
        r.stop = Stop::Deadline;
        r
    };
    let over = || budget.deadline.is_some_and(|d| d.passed());
    let fail = |mut r: Report, step: Step, e: &dyn std::fmt::Display| {
        // What the system said may hold an address; it is for a debug log and no more.
        tracing::debug!(?step, error = %e, "the pump stopped");
        tracing::warn!(?step, "the pump stopped on a failed step");
        r.stop = Stop::Failed(step);
        r
    };
    if over() {
        return late(r);
    }
    if budget.describe {
        match adapter.describe() {
            Ok(d) if d.enabled => {}
            Ok(_) => {
                r.stop = Stop::Disabled;
                return r;
            }
            Err(e) => return fail(r, Step::Describe, &e),
        }
    }
    if budget.sync_due {
        if over() {
            return late(r);
        }
        match adapter.sync() {
            Ok(s) => r.synced = s.state == SyncState::Read,
            Err(e) => return fail(r, Step::Sync, &e),
        }
    }
    if !owed.is_empty() {
        if over() {
            return late(r);
        }
        match adapter.ack(owed) {
            // Already settled (or no longer named): nothing is owed any more.
            Ok(n) => {
                r.acked += n;
                owed.clear();
            }
            Err(e) => return fail(r, Step::Ack, &e),
        }
    }
    while r.batches < budget.batches {
        if over() {
            return late(r);
        }
        let offered = match adapter.pending(BATCH) {
            Ok(b) => b,
            Err(e) => return fail(r, Step::Pending, &e),
        };
        r.unreadable = r.unreadable.max(offered.unreadable);
        let batch = offered.signals;
        if batch.is_empty() {
            if offered.unreadable > 0 {
                // All that is left cannot be read: asking again would only spin.
                return fail(r, Step::Pending, &"every pending item is unreadable");
            }
            r.stop = Stop::Empty;
            return r;
        }
        if over() {
            // The acknowledgement would not fit: take nothing. Taking what cannot be settled would only be
            // offered again, every tick, ahead of everything behind it.
            return late(r);
        }
        let taken = match take_bounded(conn, now, switches, &batch, budget.deadline) {
            Ok(t) => t,
            // The database was held past what is left of the tick: nothing was taken.
            Err(e) if is_busy(&e) => return late(r),
            Err(e) => return fail(r, Step::Take, &e),
        };
        r.batches += 1;
        r.taken += taken.len();
        if taken.is_empty() {
            // Offered something and kept none of it: asking again would only spin.
            return fail(r, Step::Take, &"nothing was taken");
        }
        if over() {
            // Taken and not acknowledged in time: carried, and acknowledged first by the next pump.
            carry(owed, &taken);
            return late(r);
        }
        match adapter.ack(&taken) {
            // A batch that settled none would be offered again unchanged, every pump.
            Ok(0) => return fail(r, Step::Ack, &"the acknowledgement settled nothing"),
            Ok(n) => r.acked += n,
            Err(e) => {
                carry(owed, &taken);
                return fail(r, Step::Ack, &e);
            }
        }
    }
    r.stop = Stop::Budget;
    r
}

fn carry(owed: &mut Vec<String>, taken: &[String]) {
    for t in taken {
        if !owed.contains(t) {
            owed.push(t.clone());
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if matches!(f.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
}

/// `ingest::take`, waiting on a busy database no longer than what is left of the deadline (the worker's
/// connection may wait much longer than a tick has). The connection's own wait is put back after.
fn take_bounded(conn: &Connection, now: f64, switches: Switches, batch: &[yantrik_brain::ingest::Signal], deadline: Option<Deadline>) -> rusqlite::Result<Vec<String>> {
    let Some(d) = deadline else { return ingest::take(conn, now, switches, batch) };
    let before: Option<i64> = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).ok();
    let _ = conn.busy_timeout(d.at.saturating_duration_since(Instant::now()));
    let taken = ingest::take(conn, now, switches, batch);
    if let Some(ms) = before {
        let _ = conn.busy_timeout(Duration::from_millis(ms.max(0) as u64));
    }
    taken
}
