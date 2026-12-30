//! Resident's host (#1946): the shell starts the app from the person's own press, with its standard input a pipe,
//! and writes the day into it; the app writes one line back to ask for the real thing behind a knot, and the
//! shell answers it or ignores it. Nothing here decides anything: who is given the day, what a knot opens, what
//! is written and how often are `yantrik_resident_wire` (tested there); this file only reads the shell's own
//! records and does the writing.
//!
//! Not compiled in the environment that wrote it (crates/yantrik-ui does not build there): see the PR.

use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike};
use serde_json::Value;
use yantrik_resident_wire::host::{Asked, Host, Opening, IN_LINE_BYTES};
use yantrik_resident_wire::lines::{next_line, Next};
use yantrik_resident_wire::shell::{self, Ledger, Opens, Slot};
use yantrik_resident_wire::trip::{with_sources, Sources};
use yantrik_resident_wire::went::{why, Why};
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
                tracing::warn!(app = app_id, kind = yantrik_ipc_transport::service_kind(&why.to_string()), "Resident starts without the day");
            }
            None
        }
    }
}

/// The reaper's word that `pid` exited.
pub fn exited(pid: u32) {
    RUNNING.clear(pid);
    ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).retain(|a| a.pid != pid);
}

/// A Resident with a pipe the shell started and has not seen exit: what a trip said somewhere else is written to (`go`).
struct Attached {
    pid: u32,
    host: Arc<Mutex<Host>>,
    to: Arc<Mutex<ChildStdin>>,
}

static ATTACHED: Mutex<Vec<Attached>> = Mutex::new(Vec::new());

/// The person's words for a trip, while the Resident they are for is being started: in memory, for at most 15 s, given out once.
/// Never a command line, a file or a log (`yantrik_resident_wire::going`, tested there).
static GOING: Mutex<yantrik_resident_wire::going::Going> = Mutex::new(yantrik_resident_wire::going::Going::new());

/// One counter that rises at every lock and every change of Private mode: the words that wait and a look under way are kept with
/// its number and used only while it is still the number (`yantrik_resident_wire::epoch`, tested there).
static EPOCH: yantrik_resident_wire::epoch::Epoch = yantrik_resident_wire::epoch::Epoch::new();

/// The lock or Private mode changed (however quickly it was back): what was kept before is not for what comes after.
pub fn guard_changed() {
    EPOCH.rise();
}

/// Seconds and milliseconds on a steady clock, for the rules of the wire crate (which have no clock of their own).
fn since_start() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// The switch, Private mode and the lock, as the shell has them right now. Resident switched off is the lock: everything that
/// reads, writes or opens looks at this first (`shell::guard_for`, tested in the wire crate).
fn current_guard() -> Guard {
    let guard = shell::guard_for(crate::wire::settings::resident_on(), yantrik_ipc_transport::privacy::is_private(), crate::session_lock::is_locked());
    // Every look at the state is seen: a change the hooks did not say is still a change.
    EPOCH.observe(guard);
    guard
}

/// Lines to the app, each whole, under one hold on the pipe. `false` when the pipe is closed: the app is gone.
fn write_lines(to: &Mutex<ChildStdin>, lines: &[String]) -> bool {
    let mut to = to.lock().unwrap_or_else(|e| e.into_inner());
    lines.iter().all(|line| writeln!(to, "{line}").and_then(|_| to.flush()).is_ok())
}

/// The looks: one worker at a time, and the newest look replaces one that is waiting. A look that was left (Esc, and another one
/// asked) is never answered for the new one: what is found for a look that is no longer the current is not written (the host
/// holds the number, `Host::reply`).
/// A look is kept with the host and pipe of the Resident that asked it: the worker is one for all of them, and a Resident opened again
/// during a look is answered where it is, not at the one that has gone (`yantrik_resident_wire::worker`, tested there).
struct Look {
    look: u64,
    /// The epoch the look was asked in: a lock or a change of Private mode since ends it.
    epoch: u64,
    text: String,
    host: Arc<Mutex<Host>>,
    to: Arc<Mutex<ChildStdin>>,
}

