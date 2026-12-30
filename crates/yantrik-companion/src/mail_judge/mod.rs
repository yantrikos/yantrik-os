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

pub mod guard;
pub mod model;
pub mod sync;
pub mod wanted;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_brain::judge::{self, Judged, MailText, Outcome, Waiting};

pub use sync::{Courier, Owed};
pub use wanted::{card_key, day_of, plan, thread_of, wanted, Ask, Card, Counts, More, Wanted, CAP_KNOWN, CAP_OTHER, MAIL_CARD, MAIL_SUMMARY, MAX_CARDS};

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
    /// The listed mails a pass has tried in this run, whatever came of it: the next try is after the next sync.
    tried: HashSet<String>,
    /// No model at home may read mail (what the last pass found).
    no_model: bool,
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

    /// No model at home may read mail, and mails wait for one: what the summary says, and what a press on it is
    /// worked out with.
    pub fn no_model(&self) -> bool {
        let g = self.lock();
        g.no_model && !g.list.is_empty()
    }

    /// A mail is listed that no pass has tried yet: it should be read now, and not after the next sync.
    pub fn fresh(&self) -> bool {
        let g = self.lock();
        g.list.iter().any(|w| !g.tried.contains(&w.identity) && !g.kept.contains_key(&w.identity))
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

/// The worker's turn, in the run now, for the switch's `generation`, with the cards the service says the person
/// swept away. See [`turn_for`].
pub fn turn(conn: &Connection, now: f64, generation: u64, swept: &[String]) -> Option<Wanted> {
    turn_for(&MEMORY, crate::mail_sense::current_run(), generation, conn, now, swept)
}

/// Write what is ready, settle what needs no reading, fill the list, and say what should show now ([`wanted`]).
///
/// `run` is the run the caller is in (this process's); `generation` is the switch's own, from its state file, so
/// that ids stay the same across a restart. An older run gets `None`, and so does **any error of the database**:
/// nothing is sent and nothing is confirmed, and what was not written is read again at the next turn. What is told is not remembered here: it is worked out
/// anew from the agenda each turn, so there is nothing for this turn to lose.
pub fn turn_for(mem: &Memory, run: u64, generation: u64, conn: &Connection, now: f64, swept: &[String]) -> Option<Wanted> {
    let mut held = mem.enter(run)?;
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
        settle(conn, &w, &outcome, now);
        held.server.remove(&w.identity);
        held.model.remove(&w.identity);
        held.down.remove(&w.identity);
    }
    // 2. What needs no reading, and then what is left to read: the newest of the people the person writes
    //    to first, then the rest.
    let waiting = match judge::waiting_first(conn, now, HELD * 3) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!(kind = yantrik_kernel::store_kind(&e), "mail judge: the waiting mails could not be read");
            return None;
        }
    };
    let mut list = Vec::new();
    for w in waiting {
        if let Some(outcome) = judge::before_reading(&w.facts) {
            settle(conn, &w, &outcome, now);
        } else if held.down.contains(&w.identity) && now - w.at as f64 > MODEL_WINDOW_SECS {
            // A day after it came, and no model has answered for it: it could not be judged, and it is said so.
            settle(conn, &w, &judge::decide(&w.facts, None, &Judged::Unavailable), now);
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
    held.tried.retain(|id| there.contains(id.as_str()));
    // With no model at home to read them, what waits is counted on the summary.
    let no_model = held.no_model && !list.is_empty();
    held.list = list;
    drop(held);
    match wanted(conn, now, &Ask { generation, no_model, swept }) {
        Ok(w) => Some(w),
        Err(e) => {
            tracing::warn!(kind = yantrik_kernel::store_kind(&e), "mail judge: what is wanted could not be read");
            None
        }
    }
}

/// Write one outcome, with what it said, in one transaction (`judge::apply`). A write that fails is read again at
/// the next turn.
fn settle(conn: &Connection, w: &Waiting, outcome: &Outcome, now: f64) {
    if let Err(e) = judge::apply(conn, w, outcome, now) {
        tracing::warn!(kind = yantrik_kernel::store_kind(&e), "mail judge: an outcome was not written");
    }
}

/// The Off switch took what the person never saw: what the judge said of the mails goes with them.
pub fn clear(conn: &Connection) {
    judge::told::clear(conn);
}

/// What the person did with a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// "Open Email": the person has it in hand now.
    Opened,
    /// "Not now": these mails are dealt with, and a new mail in the thread waits three days and is counted meanwhile.
    NotNow,
}

