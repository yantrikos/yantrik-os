//! The shell's rules for Resident, apart from any window: who is given the day, when it is listed, and how the
//! shell's own records become the day's records (`yantrik_river::record`). The shell calls these; it decides nothing
//! else about the day.

use std::path::Path;
use std::sync::Mutex;

use yantrik_river::record::{EventRec, Guard, MadeRec, Origin, PromiseRec, Records, Source, Span};

/// Whether `app` (an id, a program, or a path to one) is Resident.
pub fn is_resident(app: &str) -> bool {
    let name = app.trim().rsplit('/').next().unwrap_or("").to_lowercase().replace('_', "-");
    name == "resident" || name == "yantrik-resident"
}

/// Whether Resident is listed (launcher, Lens, "open resident"): only when the switch is on. Every other app is.
pub fn listed(app: &str, switch_on: bool) -> bool {
    !is_resident(app) || switch_on
}

/// Where the installed Resident is. The pipe goes to this program and to no other, whatever a desktop entry's `Exec=`
/// says and whatever its id is called.
pub const INSTALLED: &str = "/opt/yantrik/bin/yantrik-resident";

/// Whether a launch is refused outright: Resident, with its switch off, is not started by any road, under any id or
/// spelling. `program_is_resident` is true when the program that would run (resolved) is the installed Resident.
pub fn refusal(app: &str, bin: &str, program_is_resident: bool, switch_on: bool) -> Option<&'static str> {
    (!switch_on && (is_resident(app) || is_resident(bin) || program_is_resident)).then_some("Resident is off in Settings.")
}

/// Why a launch is not given the day, or `None` when it is: the program that will run (as resolved, not as `Exec=`
/// spells it) is the installed Resident, the switch is on, and it is the person who asked. Anything else starts with no
/// pipe, and the shell says so with this sentence.
pub fn no_pipe_because(resolved: &Path, installed: &Path, switch_on: bool, by_person: bool) -> Option<&'static str> {
    if !switch_on {
        return Some("Resident is off in Settings");
    }
    if !installed.is_absolute() || resolved != installed {
        return Some("the program is not the installed Resident");
    }
    if !by_person {
        return Some("it was not the person who asked");
    }
    None
}

/// Whether a launch is given a pipe with the day in it: see [`no_pipe_because`].
pub fn gets_the_day(resolved: &Path, installed: &Path, switch_on: bool, by_person: bool) -> bool {
    no_pipe_because(resolved, installed, switch_on, by_person).is_none()
}

/// What is started: for a launch that is given the day, the program as resolved (`day_program`) and no arguments, whatever a
/// desktop entry's `Exec=` line says; for any other launch, the path and arguments it had.
pub fn start_for<'a>(day_program: Option<std::path::PathBuf>, path: std::path::PathBuf, args: &'a [&'a str]) -> (std::path::PathBuf, &'a [&'a str]) {
    match day_program {
        Some(resolved) => (resolved, &[]),
        None => (path, args),
    }
}

/// The pids of the Residents the shell started and still has (two starts at once are two), so that switching it off ends
/// those and no other. Cleared by the one who reaps each, so a number that has been given to another process is never
/// signalled.
#[derive(Default)]
pub struct Slot(Mutex<Vec<u32>>);

impl Slot {
    pub const fn new() -> Slot {
        Slot(Mutex::new(Vec::new()))
    }
    fn held(&self) -> std::sync::MutexGuard<'_, Vec<u32>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set(&self, pid: u32) {
        let mut held = self.held();
        if pid != 0 && !held.contains(&pid) {
            held.push(pid);
        }
    }
    /// `pid` exited: forget it, and only it.
    pub fn clear(&self, pid: u32) {
        self.held().retain(|p| *p != pid);
    }
    /// Every pid to end, once.
    pub fn take(&self) -> Vec<u32> {
        std::mem::take(&mut *self.held())
    }
}

/// What a read of a ledger (the receipts) found: the checked read says a file that cannot be trusted is not the same
/// as one that was never written.
pub enum Ledger<R> {
    Read(Vec<R>),
    Absent,
    Unreadable,
}