static WORKER: Mutex<yantrik_resident_wire::worker::Slot<Look>> = Mutex::new(yantrik_resident_wire::worker::Slot::new());

/// What a place or a thing of a trip opens, by the roads the knots use: the Calendar and the Notes app, and a file by the
/// person's own default for it.
fn open_trip(opening: Opening) {
    match opening {
        Opening::Calendar => crate::wire::dock::spawn_app_in("calendar", "yantrik-calendar", &[], None),
        Opening::Note => crate::wire::dock::spawn_app_in("notes", "yantrik-notes", &[], None),
        Opening::File(path) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            crate::wire::open_with::launch(&crate::mime_dispatch::classify(&name), &name, &path, None);
        }
    }
}

/// The app asked to look for what the person typed (look number `look`): say "looking" at once, and find it on a thread of its
/// own. Nothing of the words, the names or the paths is logged.
fn start_look(host: &Arc<Mutex<Host>>, to: &Arc<Mutex<ChildStdin>>, look: u64, text: String, looking: String, live: Option<String>) {
    let epoch = EPOCH.now();
    {
        let _hold = host.lock().unwrap_or_else(|e| e.into_inner());
        // The end of Private mode first, when it was the last thing the app was told: it takes no look before it has heard it.
        let lines: Vec<String> = live.into_iter().chain(std::iter::once(looking)).collect();
        if current_guard() != Guard::Open || !write_lines(to, &lines) {
            return;
        }
    }
    // The newest look replaces one that is waiting; a worker that is running takes it when it is done.
    if !yantrik_resident_wire::worker::offer(&WORKER, Look { look, epoch, text, host: host.clone(), to: to.clone() }) {
        return;
    }
    let spawned = std::thread::Builder::new().name("yos-resident-trip".into()).spawn(move || {
        // Dropped when the thread ends, a panic included: a worker that fell over does not leave "running" set for good.
        let mut worker = yantrik_resident_wire::worker::Worker::new(&WORKER);
        while let Some(Look { look, epoch, text, host, to }) = worker.take() {
            let guard = current_guard();
            // A lock or a change of Private mode since the look was asked ends it, however quick: nothing is read or written.
            if !EPOCH.is_current(epoch) {
                continue;
            }
            // Nothing is read while the switch is off, Private mode or the lock is on.
            let (found, files) = if guard == Guard::Open { find_for(&text) } else { (yantrik_trip::Found::NotATrip, Vec::new()) };
            // The guard is looked at again right before the line is written, and the write is under the same hold on the host.
            let mut h = host.lock().unwrap_or_else(|e| e.into_inner());
            if !EPOCH.is_current(epoch) {
                continue;
            }
            let lines = h.reply(look, guard, &current_guard, &found, &|of| match of {
                yantrik_trip::Of::File(i) => files.get(i).cloned(),
                yantrik_trip::Of::Note(_) => None,
            });
            write_lines(&to, &lines);
        }
    });
    if spawned.is_err() {
        yantrik_resident_wire::worker::not_started(&WORKER);
    }
}

/// The calendar as a trip is looked for in it, 60 days back to 400 ahead, and whether it could not be read.
fn calendar_for_trip() -> (Vec<yantrik_trip::Event>, bool) {
    let today = Local::now().date_naive();
    match crate::wire::today::fetch_between(today - chrono::Duration::days(60), today + chrono::Duration::days(400)) {
        Ok(all) => (all.iter().map(|e| yantrik_trip::event_from(&e.title, e.location.as_deref().unwrap_or(""), &e.start, &e.end, e.is_all_day)).collect(), false),
        Err(_) => (Vec::new(), true),
    }
}

/// The calendar for the instant lane (`World::trip_events`): whole, or `None`. The lane reads within 300 ms
/// (`yantrik_say::lane::READING_BUDGET`): when the calendar has not answered by then the sentence goes to the mind, whole, which
/// is the safe side (nothing is done on a guess). The service is started when Resident is switched on (`warm_calendar`), so that
/// the first sentence is not the one that pays for its start.
pub fn calendar_for_trips() -> Option<Vec<yantrik_trip::Event>> {
    let (events, unread) = calendar_for_trip();
    (!unread).then_some(events)
}

