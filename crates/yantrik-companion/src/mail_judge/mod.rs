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
pub mod model;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use rusqlite::Connection;
use yantrik_brain::judge::{self, Applied, Judged, MailText, Outcome, Waiting};

pub use cards::{card_key, day_of, Told, CAP_KNOWN, CAP_OTHER};

/// How many mails are held to be read, and how many are read in one pass.
pub const HELD: usize = 20;
pub const PER_PASS: usize = 10;
/// How many passes a failing mail server is asked again before the mail is given up as unread.
pub const SERVER_PASSES: u8 = 5;
/// How many times a model is asked about one mail: once, and once more.
pub const MODEL_TRIES: u8 = 2;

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
    /// A model at home may read mail (see [`model::reader`]). Asked before any mail is read.
    fn model(&self) -> bool;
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
    model: HashMap<String, u8>,
}

/// One run's memory. The shell has one ([`MEMORY`]); a test makes its own.
pub struct Memory(Mutex<Inner>);

impl Memory {
    pub const fn new() -> Memory {
        Memory(Mutex::new(Inner { run: 0, list: Vec::new(), kept: HashMap::new(), server: HashMap::new(), model: HashMap::new() }))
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
pub static MEMORY: Memory = Memory::new();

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
    let mut told = cards::Day::open(conn, now);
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
        settle(conn, &w, &outcome, now, &mut told);
        held.server.remove(&w.identity);
        held.model.remove(&w.identity);
    }
    // 2. What needs no reading, and then what is left to read.
    let waiting = judge::waiting(conn, now, HELD * 3).unwrap_or_default();
    let mut list = Vec::new();
    for w in waiting {
        if let Some(outcome) = judge::before_reading(&w.facts) {
            settle(conn, &w, &outcome, now, &mut told);
        } else if list.len() < HELD {
            list.push(w);
        }
    }
    let there: HashSet<&str> = list.iter().map(|w| w.identity.as_str()).collect();
    held.kept.retain(|id, _| there.contains(id.as_str()));
    held.server.retain(|id, _| there.contains(id.as_str()));
    held.model.retain(|id, _| there.contains(id.as_str()));
    held.list = list;
    told.finish(conn)
}

/// Write one outcome, and count a notice against the day's limits.
fn settle(conn: &Connection, w: &Waiting, outcome: &Outcome, now: f64, told: &mut cards::Day) {
    match judge::apply(conn, w, outcome, now) {
        Ok(Applied::Done) => {
            if let Outcome::Notice(n) = outcome {
                told.notice(conn, w, n);
            }
        }
        Ok(Applied::Late) => {}
        Err(e) => tracing::debug!(error = %e, "mail judge: an outcome was not written"),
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
    /// Stop the pass and keep nothing of it.
    Stop,
}

/// Read up to [`PER_PASS`] of the listed mails and keep what was judged for the worker.
///
/// No database. Each mail goes `may`, `text`, `may`, `ask`, `may`; what was read is dropped at the end of its
/// own step (with no model allowed, nothing is read: `may`, then "not read"). A pass that is stopped (`may` false, the adapter off) keeps nothing of itself.
pub fn work_for(mem: &Memory, run: u64, ports: &dyn Ports) {
    let todo: Vec<String> = match mem.enter(run) {
        Some(g) => g.list.iter().filter(|w| !g.kept.contains_key(&w.identity)).take(PER_PASS).map(|w| w.identity.clone()).collect(),
        None => return,
    };
    if todo.is_empty() {
        return;
    }
    // No model may read: nothing is read, and each mail is "not read" at once.
    let model = ports.model();
    let mut done: Vec<(String, Kept)> = Vec::new();
    let (mut server_failed, mut model_failed) = (Vec::new(), Vec::new());
    for identity in todo {
        if !ports.may() {
            return;
        }
        let step = if model { read_one(ports, &identity, &mut server_failed, &mut model_failed) } else { Step::Done(Kept::Judged(Judged::Unavailable)) };
        match step {
            Step::Done(k) => done.push((identity, k)),
            Step::Later => {}
            Step::Stop => return,
        }
    }
    let Some(mut held) = mem.enter(run) else { return };
    if held.run != run {
        return;
    }
    for id in server_failed {
        let n = held.server.entry(id.clone()).or_insert(0);
        *n += 1;
        if *n >= SERVER_PASSES {
            held.kept.insert(id, Kept::Judged(Judged::Unavailable));
        }
    }
    for id in model_failed {
        let n = held.model.entry(id.clone()).or_insert(0);
        *n += 1;
        if *n >= MODEL_TRIES {
            held.kept.insert(id, Kept::Judged(Judged::Unavailable));
        }
    }
    for (id, k) in done {
        // Only a mail still listed: the turn may have settled it while the pass read it.
        if held.list.iter().any(|w| w.identity == id) {
            held.kept.insert(id, k);
        }
    }
}

fn read_one(ports: &dyn Ports, identity: &str, server_failed: &mut Vec<String>, model_failed: &mut Vec<String>) -> Step {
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
        Asked::NoModel => Step::Done(Kept::Judged(Judged::Unavailable)),
        Asked::Failed => {
            model_failed.push(identity.to_string());
            Step::Later
        }
        Asked::Said(said) => match judge::read(&said, &mail) {
            Judged::Unavailable => {
                model_failed.push(identity.to_string());
                Step::Later
            }
            answer => Step::Done(Kept::Judged(answer)),
        },
    }
}

#[cfg(test)]
mod tests;
