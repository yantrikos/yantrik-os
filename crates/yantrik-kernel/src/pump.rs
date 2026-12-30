//! The pump: one adapter into the one ingestion, a bounded number of batches at a time.

use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_brain::agenda::Switches;
use yantrik_brain::ingest::{self, CommitGate};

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
    /// The caller said the pump may no longer act (the run it belongs to was reset). Nothing more was
    /// asked, taken or acknowledged, and what the pump held was dropped.
    Cancelled,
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
    pump_with(conn, now, switches, adapter, budget, &mut Vec::new(), &Whole)
}

/// [`pump`] with a carry: the identities that an earlier pump took and could not acknowledge in time.
/// They are acknowledged **before** `pending` is asked, and what this pump takes and cannot acknowledge
/// is added to them. Only identities (hashes the brain keeps), never a subject or an address. The caller
/// keeps the carry for the run it belongs to and drops it when the run ends. Under Private mode or with
/// the Brain switch off the adapter is asked nothing, the carry included.
///
/// `run` says whether the pump may still act (`still`), is asked before the carry's acknowledgement, before each `pending`, before each `take` and before
/// each acknowledgement: false, and the pump stops with [`Stop::Cancelled`], takes and acknowledges nothing
/// more, and drops what it held in `owed`. A batch already taken and not acknowledged then is offered again by
/// the adapter, and `take` ignores what is already in the agenda, so nothing is lost or doubled. The kernel
/// does not know what a reset is; the caller does.
pub fn pump_with(conn: &Connection, now: f64, switches: Switches, adapter: &dyn Adapter, budget: Budget, owed: &mut Vec<String>, run: &dyn Run) -> Report {
    let still = || run.still();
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
    let cancelled = |mut r: Report, owed: &mut Vec<String>| {
        owed.clear();
        r.stop = Stop::Cancelled;
        r
    };
    if !still() {
        return cancelled(r, owed);
    }
    // What the system said may hold an address: the log says of which kind (from the error itself), no more.
    let service = |e: &dyn std::fmt::Display| crate::kind::service_kind(&e.to_string());
    let fail = |mut r: Report, step: Step, kind: &str| {
        tracing::warn!(?step, kind, "the pump stopped on a failed step");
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
            Err(e) => return fail(r, Step::Describe, service(&e)),
        }
    }
    if budget.sync_due {
        if over() {
            return late(r);
        }
        match adapter.sync() {
            Ok(s) => r.synced = s.state == SyncState::Read,
            Err(e) => return fail(r, Step::Sync, service(&e)),
        }
    }
    if !owed.is_empty() {
        if !still() {
            return cancelled(r, owed);
        }
        if over() {
            return late(r);
        }
        match adapter.ack(owed) {
            // Already settled (or no longer named): nothing is owed any more.
            Ok(n) => {
                r.acked += n;
                owed.clear();
            }
            Err(e) => return fail(r, Step::Ack, service(&e)),
        }
    }
    while r.batches < budget.batches {
        if !still() {
            return cancelled(r, owed);
        }
        if over() {
            return late(r);
        }
        let offered = match adapter.pending(BATCH) {
            Ok(b) => b,
            Err(e) => return fail(r, Step::Pending, service(&e)),
        };
        r.unreadable = r.unreadable.max(offered.unreadable);
        let batch = offered.signals;
        if batch.is_empty() {
            if offered.unreadable > 0 {
                // All that is left cannot be read: asking again would only spin.
                return fail(r, Step::Pending, "other");
            }
            r.stop = Stop::Empty;
            return r;
        }
        if !still() {
            return cancelled(r, owed);
        }
        if over() {
            // The acknowledgement would not fit: take nothing. Taking what cannot be settled would only be
            // offered again, every tick, ahead of everything behind it.
            return late(r);
        }
        let taken = match take_bounded(conn, now, switches, &batch, budget.deadline, run) {
            Ok(Some(t)) => t,
            // The run was reset before the commit: the gate refused it, and nothing was written.
            Ok(None) => return cancelled(r, owed),
            // The database was held past what is left of the tick, or the wait ended because of a reset:
            // nothing was taken.
            Err(e) if is_busy(&e) => return if still() { late(r) } else { cancelled(r, owed) },
            Err(e) => return fail(r, Step::Take, crate::kind::store_kind(&e)),
        };
        r.batches += 1;
        r.taken += taken.len();
        if taken.is_empty() {
            // Offered something and kept none of it: asking again would only spin.
            return fail(r, Step::Take, "other");
        }
        if !still() {
            // Taken, and the run was reset: not carried. The adapter offers them again.
            //
            // An acknowledgement already on its way when the reset lands may still finish, and that is harmless:
            // after `Off` the service has no index left to settle against; after `Restarted` the signals are
            // offered again and taking them is idempotent. Nothing is carried across a reset either way.
            return cancelled(r, owed);
        }
        if over() {
            // Taken and not acknowledged in time: carried, and acknowledged first by the next pump.
            carry(owed, &taken);
            return late(r);
        }
        match adapter.ack(&taken) {
            // A batch that settled none would be offered again unchanged, every pump.
            Ok(0) => return fail(r, Step::Ack, "other"),
            Ok(n) => r.acked += n,
            Err(e) => {
                carry(owed, &taken);
                return fail(r, Step::Ack, service(&e));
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

/// What a caller says about the run a pump belongs to. The kernel does not know what a reset is; the caller
/// does, and answers.
pub trait Run: CommitGate {
    /// May the pump still act?
    fn still(&self) -> bool;
    /// The same question for the busy handler, which SQLite calls on this thread with nothing of ours in hand.
    fn watcher(&self) -> Box<dyn Fn() -> bool>;
}

/// A run that is never reset.
pub struct Whole;

impl CommitGate for Whole {
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool> {
        commit().map(|()| true)
    }
}

impl Run for Whole {
    fn still(&self) -> bool {
        true
    }
    fn watcher(&self) -> Box<dyn Fn() -> bool> {
        Box::new(|| true)
    }
}

thread_local! {
    /// When the take in progress on this thread must stop waiting (the pump runs on one thread).
    static TAKE_BY: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// Whether the run it belongs to still stands.
    static WATCH: std::cell::RefCell<Option<Box<dyn Fn() -> bool>>> = const { std::cell::RefCell::new(None) };
}

/// How many times SQLite has asked the handler to wait (a counter for tests that need to know a take is waiting).
static WAITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn busy_waits() -> usize {
    WAITS.load(std::sync::atomic::Ordering::SeqCst)
}

/// SQLite asks this each time it would wait: another few milliseconds, until the deadline or until the run is
/// reset, then no. It reads the absolute deadline at **every** wait, so a take that waits more than once (the
/// first write, the commit, a rollback journal's wait for readers) is bounded in all and not per wait.
fn busy_until_deadline(_tries: i32) -> bool {
    WAITS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if !WATCH.with(|w| w.borrow().as_ref().map_or(true, |f| f())) {
        return false;
    }
    match TAKE_BY.with(|t| t.get()) {
        Some(by) if Instant::now() < by => {
            std::thread::sleep(POLL.min(by.saturating_duration_since(Instant::now())));
            true
        }
        _ => false,
    }
}

/// How often a take that cannot get the database looks at the clock again.
const POLL: Duration = Duration::from_millis(5);

/// The connection's wait and this thread's deadline for the length of one take, put back by `Drop`: every way
/// out of the take, a panic included, restores them.
struct TakeScope<'a> {
    conn: &'a Connection,
    before: i64,
}

impl<'a> TakeScope<'a> {
    fn enter(conn: &'a Connection, by: Instant, watch: Box<dyn Fn() -> bool>) -> rusqlite::Result<TakeScope<'a>> {
        // The real value, or the error: no guess is put back later.
        let before: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        let scope = TakeScope { conn, before };
        TAKE_BY.with(|t| t.set(Some(by)));
        WATCH.with(|w| *w.borrow_mut() = Some(watch));
        conn.busy_handler(Some(busy_until_deadline))?;
        Ok(scope)
    }
}

impl Drop for TakeScope<'_> {
    fn drop(&mut self) {
        TAKE_BY.with(|t| t.set(None));
        WATCH.with(|w| *w.borrow_mut() = None);
        // `busy_timeout` installs SQLite's own handler again, in place of ours.
        if self.conn.busy_timeout(Duration::from_millis(self.before.max(0) as u64)).is_err() {
            tracing::warn!("the connection's own wait could not be put back");
        }
    }
}

/// Whether a take's deadline is set on this thread (for the test that a panic leaves none).
#[cfg(test)]
pub(crate) fn take_deadline_set() -> bool {
    TAKE_BY.with(|t| t.get().is_some())
}

/// `take`, waiting on a busy database no longer than what is left of the deadline, in all (the worker's
/// connection may wait much longer than a tick has), and giving up the moment the run is reset: the wait ends
/// within one poll, and the commit itself runs only under the run's gate. `Ok(None)`: the gate refused.
fn take_bounded(
    conn: &Connection,
    now: f64,
    switches: Switches,
    batch: &[yantrik_brain::ingest::Signal],
    deadline: Option<Deadline>,
    run: &dyn Run,
) -> rusqlite::Result<Option<Vec<String>>> {
    let gate: &dyn CommitGate = run;
    let Some(d) = deadline else { return ingest::take_gated(conn, now, switches, batch, gate) };
    let _scope = TakeScope::enter(conn, d.at, run.watcher())?;
    ingest::take_gated(conn, now, switches, batch, gate)
}