/// Start the calendar's service now, on a thread of its own, with a read of one day nobody looks at: the first sentence of a trip
/// is then not the one that waits for it (the lane gives it 300 ms, and the mind has the sentence when it is late).
fn warm_calendar() {
    let _ = std::thread::Builder::new().name("yos-resident-calendar".into()).spawn(|| {
        let today = Local::now().date_naive();
        let _ = crate::wire::today::fetch_between(today, today);
    });
}

/// Whether Resident may be shown the person's day right now: switched on, and neither Private mode nor the lock is on
/// (`World::resident_on`).
pub fn may_show() -> bool {
    current_guard() == Guard::Open
}

/// What the panel says for a trip that was said: its own line when Resident was told or is being started with a pipe, else what
/// is so, in one plain line. "Here is Bangalore." is never said for something that did not happen.
pub fn said_a_trip(said: &str, line: String) -> String {
    match go(said) {
        Ok(()) => line,
        Err(why) => why.line().to_string(),
    }
}

/// A trip said somewhere else than in Resident (the Ask field, a held key): Resident goes to it (#1985). The person's own words
/// go on the Resident's pipe and nowhere else: never a command line, a file or a log. A Resident that is running is told and
/// brought to the front; otherwise it is started (as the person's own launch is, with the pipe) and told as soon as its pipe is
/// there, before the first day, so that its first picture is already on its way to the trip. When nothing of that came to be, the
/// words are forgotten and what is so is the answer.
pub fn go(said: &str) -> Result<(), Why> {
    if current_guard() != Guard::Open {
        return Err(Why::Shut);
    }
    let running = ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).last().map(|a| (a.host.clone(), a.to.clone()));
    if let Some((host, to)) = running {
        if !tell(&host, &to, said) {
            return Err(Why::Again);
        }
        if !crate::windows::present_app("resident") {
            tracing::debug!("Resident was told, and its window could not be brought forward");
        }
        return Ok(());
    }
    // A Resident that is open and has no pipe to this shell cannot be told, and a second one is not started beside it.
    if crate::running::is_running("resident") {
        return Err(Why::NotOurs);
    }
    let before: Vec<u32> = ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|a| a.pid).collect();
    GOING.lock().unwrap_or_else(|e| e.into_inner()).ask(since_start().as_secs(), said, EPOCH.now());
    crate::wire::dock::spawn_app_in("resident", "yantrik-resident", &[], None);
    // The start is on this thread (the person's own launch): it has a pipe when it is attached.
    let started = ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| !before.contains(&a.pid));
    if started {
        return Ok(());
    }
    GOING.lock().unwrap_or_else(|e| e.into_inner()).forget();
    Err(why(std::fs::canonicalize(shell::INSTALLED).is_ok(), crate::running::is_running("resident")))
}

/// Tell a Resident to go to the trip `said` names: one line on its pipe (the host's rules: Open only, one a second), then the trip
/// is found as for any look. `false` when the host did not take it.
fn tell(host: &Arc<Mutex<Host>>, to: &Arc<Mutex<ChildStdin>>, said: &str) -> bool {
    let asked = host.lock().unwrap_or_else(|e| e.into_inner()).go(said, since_start().as_millis() as u64, current_guard());
    match asked {
        Asked::Look { look, text, looking, live } => {
            start_look(host, to, look, text, looking, live);
            true
        }
        _ => false,
    }
}

