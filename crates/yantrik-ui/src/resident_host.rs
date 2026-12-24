//! Resident's host (#1946): the shell starts the app from the person's own press, with its standard input a pipe,
//! and writes the day into it; the app writes one line back to ask for the real thing behind a knot, and the
//! shell answers it or ignores it. Nothing here decides anything: who is given the day, what a knot opens, what
//! is written and how often are `yantrik_resident_wire` (tested there); this file only reads the shell's own
//! records and does the writing.
//!
//! Not compiled in the environment that wrote it (crates/yantrik-ui does not build there): see the PR.

use std::io::{BufRead, BufReader, Write};
use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use serde_json::Value;
use yantrik_resident_wire::host::Host;
use yantrik_resident_wire::shell::{self, Opens};
use yantrik_river::record::{build, Built, Guard, Records, Source};

/// How often the shell looks. What it writes, and how often, is the host's rule (a changed day, every 30 s at most).
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// The running Resident, if any: so switching it off can end it.
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// A Resident just started with a pipe on each end: write its day, answer its one line.
pub fn attach(child: &mut Child) {
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return };
    RUNNING.store(child.id(), Ordering::SeqCst);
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
            _ => build(&Records { events: Source::Read(vec![]), promises: Source::Read(vec![]), mail: Source::Read(vec![]), made: Source::Read(vec![]) }, minute, guard),
        };
        let mut h = host.lock().unwrap_or_else(|e| e.into_inner());
        h.set_reduce_motion(crate::wire::motion::read(&crate::wire::motion::state_path()));
        let line = h.offer_with(started.elapsed().as_secs(), guard, &built, &shell::openable);
        drop(h);
        if let Some(line) = line {
            // A closed pipe is the app gone: this thread ends with it.
            if writeln!(to, "{line}").and_then(|_| to.flush()).is_err() {
                break;
            }
        }
        std::thread::sleep(LOOK_EVERY);
    });
}

/// The switch in Settings changed. Off ends a running Resident; the launcher list is read again either way.
pub fn switched(on: bool) {
    if !on {
        let pid = RUNNING.swap(0, Ordering::SeqCst);
        if pid != 0 {
            // SAFETY: a signal to a process the shell itself started.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
    crate::apps::Catalogue::shared().refresh();
}

/// Today's records, from the shell's own sources. A source that cannot be read is said, never left out in silence.
fn records(now: &chrono::DateTime<Local>) -> Records {
    let today = now.format("%Y-%m-%d").to_string();
    let midnight = now.date_naive().and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).map_or(0, |t| t.timestamp().max(0));
    let events = match crate::wire::today::fetch_days(now.date_naive()) {
        Ok(all) => Source::Read(all.iter().filter_map(|e| shell::event_rec(&e.title, &e.start, &e.end, e.is_all_day, &today)).collect()),
        Err(_) => Source::Unreadable,
    };
    // The agenda's open promises read from notes, with a due time today. Until the agenda has run once there is no
    // list to read, which is "cannot read", not "none".
    let promises = match crate::agenda_tick::for_describe_to(false).get("promises").and_then(Value::as_array) {
        Some(list) => Source::Read(
            list.iter()
                .filter_map(|p| shell::promise_rec(p.get("title")?.as_str()?, p.get("due_at")?.as_f64()?, midnight as f64))
                .collect(),
        ),
        None => Source::Unreadable,
    };
    let made = Source::Read(
        crate::receipts::since(midnight.max(0) as u64)
            .iter()
            .filter(|r| r.state == crate::receipts::State::Done)
            .filter_map(|r| shell::made_rec(&r.app, &r.action, r.object.as_ref().map_or("", |o| o.label.as_str()), r.unix, midnight.max(0) as u64))
            .collect(),
    );
    // Mail judged worth the person's time (#1828) is not on main: the place is left, and none is drawn.
    Records { events, promises, mail: Source::Read(vec![]), made }
}
