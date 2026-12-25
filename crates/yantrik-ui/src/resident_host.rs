//! Resident's host (#1946): the shell starts the app from the person's own press, with its standard input a pipe,
//! and writes the day into it; the app writes one line back to ask for the real thing behind a knot, and the
//! shell answers it or ignores it. Nothing here decides anything: who is given the day, what a knot opens, what
//! is written and how often are `yantrik_resident_wire` (tested there); this file only reads the shell's own
//! records and does the writing.
//!
//! Not compiled in the environment that wrote it (crates/yantrik-ui does not build there): see the PR.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use serde_json::Value;
use yantrik_resident_wire::host::Host;
use yantrik_resident_wire::shell::{self, Ledger, Opens, Slot};
use yantrik_river::record::{build, Built, Guard, Records, Source};

/// How often the shell looks. What it writes, and how often, is the host's rule (a changed day, every 30 s at most).
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// The running Residents the shell started, if any: so switching it off can end them. Cleared by the reaper when the child
/// exits (`exited`), so the number is never one that has been given to another process.
static RUNNING: Slot = Slot::new();

/// Whether `path`, the program a launch resolved to, is the installed Resident (the resolved path, not the text of an
/// `Exec=` line, and not the id it was started under).
fn is_installed_resident(path: &Path) -> bool {
    match (std::fs::canonicalize(path), std::fs::canonicalize(shell::INSTALLED)) {
        (Ok(program), Ok(installed)) => program == installed,
        _ => false,
    }
}

/// A launch that is refused outright: Resident with its switch off, by any id or spelling or program.
pub fn refuses(app_id: &str, bin: &str, path: &Path) -> Option<&'static str> {
    shell::refusal(app_id, bin, is_installed_resident(path), crate::wire::settings::resident_on())
}

/// Whether this launch is given the day on a pipe: the program is the installed Resident, the switch is on, and the
/// person asked (`by_person` is `mind_view::requester_now()`, read where the launch was asked, and not Mind View).
/// Otherwise it starts without a pipe, and the shell says why when it was Resident that was meant. When it is given the
/// day this is the resolved program, which is what is started (with no arguments); `None` when it is not.
pub fn gives_the_day(app_id: &str, bin: &str, path: &Path, by_person: bool) -> Option<std::path::PathBuf> {
    let (Ok(program), Ok(installed)) = (std::fs::canonicalize(path), std::fs::canonicalize(shell::INSTALLED)) else {
        if shell::is_resident(app_id) || shell::is_resident(bin) {
            tracing::warn!(app = app_id, "Resident starts without the day: the installed program or the one asked for cannot be found");
        }
        return None;
    };
    match shell::no_pipe_because(&program, &installed, crate::wire::settings::resident_on(), by_person) {
        None => Some(program),
        Some(why) => {
            if shell::is_resident(app_id) || shell::is_resident(bin) || program == installed {
                tracing::warn!(app = app_id, why, "Resident starts without the day");
            }
            None
        }
    }
}

/// The reaper's word that `pid` exited.
pub fn exited(pid: u32) {
    RUNNING.clear(pid);
}

/// A Resident just started with a pipe on each end: write its day, answer its one line.
pub fn attach(child: &mut Child) {
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return };
    RUNNING.set(child.id());
    let host = Arc::new(Mutex::new(Host::new()));
    let answering = host.clone();
    let _ = std::thread::Builder::new().name("yos-resident-answers".into()).spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            let origin = answering.lock().unwrap_or_else(|e| e.into_inner()).resolve(&line);
            match origin.and_then(shell::opens) {
                Some(Opens::Calendar) => crate::wire::dock::spawn_app_in("calendar", "yantrik-calendar", &[], None),
                Some(Opens::Notes) => crate::wire::dock::spawn_app_in("notes", "yantrik-notes", &[], None),
                None => tracing::debug!("Resident asked for something the shell did not hand out"),
            }
        }
    });
    let started = Instant::now();
    let _ = std::thread::Builder::new().name("yos-resident-day".into()).spawn(move || loop {
        if !crate::wire::settings::resident_on() {
            break;
        }
        let guard = shell::guard(yantrik_ipc_transport::privacy::is_private(), crate::session_lock::is_locked());
        let now = Local::now();
        let minute = (now.hour() * 60 + now.minute()) as f32;
        // The records are read only while the day may be shown: never under Private mode or over the lock screen.
        let built: Built = match guard {
            Guard::Open => build(&records(&now), minute, guard),
            _ => build(&Records { events: Source::Read(vec![]), unread_events: 0, promises: Source::Read(vec![]), mail: Source::Read(vec![]), made: Source::Read(vec![]) }, minute, guard),
        };
        // Reading the calendar can take seconds, and Private mode may have begun in them: the host looks again right
        // before it hands over a line, and the line is written under the same hold on the host.
        {
            let mut h = host.lock().unwrap_or_else(|e| e.into_inner());
            h.set_reduce_motion(crate::wire::motion::read(&crate::wire::motion::state_path()));
            let lines = h.offer_checked(started.elapsed().as_secs(), guard, &built, &shell::openable, &|| {
                shell::guard(yantrik_ipc_transport::privacy::is_private(), crate::session_lock::is_locked())
            });
            for line in lines {
                // A closed pipe is the app gone: this thread ends with it.
                if writeln!(to, "{line}").and_then(|_| to.flush()).is_err() {
                    return;
                }
            }
        }
        std::thread::sleep(LOOK_EVERY);
    });
}