/// What was made today, from a checked read of the receipts. A ledger never written is nothing made; one that cannot
/// be read is said, never read as empty.
pub fn made_source<R>(ledger: Ledger<R>, rec: impl Fn(&R) -> Option<MadeRec>) -> Source<MadeRec> {
    match ledger {
        Ledger::Read(all) => Source::Read(all.iter().filter_map(rec).collect()),
        Ledger::Absent => Source::Read(vec![]),
        Ledger::Unreadable => Source::Unreadable,
    }
}

/// Locked beats Private beats Open.
pub fn guard(private: bool, locked: bool) -> Guard {
    if locked {
        Guard::Locked
    } else if private {
        Guard::Private
    } else {
        Guard::Open
    }
}

/// The guard with the switch in it: Resident switched off is the lock to everything that reads, writes or opens: nothing is read
/// for it, written to it, or opened for it.
pub fn guard_for(on: bool, private: bool, locked: bool) -> Guard {
    if on { guard(private, locked) } else { Guard::Locked }
}

/// What the shell does for a knot when the app asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// The Calendar app.
    Calendar,
    /// The Notes app: a promise is read from a note.
    Notes,
}

pub fn opens(origin: Origin) -> Option<Opens> {
    match origin {
        Origin::Event(_) => Some(Opens::Calendar),
        Origin::Promise(_) => Some(Opens::Notes),
        // No receipts screen exists yet, and no mail source is wired: nothing real to open.
        Origin::Made(_) | Origin::Mail(_) => None,
    }
}

pub fn openable(origin: Origin) -> bool {
    opens(origin).is_some()
}

