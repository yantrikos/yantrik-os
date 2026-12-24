//! A mail that matters shows up in "For you" (#1828, slice I2; design 4.3, 4.4, 4.9, 4.10).
//!
//! The judge itself is `yantrik_brain::judge` (the question, the distrust of its answer, the outcome). This
//! file joins it to real mail, in two halves that never mix, like [`crate::mail_sense`]:
//!
//! - [`turn`], on the companion's worker, right after the mail sense's pump. It has the database and makes no
//!   call. It writes the outcomes that are ready, settles what needs no reading, lists the mails to read, and
//!   says which cards to post ([`Told`]), within the day's limits, counted in the database.
//! - [`work`], on the mail sense's own clock thread, after a sync. It has no database. For each listed mail it
//!   asks [`Ports`] whether it may, reads the mail, asks a model, and keeps only the [`Judged`]. The subject,
//!   the body, the question and the raw answer are dropped inside `work_for`: never stored, never logged, never
//!   in an error or a panic message (nothing here derives `Debug` for them, and nothing formats them).
//!
//! Everything in memory belongs to one run ([`crate::mail_sense::current_run`]): when the switch goes off
//! ([`crate::mail_sense::forget`]) it is dropped, and a late answer of an older run writes nothing.
//!
//! **Nothing here starts a task, drafts, sends or changes a mail.** The outcomes are to say nothing and to
//! tell the person.

mod cards;
pub mod guard;
pub mod model;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_brain::judge::{self, Applied, Judged, MailText, Outcome, Waiting};

pub use cards::{card_id, card_key, clear, day_of, pressed, thread_of, Delivery, Pressed, Told, CAP_KNOWN, CAP_OTHER, DISMISS_HOLD_SECS, MAIL_CARD, MAIL_SUMMARY, RESEND_SECS};

/// How many mails are held to be read, and how many are read in one pass.
pub const HELD: usize = 20;
pub const PER_PASS: usize = 10;
/// How many passes a failing mail server is asked again before the mail is given up as unread.
pub const SERVER_PASSES: u8 = 5;
/// How many times a model is asked about one mail whose answer it could not make sense of: once, and once more.
pub const MODEL_TRIES: u8 = 2;
/// A model that fails or is missing leaves the mail waiting this long after it came; then it could not be judged.
pub const MODEL_WINDOW_SECS: f64 = 24.0 * 3600.0;
/// A pass ends after this, whatever is left.
pub const PASS: Duration = Duration::from_secs(60);

// ---- the door to what is outside ---------------------------------------------------------------------

/// What reading one mail came to. No `Debug`: the text of a mail must not end in a log line.
pub enum Read {
    Text { subject: String, body: String, cut: bool },
    /// Deleted or moved: the person dealt with it elsewhere.
    Gone,
    /// The adapter is off.
    Disabled,
    /// The mail server or the mail service failed.
    Failed,
}

/// What asking a model came to. No `Debug`.
pub enum Asked {
    Said(String),
    /// The model failed or did not answer in time.
    Failed,
    /// No model may read mail.
    NoModel,
}

/// What `work` asks of the shell. Each call is made on the clock thread.
pub trait Ports {
    /// The switch is on, Private mode is off, the session is not locked, and the run is the run.
    fn may(&self) -> bool;
    /// A model at home may read mail (see [`model::reader`]). Asked before any mail is read; with none, nothing
    /// is read and the mail stays unjudged.
    fn model(&self) -> bool;
    /// The pass that began at `started` has had its time ([`PASS`]).
    fn late(&self, started: Instant) -> bool {
        started.elapsed() >= PASS
    }
    /// The text of the mail named by the brain's identity for it.
    fn text(&self, identity: &str) -> Read;
    /// One question to the model, with no tools. The answer's words are dropped by the caller.
    fn ask(&self, question: &str) -> Asked;
}

// ---- what is held in memory --------------------------------------------------------------------------

/// What reading a mail gave, kept for the worker until it is written.
#[derive(Clone, Debug, PartialEq)]
enum Kept {
    Judged(Judged),
    Gone,
}

