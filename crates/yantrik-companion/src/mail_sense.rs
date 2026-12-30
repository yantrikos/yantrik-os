//! The mail sense's door (work-and-initiative design 4.10, 4.4): the shell's way to the mail
//! adapter and the pump, without the shell depending on the kernel crate. Nothing of the kernel's
//! types leaves this file; the shell gets the small typed results below.
//!
//! Two calls, and they never mix:
//!
//! - [`sync_once`] reads the mailbox through the email service (a 60 s call). It takes no
//!   database. It is for the shell's own clock thread.
//! - [`pump_once`] takes the signals the service already holds into the agenda. It is given the
//!   companion worker's connection and opens none, makes calls of 1 s each at most (wall time), never
//!   calls `sync`, and returns by its 2 s deadline: no call is begun that would not fit, and the take's
//!   waits on a busy database end at the deadline, in all (a busy handler reads it at every wait, 5 ms
//!   apart). What no wait bounds is a local disk write already in progress. A pump that began before a
//!   reset (`forget()`, a sync answering `Off` or `Restarted`) does nothing after it.
//!
//! [`stats`] says what `describe` may show, from what the two calls cached; it makes no call.
//! Nothing here logs or keeps an address, a subject, an account's id or the service's error text.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_brain::agenda::Switches;
use yantrik_kernel::{pump_with, Adapter, Budget, MailAdapter, Names, Run, Stop, SyncState};

/// How long one `email.sync` may take: it reads a mailbox over the network.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(60);
/// A sync is, at most, an `ensure` (the service starting), a `describe`, a `sync` and a `describe` again.
/// The shell's stop waits for this long (plus a little) for one that is running.
pub const SYNC_CALLS: u32 = 3;
pub const ENSURE_BOUND: Duration = Duration::from_secs(5);
pub const SYNC_BOUND: Duration = Duration::from_secs(SYNC_TIMEOUT.as_secs() * SYNC_CALLS as u64 + ENSURE_BOUND.as_secs());
/// How long one call of a pump may take, and how long the whole pump may take.
pub const PUMP_CALL: Duration = Duration::from_secs(1);
pub const PUMP_DEADLINE: Duration = Duration::from_secs(2);
/// The batches one pump takes (50 signals each).
pub const PUMP_BATCHES: usize = 2;
/// How many failed pumps in a row before a failure no longer asks for another.
pub const MAX_FAILED_PUMPS: u32 = 5;

/// What one [`sync_once`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// The index is switched off in the service: nothing was read.
    Off,
    /// The service restarted under the call: nothing was read, and nothing is wrong.
    Restarted,
    Synced { more: bool, new_signals: usize },
    Failed,
    /// The caller's `go` said no between the `describe` and the `sync` (Private mode, the lock, a stop):
    /// nothing was read.
    Skipped,
}

/// Why a pump stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PumpStop {
    Empty,
    Budget,
    Deadline,
    /// Private mode or the Brain switch: the service was not asked.
    Switches,
    /// The service's own switch is off.
    Disabled,
    Failed,
    /// The run was reset (the switch went off, the service restarted, the index was switched off) before or
    /// while this pump ran: nothing more was asked, taken or acknowledged.
    Reset,
}

impl PumpStop {
    pub fn word(self) -> &'static str {
        match self {
            PumpStop::Empty => "empty",
            PumpStop::Budget => "budget",
            PumpStop::Deadline => "deadline",
            PumpStop::Switches => "switches",
            PumpStop::Disabled => "disabled",
            PumpStop::Failed => "failed",
            PumpStop::Reset => "reset",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpOutcome {
    pub stop: PumpStop,
    pub batches: usize,
    pub taken: usize,
    pub acked: usize,
    pub unreadable: usize,
}

/// The last pump, for `describe`: numbers and a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPump {
    pub at: i64,
    pub taken: usize,
    pub acked: usize,
    pub unreadable: usize,
    pub stop: &'static str,
}

/// What `describe` may say: counts, a time, one bool and allow-listed words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub accounts: usize,
    pub last_sync: Option<i64>,
    pub trouble: bool,
    /// `hostinger`, `other` or `none`, one per account.
    pub vouching: Vec<&'static str>,
    pub last_pump: Option<LastPump>,
    /// How many entries from mail the person has not been shown or acted on, from a count the worker completed
    /// for this run a few seconds ago ([`recent_unseen`]). `None` when unknown. `describe` never starts one.
    pub unseen: Option<usize>,
}