/// The switch in Settings changed. Off ends a running Resident; the launcher list is read again either way.
pub fn switched(on: bool) {
    if !on {
        // Only the Residents this shell started and has not seen exit (`exited` clears each): two starts at once are both ended.
        for pid in RUNNING.take() {
            // SAFETY: a signal to a process the shell itself started, whose number it has not yet seen released.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
    crate::apps::Catalogue::shared().refresh();
}

/// Today's records, from the shell's own sources. A source that cannot be read is said, never left out in silence.
fn records(now: &chrono::DateTime<Local>) -> Records {
    let today = now.format("%Y-%m-%d").to_string();
    let midnight = now.date_naive().and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).map_or(0, |t| t.timestamp().max(0));
    // From yesterday, so that an event that began before today and is still going is read too; `event_rec` decides what
    // touches today (a band and a line for an all-day event or one carried over, a knot for a timed one).
    let first = now.date_naive().pred_opt().unwrap_or(now.date_naive());
    // An event whose time cannot be read is counted and said, not dropped in silence.
    let mut unread_events = 0;
    let events = match crate::wire::today::fetch_between(first, now.date_naive()) {
        Ok(all) => Source::Read(
            all.iter()
                .filter_map(|e| match shell::event_read(&e.title, &e.start, &e.end, e.is_all_day, &today) {
                    shell::EventRead::Rec(rec) => Some(rec),
                    shell::EventRead::NotToday => None,
                    shell::EventRead::Unreadable => {
                        unread_events += 1;
                        None
                    }
                })
                .collect(),
        ),
        Err(_) => Source::Unreadable,
    };
    // The agenda's open promises read from notes, with a due time today. Until the agenda has run once there is no
    // list to read, which is "cannot read", not "none".
    let promises = match crate::agenda_tick::for_describe_to(false).get("promises").and_then(Value::as_array) {
        Some(list) => Source::Read(
            list.iter()
                .filter_map(|p| {
                    // As `told.rs` leaves them out: a promise only inferred from a note is not drawn. One that does not
                    // say is taken as inferred.
                    let inferred = p.get("inferred").and_then(Value::as_bool).unwrap_or(true);
                    shell::promise_rec(p.get("title")?.as_str()?, p.get("due_at")?.as_f64()?, midnight as f64, inferred)
                })
                .collect(),
        ),
        None => Source::Unreadable,
    };
    // The checked read: a ledger that cannot be read, is cut short or holds a line that is not JSON is said, never empty.
    let since = midnight.max(0) as u64;
    let ledger = match crate::receipts::checked_since(since) {
        crate::receipts::Checked::Read(all) => Ledger::Read(all),
        crate::receipts::Checked::Absent => Ledger::Absent,
        crate::receipts::Checked::Unreadable => Ledger::Unreadable,
    };
    let made = shell::made_source(ledger, |r: &crate::receipts::Receipt| {
        if r.state != crate::receipts::State::Done {
            return None;
        }
        // Said as a sentence, with who did it when a mind did; never an action's name (`yantrik_resident_wire::said`).
        // A receipt is written before the act runs: the definite sentence only when the app reported the object.
        let act = yantrik_resident_wire::said::Act {
            app: &r.app,
            action: &r.action,
            label: r.object.as_ref().map_or("", |o| o.label.as_str()),
            agent: &r.agent,
            companion: r.companion,
            id: r.object.as_ref().map_or("", |o| o.id.as_str()),
            reported: r.object.is_some(),
        };
        shell::made_rec(&act, r.unix, since)
    });
    // Mail judged worth the person's time (#1828) is not on main: the place is left, and none is drawn.
    Records { events, unread_events, promises, mail: Source::Read(vec![]), made }
}