/// What was typed, found in the person's own calendar (60 days back to 400 ahead), notes and files (`yantrik_resident_wire::files`).
/// The rules are `yantrik_trip` (tested there); this only reads. The paths of the files are kept to open them, never sent.
fn find_for(text: &str) -> (yantrik_trip::Found, Vec<PathBuf>) {
    // A sentence that names no trip reads nothing.
    if !yantrik_trip::names_a_trip(text) {
        return (yantrik_trip::Found::NotATrip, Vec::new());
    }
    let today = Local::now().date_naive();
    let day = yantrik_trip::date(i64::from(today.year()), i64::from(today.month()), i64::from(today.day()));
    let (events, calendar_unread) = calendar_for_trip();
    let (notes, notes_unread) = match yantrik_say::library::library(&crate::agenda_tick::notes_dir()) {
        Some(all) => (all.iter().map(|n| yantrik_trip::Note { title: n.title.clone(), text: yantrik_resident_wire::files::note_text(&n.path) }).collect::<Vec<_>>(), false),
        None => (Vec::new(), true),
    };
    let roots: Vec<PathBuf> = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| vec![home.join("Documents"), home.join("Downloads"), crate::filebrowser::desktop_dir(&home), home.join("Pictures")])
        .unwrap_or_default();
    let walked = yantrik_resident_wire::files::walk(&roots);
    let (cut, slow) = (walked.cut, walked.slow);
    let (paths, names): (Vec<PathBuf>, Vec<yantrik_trip::File>) = walked.files.into_iter().unzip();
    let found = yantrik_trip::find(text, &yantrik_trip::Records { events: &events, notes: &notes, files: &names }, day);
    (with_sources(found, &Sources { calendar_unread, notes_unread, files_cut: cut, files_slow: slow }), paths)
}

/// A Resident just started with a pipe on each end: write its day, answer its lines.
pub fn attach(child: &mut Child) {
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return };
    RUNNING.set(child.id());
    let host = Arc::new(Mutex::new(Host::new()));
    let to = Arc::new(Mutex::new(to));
    ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).push(Attached { pid: child.id(), host: host.clone(), to: to.clone() });
    let (answering, answering_to) = (host.clone(), to.clone());
    let _ = std::thread::Builder::new().name("yos-resident-answers".into()).spawn(move || {
        let began = Instant::now();
        let mut from = BufReader::new(from);
        loop {
            // A line of the app is at most 4 KB: a longer one is skipped, never held.
            let line = match next_line(&mut from, IN_LINE_BYTES) {
                Next::Line(line) => line,
                Next::TooLong => continue,
                Next::Closed => break,
            };
            let asked = answering.lock().unwrap_or_else(|e| e.into_inner()).asked(&line, began.elapsed().as_millis() as u64, current_guard());
            // The switch and the guard are looked at again right before anything is opened.
            match asked {
                Asked::Open(origin) if current_guard() == Guard::Open => match shell::opens(origin) {
                    Some(Opens::Calendar) => crate::wire::dock::spawn_app_in("calendar", "yantrik-calendar", &[], None),
                    Some(Opens::Notes) => crate::wire::dock::spawn_app_in("notes", "yantrik-notes", &[], None),
                    None => tracing::debug!("Resident asked for something the shell did not hand out"),
                },
                Asked::Trip(opening) if current_guard() == Guard::Open => open_trip(opening),
                Asked::Look { look, text, looking, live } => start_look(&answering, &answering_to, look, text, looking, live),
                Asked::Open(_) | Asked::Trip(_) | Asked::Nothing => tracing::debug!("Resident asked for something the shell did not hand out"),
            }
        }
    });
    let started = Instant::now();
    let _ = std::thread::Builder::new().name("yos-resident-day".into()).spawn(move || {
        // A trip that was said while this Resident was being started: told before the first day.
        let waiting = GOING.lock().unwrap_or_else(|e| e.into_inner()).take(since_start().as_secs(), EPOCH.now());
        if let Some(said) = waiting {
            tell(&host, &to, &said);
        }
        loop {
            if !crate::wire::settings::resident_on() {
                break;
            }
            let guard = current_guard();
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
                let lines = h.offer_checked(started.elapsed().as_secs(), guard, &built, &shell::openable, &current_guard);
                // A closed pipe is the app gone: this thread ends with it.
                if !write_lines(&to, &lines) {
                    return;
                }
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
}

/// The switch in Settings changed. Off ends a running Resident; the launcher list is read again either way.
pub fn switched(on: bool) {
    // A change of the switch is a change of the state: what waited before is not for what comes after.
    guard_changed();
    if on {
        warm_calendar();
    }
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