/// `(minutes from midnight)` of an ISO timestamp on `today` (`YYYY-MM-DD`); `Err` for another day.
fn minute_on(iso: &str, today: &str) -> Option<Result<f32, std::cmp::Ordering>> {
    let (date, time) = iso.split_once('T')?;
    let mut t = time.split(':');
    let (h, m): (u32, u32) = (t.next()?.parse().ok()?, t.next()?.get(..2)?.parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    Some(if date == today { Ok((h * 60 + m) as f32) } else { Err(date.cmp(today)) })
}

/// The date part of an ISO timestamp or a bare date.
fn date_of(iso: &str) -> Option<&str> {
    let d = iso.get(..10)?;
    (d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-').then_some(d)
}

/// What a calendar event is to today.
#[derive(Debug, PartialEq)]
pub enum EventRead {
    /// It touches today.
    Rec(EventRec),
    /// It has nothing to do with today.
    NotToday,
    /// Its time cannot be read: it is counted and said (`Records::unread_events`).
    Unreadable,
}

/// A calendar event as a record of today, or `None` when it has nothing to do with today or cannot be read; see
/// [`event_read`] for which.
pub fn event_rec(title: &str, start: &str, end: &str, all_day: bool, today: &str) -> Option<EventRec> {
    match event_read(title, start, end, all_day, today) {
        EventRead::Rec(rec) => Some(rec),
        EventRead::NotToday | EventRead::Unreadable => None,
    }
}

/// A calendar event as a record of today. An all-day event that covers today, and a timed one that began before today and
/// is still going, are records (a band and a line); the ones that ended before today or begin after it are not today's; one
/// whose time cannot be read is said so, and is not dropped without a word.
pub fn event_read(title: &str, start: &str, end: &str, all_day: bool, today: &str) -> EventRead {
    if all_day {
        // From the start's day to the end's, both included; an end that is exactly a later midnight is the day before
        // it (the way a calendar writes "until the next day").
        let Some(first) = date_of(start) else { return EventRead::Unreadable };
        let last = date_of(end).unwrap_or(first);
        let exclusive = last > first && end.get(10..).is_some_and(|t| t.starts_with("T00:00"));
        let covers = first <= today && if exclusive { today < last } else { today <= last };
        return if covers { EventRead::Rec(EventRec::all_day(title)) } else { EventRead::NotToday };
    }
    let Some(from) = minute_on(start, today) else { return EventRead::Unreadable };
    match from {
        Ok(from) => {
            let to = match minute_on(end, today) {
                Some(Ok(m)) => m,
                Some(Err(_)) => 1439.0,
                None => from,
            };
            EventRead::Rec(EventRec::timed(title, from, to.max(from)))
        }
        Err(std::cmp::Ordering::Less) => match minute_on(end, today) {
            Some(Ok(m)) => EventRead::Rec(EventRec::carried(title, m)),
            Some(Err(std::cmp::Ordering::Greater)) => EventRead::Rec(EventRec::carried(title, 1439.0)),
            Some(Err(_)) => EventRead::NotToday,
            None => EventRead::Unreadable,
        },
        Err(_) => EventRead::NotToday,
    }
}

/// An open promise with a due time in `[midnight, midnight + one day)` (unix seconds). One the agenda only `inferred`
/// from a note is left out, as `told.rs` leaves it out: nothing the person has not confirmed is drawn or said.
pub fn promise_rec(title: &str, due_unix: f64, midnight: f64, inferred: bool) -> Option<PromiseRec> {
    if inferred {
        return None;
    }
    let into = due_unix - midnight;
    (0.0..86_400.0).contains(&into).then(|| PromiseRec { text: title.to_string(), due: (into / 60.0) as f32, done: false })
}

/// A receipt done today, said as a sentence (`said::say`): what was done, and who did it when a mind did.
pub fn made_rec(act: &crate::said::Act, unix: u64, midnight: u64) -> Option<MadeRec> {
    let into = unix.checked_sub(midnight)?;
    if into >= 86_400 {
        return None;
    }
    let said = crate::said::say(act);
    Some(MadeRec { what: said.what, at: (into / 60) as f32, group: said.group, many: said.many, changes: said.changes, label: act.label.trim().to_string(), id: act.id.trim().to_string() })
}

/// One calendar event as the greeting reads it: `key` is whatever the caller matches its cards by.
pub struct GreetEvent<'a> {
    pub key: &'a str,
    pub title: &'a str,
    pub start: &'a str,
    pub end: &'a str,
    pub all_day: bool,
}

/// What the desktop's one line says about the day's events at a minute: the river's own sentence (`Built::says_at`, the
/// one rule), and which events are over.
pub struct Greeting {
    /// What the river says at `minute`: "Stand-up is on until 10:30.", then the next thing. Empty when it has nothing to
    /// say of the calendar alone (the greeting has read no promises or receipts, so it never says "Nothing more today.").
    pub says: String,
    /// The `key` of every timed event that has ended by `minute`.
    pub over: Vec<String>,
    /// The `key` of every timed event that is on at `minute`.
    pub on: Vec<String>,
}

pub fn greeting(events: &[GreetEvent], today: &str, minute: f32) -> Greeting {
    let mut recs = Vec::new();
    let mut unread = 0;
    let mut over = Vec::new();
    let mut on = Vec::new();
    for e in events {
        match event_read(e.title, e.start, e.end, e.all_day, today) {
            EventRead::Rec(rec) => {
                let ended = match rec.span {
                    Span::Timed => rec.start <= minute && minute >= rec.end.max(rec.start + 1.0) && rec.end < 1439.0,
                    Span::Carried => minute >= rec.end && rec.end < 1439.0,
                    Span::AllDay => false,
                };
                if ended {
                    over.push(e.key.to_string());
                } else if rec.span != Span::AllDay && rec.start <= minute {
                    on.push(e.key.to_string());
                }
                recs.push(rec);
            }
            EventRead::NotToday => {}
            EventRead::Unreadable => unread += 1,
        }
    }
    let built = yantrik_river::record::build(&Records { events: Source::Read(recs), unread_events: unread, promises: Source::Read(vec![]), mail: Source::Read(vec![]), made: Source::Read(vec![]) }, minute, Guard::Open);
    let says = built.says_at(minute);
    // Without the promises and receipts it cannot say that nothing else is left.
    let says = if says.starts_with("Nothing") { String::new() } else { says };
    Greeting { says, over, on }
}