#[derive(Default)]
struct Inner {
    run: u64,
    /// The mails to read, oldest first, at most [`HELD`].
    list: Vec<Waiting>,
    /// What was read of some of them, by identity.
    kept: HashMap<String, Kept>,
    /// How often a mail's server failed, and its model.
    server: HashMap<String, u8>,
    /// How often a model could not make sense of its answer.
    model: HashMap<String, u8>,
    /// The mails a model failed to answer, or was missing for: they wait, and are tried again each pass.
    down: HashSet<String>,
    /// No model at home may read mail (what the last pass found).
    no_model: bool,
    /// When a card was last handed out, by id: it is handed out again if it is not posted.
    handed: HashMap<String, f64>,
    /// Reads that panicked in this run: counted, never described.
    panics: u32,
}

/// One run's memory. The shell has one ([`MEMORY`]); a test makes its own.
pub struct Memory(Mutex<Inner>);

impl Memory {
    pub fn new() -> Memory {
        Memory(Mutex::new(Inner::default()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Enter `run`: a newer run drops everything held and begins; an older one gets nothing.
    fn enter(&self, run: u64) -> Option<std::sync::MutexGuard<'_, Inner>> {
        let mut g = self.lock();
        if run < g.run {
            return None;
        }
        if run > g.run {
            *g = Inner { run, ..Inner::default() };
        }
        Some(g)
    }

    /// The run ended (the switch went off): drop everything, and no run before `new_run` may write.
    pub fn forget(&self, new_run: u64) {
        *self.lock() = Inner { run: new_run, ..Inner::default() };
    }

    /// How many reads panicked in this run. A number, nothing of the panic.
    pub fn panics(&self) -> u32 {
        self.lock().panics
    }

    /// How many mails are held, read or not: for tests and for nothing else (no identity leaves here).
    pub fn held(&self) -> (usize, usize) {
        let g = self.lock();
        (g.list.len(), g.kept.len())
    }
}

impl Default for Memory {
    fn default() -> Self {
        Memory::new()
    }
}

/// The shell's one memory.
pub static MEMORY: std::sync::LazyLock<Memory> = std::sync::LazyLock::new(Memory::new);

/// The run ended: [`crate::mail_sense::forget`] calls this with the new run.
pub(crate) fn forgot(new_run: u64) {
    MEMORY.forget(new_run);
}

// ---- the worker's half -------------------------------------------------------------------------------

/// The worker's turn, in the run now. See [`turn_for`].
pub fn turn(conn: &Connection, now: f64) -> Vec<Told> {
    turn_for(&MEMORY, crate::mail_sense::current_run(), conn, now)
}

/// Write what is ready, settle what needs no reading, fill the list, and say what to post.
///
/// `run` is the run the caller is in. Errors of the database end the turn quietly: what was not written is
/// read again at the next one.
pub fn turn_for(mem: &Memory, run: u64, conn: &Connection, now: f64) -> Vec<Told> {
    let Some(mut held) = mem.enter(run) else { return Vec::new() };
    let day = cards::Day::open(conn, now);
    // 1. What the worker of the clock read.
    let ready: Vec<(Waiting, Kept)> = {
        let list = std::mem::take(&mut held.list);
        let (ready, rest): (Vec<_>, Vec<_>) = list.into_iter().partition(|w| held.kept.contains_key(&w.identity));
        held.list = rest;
        ready.into_iter().filter_map(|w| held.kept.remove(&w.identity).map(|k| (w, k))).collect()
    };
    for (w, kept) in ready {
        let outcome = match &kept {
            Kept::Gone => Outcome::Nothing(judge::GONE),
            Kept::Judged(j) => judge::decide(&w.facts, None, j),
        };
        settle(conn, &w, &outcome, now, &day);
        held.server.remove(&w.identity);
        held.model.remove(&w.identity);
        held.down.remove(&w.identity);
    }
    // 2. What needs no reading, and then what is left to read: the newest of the people the person writes
    //    to first, then the rest.
    let waiting = judge::waiting_first(conn, now, HELD * 3).unwrap_or_default();
    let mut list = Vec::new();
    for w in waiting {
        if let Some(outcome) = judge::before_reading(&w.facts) {
            settle(conn, &w, &outcome, now, &day);
        } else if held.down.contains(&w.identity) && now - w.at as f64 > MODEL_WINDOW_SECS {
            // A day after it came, and no model has answered for it: it could not be judged, and it is said so.
            settle(conn, &w, &judge::decide(&w.facts, None, &Judged::Unavailable), now, &day);
            held.down.remove(&w.identity);
        } else if list.len() < HELD {
            list.push(w);
        }
    }
    let there: HashSet<&str> = list.iter().map(|w| w.identity.as_str()).collect();
    held.kept.retain(|id, _| there.contains(id.as_str()));
    held.server.retain(|id, _| there.contains(id.as_str()));
    held.model.retain(|id, _| there.contains(id.as_str()));
    held.down.retain(|id| there.contains(id.as_str()));
    // With no model at home to read them, what waits is counted, once a day, on the summary.
    let unread = (held.no_model && !list.is_empty()).then(|| judge::waiting(conn, now, 100_000).map_or(list.len(), |w| w.len()) as i64);
    held.list = list;
    let held = &mut *held;
    day.finish(conn, &mut held.handed, now, unread)
}

/// The service answered a post of `id`: it is posted (or will never be taken), and is not handed out again.
pub fn delivered(conn: &Connection, id: &str, how: Delivery) {
    delivered_for(&MEMORY, conn, id, how)
}

/// [`delivered`] for a memory of its own.
pub fn delivered_for(mem: &Memory, conn: &Connection, id: &str, how: Delivery) {
    mem.lock().handed.remove(id);
    cards::delivered(conn, id, how);
}

/// Write one outcome. A notice is written down for the person **before** the outcome is, and made real after it
/// (see [`cards`]): nothing judged to matter is lost between the two.
fn settle(conn: &Connection, w: &Waiting, outcome: &Outcome, now: f64, day: &cards::Day) {
    let reserved = match outcome {
        Outcome::Notice(n) => match day.reserve(conn, w, n) {
            Some(row) => Some(row),
            // It cannot be written down, so it is not written: judged again at the next turn.
            None => return,
        },
        Outcome::Nothing(_) => None,
    };
    match judge::apply(conn, w, outcome, now) {
        Ok(Applied::Done) => {
            if let Some(row) = reserved {
                day.made(conn, row);
            }
        }
        Ok(Applied::Late) => {
            if let Some(row) = reserved {
                day.unmade(conn, row);
            }
        }
        Err(e) => {
            if let Some(row) = reserved {
                day.unmade(conn, row);
            }
            tracing::debug!(error = %e, "mail judge: an outcome was not written");
        }
    }
}

// ---- the clock thread's half -------------------------------------------------------------------------

/// The clock's turn, in the run now, after a sync. See [`work_for`].
pub fn work(ports: &dyn Ports) {
    work_for(&MEMORY, crate::mail_sense::current_run(), ports)
}

/// What one mail's reading came to inside a pass.
enum Step {
    Done(Kept),
    /// Again at the next pass.
    Later,
    /// The model failed or is missing: the mail waits, and the pass ends (the next mail would fail the same).
    Down,
    /// Stop the pass and keep nothing of it.
    Stop,
    /// Stop the pass, and no model at home may read: nothing of it is kept.
    NoModel,
}

/// What a pass found out, until the run's memory takes it.
#[derive(Default)]
struct Found {
    done: Vec<(String, Kept)>,
    server_failed: Vec<String>,
    unusable: Vec<String>,
    down: Vec<String>,
    panics: u32,
    no_model: Option<bool>,
}

/// Read up to [`PER_PASS`] of the listed mails and keep what was judged for the worker, for at most [`PASS`].
///
/// No database. Each mail goes `may`, `text`, `may`, `ask`, `may`; what was read is dropped at the end of its
/// own step. With no model at home nothing is read, and the mails stay as they are. A mail whose read panics
/// ([`guard`]) is counted and marked as could not be judged, and the pass goes on. A pass that is stopped
/// (`may` false, the adapter off) keeps nothing of itself.
pub fn work_for(mem: &Memory, run: u64, ports: &dyn Ports) {
    guard::install();
    let started = Instant::now();
    let todo: Vec<String> = match mem.enter(run) {
        Some(g) => g.list.iter().filter(|w| !g.kept.contains_key(&w.identity)).take(PER_PASS).map(|w| w.identity.clone()).collect(),
        None => return,
    };
    if todo.is_empty() {
        return;
    }
    let mut found = Found::default();
    if !ports.model() {
        // No model at home may read mail: the mails stay unjudged, so that they are judged when one is there.
        found.no_model = Some(true);
        return end_pass(mem, run, found);
    }
    found.no_model = Some(false);
    for identity in todo {
        if ports.late(started) {
            break;
        }
        if !ports.may() {
            return;
        }
        let (mut server_failed, mut unusable) = (Vec::new(), Vec::new());
        let step = match guard::guarded(|| read_one(ports, &identity, &mut server_failed, &mut unusable)) {
            Some(step) => step,
            None => {
                found.panics += 1;
                Step::Done(Kept::Judged(Judged::Unavailable))
            }
        };
        found.server_failed.extend(server_failed);
        found.unusable.extend(unusable);
        match step {
            Step::Done(k) => found.done.push((identity, k)),
            Step::Later => {}
            Step::Down => {
                found.down.push(identity);
                break;
            }
            Step::Stop => return,
            Step::NoModel => {
                found.no_model = Some(true);
                break;
            }
        }
    }
    end_pass(mem, run, found);
}

/// What the pass found goes into the run's memory, unless the run ended while it read.
fn end_pass(mem: &Memory, run: u64, found: Found) {
    let Some(mut held) = mem.enter(run) else { return };
    if held.run != run {
        return;
    }
    if let Some(none) = found.no_model {
        held.no_model = none;
    }
    held.panics += found.panics;
    for id in found.server_failed {
        let n = held.server.entry(id.clone()).or_insert(0);
        *n += 1;
        if *n >= SERVER_PASSES {
            held.kept.insert(id, Kept::Judged(Judged::Unavailable));
        }
    }
    for id in found.unusable {
        let n = held.model.entry(id.clone()).or_insert(0);
        *n += 1;
        if *n >= MODEL_TRIES {
            held.kept.insert(id, Kept::Judged(Judged::Unavailable));
        }
    }
    for id in found.down {
        // Waiting, not judged: tried again each pass until it is a day since it came.
        if held.list.iter().any(|w| w.identity == id) {
            held.down.insert(id);
        }
    }
    for (id, k) in found.done {
        // Only a mail still listed: the turn may have settled it while the pass read it.
        if held.list.iter().any(|w| w.identity == id) {
            held.kept.insert(id, k);
        }
    }
}

fn read_one(ports: &dyn Ports, identity: &str, server_failed: &mut Vec<String>, unusable: &mut Vec<String>) -> Step {
    let (subject, body, cut) = match ports.text(identity) {
        Read::Text { subject, body, cut } => (subject, body, cut),
        Read::Gone => return Step::Done(Kept::Gone),
        Read::Disabled => return Step::Stop,
        Read::Failed => {
            server_failed.push(identity.to_string());
            return Step::Later;
        }
    };
    if !ports.may() {
        return Step::Stop;
    }
    let mail = MailText { subject: &subject, body: &body, cut };
    let question = judge::question(&mail);
    let asked = ports.ask(&question);
    drop(question);
    if !ports.may() {
        return Step::Stop;
    }
    match asked {
        Asked::NoModel => Step::NoModel,
        Asked::Failed => Step::Down,
        Asked::Said(said) => match judge::read(&said, &mail) {
            Judged::Unavailable => {
                unusable.push(identity.to_string());
                Step::Later
            }
            answer => Step::Done(Kept::Judged(answer)),
        },
    }
}

#[cfg(test)]
mod tests;