static STATS: Mutex<Option<Stats>> = Mutex::new(None);
/// Which run the cache belongs to. A call notes it when it begins and writes only while it is still
/// the same, so a sync that began before a stop writes nothing after it.
static RUN: AtomicU64 = AtomicU64::new(0);

/// The signals a pump took and could not acknowledge in its time, and the names that let a later adapter
/// acknowledge them. Held for one run: `forget()`, a sync that answers `Restarted` or `Off`, and the
/// switch going off all empty it, so a carry from an earlier run is never acknowledged into a later one.
struct Carry {
    run: u64,
    owed: Vec<String>,
    names: Names,
}

static CARRY: Mutex<Option<Carry>> = Mutex::new(None);
/// "This pump may still act." A pump notes it once, at admission, under the carry's lock; everything that
/// empties the carry ends it: `forget()` (which also ends the run), a sync that answers `Off` or
/// `Restarted`. A pump asks it before each `pending`, `take` and acknowledgement, and stops when it moved.
static PUMPS: AtomicU64 = AtomicU64::new(0);

fn carry_lock() -> std::sync::MutexGuard<'static, Option<Carry>> {
    CARRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a pump holds from its admission: its carry, the names, and the generation it may act in.
struct Admitted {
    owed: Vec<String>,
    names: Names,
    gen: u64,
}

/// Admit a pump into `run`: refused (None) when `run` is no longer the run, before it touches the carry. It
/// never replaces the carry of a newer run.
fn admit_pump(run: u64) -> Option<Admitted> {
    let mut c = carry_lock();
    if RUN.load(Ordering::SeqCst) != run {
        return None;
    }
    let gen = PUMPS.load(Ordering::SeqCst);
    match c.as_mut() {
        Some(k) if k.run == run => Some(Admitted { owed: std::mem::take(&mut k.owed), names: k.names.clone(), gen }),
        Some(k) if k.run > run => None,
        _ => {
            let names = Names::default();
            *c = Some(Carry { run, owed: Vec::new(), names: names.clone() });
            Some(Admitted { owed: Vec::new(), names, gen })
        }
    }
}

/// The one lock between a reset and a commit. A pump's commit runs under it, after checking the run and the
/// generation; a reset moves them first (they are atomic) and then passes through it. So after a reset has
/// returned, a commit either finished whole before it passed through, or finds the run gone and does not
/// happen. It is held for the check and the commit only: never across a call to the service and never across
/// a wait for another writer (the busy handler asks the run too, so a take that is waiting gives up within a
/// poll once the run has moved).
static COMMIT: Mutex<()> = Mutex::new(());

fn pass_through_commit() {
    drop(COMMIT.lock().unwrap_or_else(|e| e.into_inner()));
}

/// The run a pump belongs to, as the kernel asks about it.
struct Mine {
    run: u64,
    gen: u64,
}

impl yantrik_brain::ingest::CommitGate for Mine {
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool> {
        let _one = COMMIT.lock().unwrap_or_else(|e| e.into_inner());
        if !still(self.run, self.gen) {
            return Ok(false);
        }
        commit().map(|()| true)
    }
}

impl Run for Mine {
    fn still(&self) -> bool {
        still(self.run, self.gen)
    }
    fn watcher(&self) -> Box<dyn Fn() -> bool> {
        let (run, gen) = (self.run, self.gen);
        Box::new(move || still(run, gen))
    }
}

fn still(run: u64, gen: u64) -> bool {
    RUN.load(Ordering::SeqCst) == run && PUMPS.load(Ordering::SeqCst) == gen
}

fn put_carry(run: u64, gen: u64, owed: Vec<String>) {
    let mut c = carry_lock();
    if !still(run, gen) {
        return;
    }
    if let Some(k) = c.as_mut().filter(|k| k.run == run) {
        k.owed = owed;
    }
}