/// How long "Not now" keeps an entry out of the ranking: three days.
pub const DISMISS_HOLD_SECS: f64 = 3.0 * 86_400.0;

/// Write a press to the entry its card is for: `Opened` closes it as done, `NotNow` counts as waved away and
/// puts it out of the ranking for [`DISMISS_HOLD_SECS`] (`store::done`, `store::dismiss`, as `prepare_moment` does
/// for its own), and the mails it stood for are dealt with. `thread` is the card's key ([`card_key`]). True if an
/// entry of a mail took it. Only a mail's entry is ever touched, and an entry that is closed already takes
/// nothing.
pub fn pressed(conn: &Connection, thread: &str, how: Pressed, now: f64) -> bool {
    use yantrik_brain::agenda::store;
    let Ok(mut st) = conn.prepare("SELECT id, source_id FROM agenda WHERE source = 'mail' AND is_open = 1") else { return false };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else { return false };
    let Some((id, source_id)) = rows.flatten().find(|(_, s)| card_key(s) == thread) else { return false };
    let wrote = match how {
        Pressed::Opened => store::done(conn, id, now),
        Pressed::NotNow => store::dismiss(conn, id, DISMISS_HOLD_SECS, now),
    };
    let wrote = wrote.unwrap_or(false);
    if wrote {
        judge::told::deal(conn, &source_id);
    }
    wrote
}

/// The person pressed the button of the summary of `rev`: the mails it counted are dealt with. Worked out from the
/// agenda as it stands now, with the same generation and the same swept cards the shell asked with; a summary that
/// is no longer the one pressed (it changed meanwhile) settles nothing. True if some mails were settled.
pub fn pressed_summary(conn: &Connection, rev: &str, now: f64, ask: &Ask) -> bool {
    let Ok(w) = wanted(conn, now, ask) else { return false };
    let Some(more) = w.more.filter(|m| m.rev == rev) else { return false };
    judge::told::deal_identities(conn, &more.members);
    !more.members.is_empty()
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
    /// The model failed or is missing: the mail waits, and is tried again at the next pass.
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
    tried: Vec<String>,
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
        Some(g) => {
            // Mails a model failed to answer last time go behind the ones not yet tried, so that nobody starves.
            let mut todo: Vec<&Waiting> = g.list.iter().filter(|w| !g.kept.contains_key(&w.identity)).collect();
            todo.sort_by_key(|w| g.down.contains(&w.identity));
            todo.into_iter().take(PER_PASS).map(|w| w.identity.clone()).collect()
        }
        None => return,
    };
    if todo.is_empty() {
        return;
    }
    let mut found = Found::default();
    if !ports.model() {
        // No model at home may read mail: the mails stay unjudged, so that they are judged when one is there.
        found.no_model = Some(true);
        found.tried = todo;
        return end_pass(mem, run, found);
    }
    found.no_model = Some(false);
    for identity in todo.iter().cloned() {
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
        found.tried.push(identity.clone());
        match step {
            Step::Done(k) => found.done.push((identity, k)),
            Step::Later => {}
            // Every mail of the pass is tried and counted: a model that keeps failing starves nobody.
            Step::Down => found.down.push(identity),
            Step::Stop => return,
            Step::NoModel => {
                found.no_model = Some(true);
                found.tried = todo.clone();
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
    held.tried.extend(found.tried);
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