/// A reset inside the run: empty the carry and end the pumps in flight.
fn reset_pumps(run: u64) {
    if RUN.load(Ordering::SeqCst) == run {
        PUMPS.fetch_add(1, Ordering::SeqCst);
    }
    pass_through_commit();
    let mut c = carry_lock();
    if c.as_ref().is_some_and(|k| k.run == run) {
        *c = None;
    }
}

/// How many signals are carried (for tests and for nothing else: no identity leaves here).
pub fn carried() -> usize {
    carry_lock().as_ref().map_or(0, |k| k.owed.len())
}

/// The run now. The clock reads it under the lock it ends its own run with, so the clock's epoch and the
/// door's run end together (`forget()` is called under that lock), and hands it to every call it admits.
pub fn current_run() -> u64 {
    RUN.load(Ordering::SeqCst)
}

fn keep(run: u64, change: impl FnOnce(&mut Stats)) {
    let mut s = STATS.lock().unwrap_or_else(|e| e.into_inner());
    if RUN.load(Ordering::SeqCst) == run {
        change(s.get_or_insert_with(Stats::default));
    }
}

/// What the last calls cached. Makes no call.
pub fn stats() -> Stats {
    STATS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Forget the cache (the switch went off) and end the run: what a call that began before this
/// writes when it returns is dropped.
pub fn forget() {
    // The run and the pumps' generation move first (atomic), then the reset passes through the commit lock:
    // after this returns no commit of an earlier run is, or will be, written.
    let run = RUN.fetch_add(1, Ordering::SeqCst) + 1;
    PUMPS.fetch_add(1, Ordering::SeqCst);
    pass_through_commit();
    // What the judge held for the run that ended goes with it, and a late answer of that run writes nothing.
    crate::mail_judge::forgot(run);
    *STATS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *COUNTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *carry_lock() = None;
}

// ---- Off removes what the person never saw (#1863) ---------------------------------------------

/// The start of every namespace the mail adapter uses (`yantrik_kernel::mail::namespace`).
pub const MAIL_NAMESPACE: &str = "mail/";

/// Remove the mail entries the person never saw or acted on, with their evidence and receipts, and the
/// mail adapter's orphan receipts: one transaction on `conn`, which must be the companion worker's. The
/// number is what the transaction removed. Call it only after the service has confirmed Off and `forget()`
/// has ended the run; it takes no commit lock and calls nothing. Logs a count at most.
pub fn remove_unseen(conn: &Connection) -> Result<usize, ()> {
    // The judge's own rows (what was told, and the day's counts) go with what they were about.
    crate::mail_judge::clear(conn);
    yantrik_brain::ingest::remove_unseen(conn, MAIL_NAMESPACE).map_err(|e| tracing::warn!(kind = yantrik_kernel::store_kind(&e), "mail sense: the unseen notes were not removed"))
}

/// How a request reaches the companion worker at once, with no Think tick (the shell sets it: one command on
/// the queue the worker already reads). Without it the Think arm answers at its next turn.
type Waker = Box<dyn Fn() + Send + Sync>;
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

pub fn set_waker(f: Waker) {
    *WAKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

fn wake() {
    if let Some(f) = WAKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f();
    }
}

/// What a request to the worker is at.
enum Ask<T> {
    /// Waiting for the worker's turn.
    Waiting,
    /// The worker has it.
    Running,
    Done(T),
}

/// `(request id, what it carries, where it is)`.
type Slot<T> = Mutex<Option<(u64, u64, Ask<T>)>>;

static CLEAN: Slot<Result<usize, ()>> = Mutex::new(None);
static COUNT: Slot<Option<usize>> = Mutex::new(None);
static ASK_CV: std::sync::Condvar = std::sync::Condvar::new();
static ASKS: AtomicU64 = AtomicU64::new(0);

fn slot_lock<T>(m: &'static Slot<T>) -> std::sync::MutexGuard<'static, Option<(u64, u64, Ask<T>)>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Put a request carrying `payload` in `slot`, wake the worker, wait for its answer for `wait`, and no longer:
/// at the deadline the request is withdrawn, begun or not (an answer that comes later lands nowhere). `None`:
/// no answer in time. No lock of this file but the slot's own is held, and not while waiting.
fn ask<T: Copy>(slot: &'static Slot<T>, wait: Duration, payload: u64) -> Option<T> {
    let id = ASKS.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut g = slot_lock(slot);
        if g.is_some() {
            return None;
        }
        *g = Some((id, payload, Ask::Waiting));
    }
    wake();
    let mut g = slot_lock(slot);
    let deadline = Instant::now() + wait;
    loop {
        if let Some((_, _, Ask::Done(r))) = g.as_ref().filter(|(i, _, _)| *i == id) {
            let r = *r;
            *g = None;
            return Some(r);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if g.as_ref().is_some_and(|(i, _, _)| *i == id) {
                *g = None;
            }
            return None;
        }
        g = ASK_CV.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// The worker's turn for one slot: claim a waiting request, answer it with `work(payload)`.
fn serve<T>(slot: &'static Slot<T>, work: impl FnOnce(u64) -> T) -> bool {
    let (id, payload) = {
        let mut g = slot_lock(slot);
        match g.as_mut() {
            Some((id, payload, a @ Ask::Waiting)) => {
                *a = Ask::Running;
                (*id, *payload)
            }
            _ => return false,
        }
    };
    let r = work(payload);
    let mut g = slot_lock(slot);
    if let Some((i, _, a)) = g.as_mut() {
        if *i == id {
            *a = Ask::Done(r);
        }
    }
    ASK_CV.notify_all();
    true
}

/// Ask the companion's worker to run [`remove_unseen`] on its own connection for the Off of `generation`, and
/// wait for it, for `wait` and no longer: `Err` if it did not answer in time or the transaction failed (or the
/// worker's check refused it).
pub fn request_cleanup(generation: u64, wait: Duration) -> Result<usize, ()> {
    ask(&CLEAN, wait, generation).unwrap_or(Err(()))
}

/// The worker's turn: if a cleanup is asked for, `check` is given the generation the request carries and the
/// removal, and decides whether it may run (the shell checks, under its change lock, that the switch is off and
/// the intent is pending for that same generation); its answer is the reply. True if there was a request.
pub fn serve_cleanup(conn: &Connection, check: impl FnOnce(u64, &dyn Fn() -> Result<usize, ()>) -> Result<usize, ()>) -> bool {
    serve(&CLEAN, |generation| check(generation, &|| remove_unseen(conn)))
}

/// The last count that was completed: the run it was made in, when, and how many.
static COUNTED: Mutex<Option<(u64, Instant, usize)>> = Mutex::new(None);

/// Ask the worker to count the mail entries the person has not seen or acted on, for `wait` and no longer. For
/// whoever needs the number, off the UI thread: never `describe`. The result is kept (for [`recent_unseen`])
/// only if the run it was asked in is still the live one when it arrives; otherwise it is dropped.
pub fn count_unseen_now(wait: Duration) -> Option<usize> {
    let run = current_run();
    let n = ask(&COUNT, wait, 0)??;
    if current_run() != run {
        return None;
    }
    *COUNTED.lock().unwrap_or_else(|e| e.into_inner()) = Some((run, Instant::now(), n));
    Some(n)
}

/// The count of the live run, if one was completed within `max_age`. Makes no call and waits for nothing.
pub fn recent_unseen(max_age: Duration) -> Option<usize> {
    match *COUNTED.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((run, at, n)) if run == current_run() && at.elapsed() <= max_age => Some(n),
        _ => None,
    }
}

/// The worker's turn for a count asked for. True if there was a request.
pub fn serve_count(conn: &Connection) -> bool {
    serve(&COUNT, |_| yantrik_brain::ingest::count_unseen(conn).ok())
}

// ---- the line to the service ------------------------------------------------------------------

/// The adapter over the real service, or over a test's fake.
enum Door {
    Real(MailAdapter<yantrik_kernel::Bounded>),
    #[cfg(any(test, feature = "test-seams"))]
    Fake(MailAdapter<seam::Line>),
}

impl Door {
    fn open(timeout: Duration) -> Door {
        Door::open_with(timeout, Names::default())
    }

    fn open_with(timeout: Duration, names: Names) -> Door {
        #[cfg(any(test, feature = "test-seams"))]
        if let Some(f) = seam::current() {
            return Door::Fake(MailAdapter::with_names(seam::Line { service: f, timeout }, names));
        }
        Door::Real(MailAdapter::with_timeout_and_names(timeout, names))
    }

    fn adapter(&self) -> &dyn Adapter {
        match self {
            Door::Real(a) => a,
            #[cfg(any(test, feature = "test-seams"))]
            Door::Fake(a) => a,
        }
    }

    fn text(&self, identity: &str) -> yantrik_kernel::Result<yantrik_ipc_contracts::email::TextForJudge> {
        match self {
            Door::Real(a) => a.text_for_judge(identity),
            #[cfg(any(test, feature = "test-seams"))]
            Door::Fake(a) => a.text_for_judge(identity),
        }
    }

    fn set_enabled(&self, on: bool) -> yantrik_kernel::Result<bool> {
        match self {
            Door::Real(a) => a.set_enabled(on),
            #[cfg(any(test, feature = "test-seams"))]
            Door::Fake(a) => a.set_enabled(on),
        }
    }
}

/// A fake service for tests: every call of the adapter goes to it instead of the socket.
#[cfg(any(test, feature = "test-seams"))]
pub mod seam {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::Value;
    use yantrik_kernel::Rpc;

    /// `(method, params, the call's timeout)` → the service's answer or its error.
    pub type Service = Arc<dyn Fn(&str, Value, Duration) -> Result<Value, String> + Send + Sync>;

    static CURRENT: Mutex<Option<Service>> = Mutex::new(None);
    /// What starting the service does in a test.
    pub type Ensure = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
    static ENSURE: Mutex<Option<Ensure>> = Mutex::new(None);

    pub(super) fn ensure_hook() -> Option<Option<Ensure>> {
        // Some(None): a fake service with no start of its own; None: the real one.
        current().map(|_| ENSURE.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    pub fn set_ensure(f: Option<Ensure>) {
        *ENSURE.lock().unwrap_or_else(|e| e.into_inner()) = f;
    }

    pub(super) fn current() -> Option<Service> {
        CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Put a fake service in place of the real one, until [`remove`].
    pub fn install(service: Service) {
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(service);
    }

    pub fn remove() {
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        set_ensure(None);
    }

    pub struct Line {
        pub(super) service: Service,
        pub(super) timeout: Duration,
    }

    impl Rpc for Line {
        fn call(&self, method: &str, params: Value) -> yantrik_kernel::Result<Value> {
            (self.service)(method, params, self.timeout).map_err(yantrik_kernel::Error)
        }
    }
}

// ---- the calls --------------------------------------------------------------------------------

/// Bring the mail service up if it is not running. Called by the switch's two actions, by the settling
/// at start, and by the clock before a sync: never by the pump, which runs with the worker's
/// connection held and simply fails while the service is down (the next sync brings it up).
fn ensure() -> Result<(), ()> {
    #[cfg(any(test, feature = "test-seams"))]
    if let Some(hook) = seam::ensure_hook() {
        return match hook {
            Some(f) => f().map_err(|_| ()),
            None => Ok(()),
        };
    }
    yantrik_ipc_transport::service::ensure("email").map_err(|e| tracing::warn!(kind = yantrik_kernel::service_kind(&e), "mail sense: the service did not come up"))
}

/// `describe`, and only if it says the adapter is on, `sync`, with the 60 s timeout. No database.
/// The safe stats are cached for [`stats`]: those of the `describe` before the sync, and, after a sync
/// that read, those of a second `describe`, so `last_sync` and `trouble` are this sync's.
///
/// `run` is the run the clock admitted this call into ([`current_run`], read under the clock's lock); nothing
/// here reads it for itself. `go` is asked between the `describe` and the `sync`, and again before the
/// refresh: false, and nothing more is read.
pub fn sync_once(run: u64, go: &dyn Fn() -> bool) -> SyncOutcome {
    if ensure().is_err() {
        tracing::warn!("mail sense: the mail service is not running");
        keep(run, |s| s.trouble = true);
        return SyncOutcome::Failed;
    }
    sync_on(&Door::open(SYNC_TIMEOUT), run, go)
}

fn remember(run: u64, d: &yantrik_kernel::Described) {
    keep(run, |s| {
        s.accounts = d.accounts;
        s.last_sync = d.last_sync;
        s.trouble = d.trouble;
        s.vouching = d.vouching.iter().map(|v| v.word()).collect();
    });
}

fn sync_on(door: &Door, run: u64, go: &dyn Fn() -> bool) -> SyncOutcome {
    let a = door.adapter();
    let d = match a.describe() {
        Ok(d) => d,
        Err(e) => {
            // The text is the system's and could quote the person's mail: the log says of which kind, no more.
            tracing::warn!(kind = yantrik_kernel::service_kind(&e.0), "mail sense: the mail service could not be asked");
            keep(run, |s| s.trouble = true);
            return SyncOutcome::Failed;
        }
    };
    remember(run, &d);
    if !d.enabled {
        reset_pumps(run);
        return SyncOutcome::Off;
    }
    if !go() {
        return SyncOutcome::Skipped;
    }
    match a.sync() {
        Ok(s) => match s.state {
            SyncState::Read => {
                // What the sync changed: read it again, so the time and the trouble are this sync's.
                if go() {
                    match a.describe() {
                        Ok(after) => remember(run, &after),
                        // The sync read; what it found cannot be shown. Not well, then.
                        Err(_) => keep(run, |s| s.trouble = true),
                    }
                }
                SyncOutcome::Synced { more: s.more, new_signals: s.new_signals }
            }
            SyncState::Off => {
                reset_pumps(run);
                SyncOutcome::Off
            }
            SyncState::Restarted => {
                reset_pumps(run);
                SyncOutcome::Restarted
            }
        },
        Err(e) => {
            tracing::warn!(kind = yantrik_kernel::service_kind(&e.0), "mail sense: a sync failed");
            keep(run, |s| s.trouble = true);
            SyncOutcome::Failed
        }
    }
}

/// Take what the service already holds into the agenda: two batches, no `sync`, calls of 1 s, and
/// 2 s for the whole of it. Uses `conn` (the companion worker's) and opens none.
/// `run` is the run the clock admitted it into, as for [`sync_once`].
pub fn pump_once(run: u64, conn: &Connection, now: f64, switches: Switches) -> PumpOutcome {
    // Admitted into the door under the carry's lock, or refused before anything is touched or asked.
    let Some(Admitted { mut owed, names, gen }) = admit_pump(run) else {
        return PumpOutcome { stop: PumpStop::Reset, batches: 0, taken: 0, acked: 0, unreadable: 0 };
    };
    let door = Door::open_with(PUMP_CALL, names);
    let out = pump_on(&door, run, gen, conn, now, switches, &mut owed);
    put_carry(run, gen, owed);
    out
}

fn pump_on(door: &Door, run: u64, gen: u64, conn: &Connection, now: f64, switches: Switches, owed: &mut Vec<String>) -> PumpOutcome {
    let budget = Budget {
        batches: PUMP_BATCHES,
        sync_due: false,
        // The clock knows the switch is on, and a sync that says off stops everything: no call for it here.
        describe: false,
        deadline: Some(yantrik_kernel::Deadline { at: Instant::now() + PUMP_DEADLINE, call: PUMP_CALL }),
    };
    let r = pump_with(conn, now, switches, door.adapter(), budget, owed, &Mine { run, gen });
    let stop = match r.stop {
        Stop::Empty => PumpStop::Empty,
        Stop::Budget => PumpStop::Budget,
        Stop::Deadline => PumpStop::Deadline,
        Stop::Switches => PumpStop::Switches,
        Stop::Disabled => PumpStop::Disabled,
        Stop::Failed(_) => PumpStop::Failed,
        Stop::Cancelled => PumpStop::Reset,
    };
    // Counted here, where the worker's connection is, so `describe` makes no database call. Not read: absent.
    keep(run, |s| {
        s.last_pump = Some(LastPump { at: now as i64, taken: r.taken, acked: r.acked, unreadable: r.unreadable, stop: stop.word() });
        if stop == PumpStop::Failed {
            s.trouble = true;
        }
    });
    PumpOutcome { stop, batches: r.batches, taken: r.taken, acked: r.acked, unreadable: r.unreadable }
}

/// Is the service's index on? One `describe`. For the shell to settle its switch after a start.
pub fn is_enabled() -> Result<bool, ()> {
    ensure()?;
    Door::open(SYNC_TIMEOUT).adapter().describe().map(|d| d.enabled).map_err(|e| tracing::warn!(kind = yantrik_kernel::service_kind(&e.0), "mail sense: describe failed"))
}

/// The switch in the service. Answers what the service now holds. Off clears its index.
pub fn set_enabled(on: bool) -> Result<bool, ()> {
    ensure()?;
    Door::open(SYNC_TIMEOUT).set_enabled(on).map_err(|e| tracing::warn!(kind = yantrik_kernel::service_kind(&e.0), "mail sense: the switch was not set"))
}

/// How long the service may take to read one mail for the judge: it opens a connection to the mail server.
pub const TEXT_TIMEOUT: Duration = Duration::from_secs(30);

/// The text of one mail, by the brain's identity for it, for the judge's question alone. No database. It
/// starts nothing and changes nothing; the mail stays unread on the server. The service's own words are not
/// kept (they could quote the mail), and nothing here is logged: a failure is `Failed`, whatever it was.
pub fn text_for_judge(identity: &str) -> crate::mail_judge::Read {
    use crate::mail_judge::Read;
    use yantrik_ipc_contracts::email::TextForJudge;
    if ensure().is_err() {
        return Read::Failed;
    }
    match Door::open(TEXT_TIMEOUT).text(identity) {
        Ok(TextForJudge::Text { subject, body, cut }) => Read::Text { subject, body, cut },
        Ok(TextForJudge::Gone) => Read::Gone,
        Ok(TextForJudge::Disabled) => Read::Disabled,
        Err(_) => Read::Failed,
    }
}

// ---- the wake flag ----------------------------------------------------------------------------

/// "Ask the service what is pending." Set when the clock starts and after every sync that did not
/// fail, whatever the counts were: a crash between a take and its acknowledgement, a partial sync
/// and a reset retry count are found by asking, not by counting.
///
/// The pump takes the flag *before* it runs, so a sync that finishes while the pump runs sets it
/// again and is pumped at the next tick.
pub struct Wake {
    flag: AtomicBool,
    failed_pumps: AtomicU32,
}

impl Wake {
    pub const fn new() -> Wake {
        Wake { flag: AtomicBool::new(false), failed_pumps: AtomicU32::new(0) }
    }

    pub fn raise(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// Take the flag: true if it was set, and it is clear now.
    pub fn take(&self) -> bool {
        self.flag.swap(false, Ordering::SeqCst)
    }

    pub fn is_raised(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// A sync that did not fail raises the flag and lets failed pumps ask again.
    pub fn after_sync(&self, outcome: SyncOutcome) {
        if matches!(outcome, SyncOutcome::Synced { .. } | SyncOutcome::Restarted) {
            self.failed_pumps.store(0, Ordering::SeqCst);
            self.raise();
        }
    }

    /// A pump that stopped for its budget, its deadline or the switches, or failed, asks for
    /// another. One that stopped at `Empty` leaves the flag as it now is. Five failures in a row
    /// stop the asking until the next sync.
    pub fn after_pump(&self, outcome: &PumpOutcome) {
        match outcome.stop {
            PumpStop::Empty => self.failed_pumps.store(0, Ordering::SeqCst),
            PumpStop::Budget | PumpStop::Deadline => {
                self.failed_pumps.store(0, Ordering::SeqCst);
                self.raise();
            }
            PumpStop::Switches => self.raise(),
            // A reset: whatever caused it (a sync, a stop) says what comes next.
            PumpStop::Disabled | PumpStop::Reset => {}
            PumpStop::Failed => {
                if self.failed_pumps.fetch_add(1, Ordering::SeqCst) + 1 < MAX_FAILED_PUMPS {
                    self.raise();
                }
            }
        }
    }
}

impl Default for Wake {
    fn default() -> Self {
        Wake::new()
    }
}

#[cfg(test)]
mod tests;
