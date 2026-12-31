//! The agenda's tick, called once from the shell's Think arm (`bridge.rs`, every minute).
//!
//! The brain crate owns the order and the refusals (`yantrik_companion::agenda::tick`); this file
//! reads the two sources it is handed (the calendar service, the Notes library's directory),
//! applies the two switches (Private mode, Settings → Initiative → Brain), and publishes what the
//! agenda looks like for `describe shell` (`agenda`). Titles and counts only.
//!
//! One loop: the shell's Think arm is the only caller. The headless `yantrik think` command
//! (`crates/yantrik/src/main.rs`) is the memory engine's own think cycle and has no agenda.

use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use rusqlite::Connection;
use serde_json::{json, Value};
use yantrik_companion::agenda::senses::CalEvent;
use yantrik_companion::agenda::{self, Switches};
use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
use yantrik_ipc_contracts::calendar::EventsParams;
use yantrik_ipc_contracts::notifications::notice::MOMENT_BRAIN;

static SNAPSHOT: Mutex<Option<Value>> = Mutex::new(None);
/// When the last tick ran (unix seconds) and how many have run since the shell started.
static TICKS: Mutex<(f64, u64)> = Mutex::new((0.0, 0));
/// The calendar service gets this long on the companion's worker; a hung call must not stall
/// every later Think.
const CALENDAR_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

fn publish(v: Value) {
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
}

/// What `describe shell` says under `agenda`.
pub fn for_describe() -> Value {
    for_describe_to(false)
}

/// As [`for_describe`], for a reader that may be an agent: the promises read from notes carry the person's
/// own lines and the names of people, so an agent reads only how many there are (`agenda::redact_for_agent`,
/// tested over a real `describe` in the brain crate), and the top entries lose a promise's title and reason.
pub fn for_describe_to(agent_reading: bool) -> Value {
    let mut v = SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| json!({ "state": "not run yet" }));
    if let Some(o) = v.as_object_mut() {
        let (at, n) = *TICKS.lock().unwrap_or_else(|e| e.into_inner());
        o.insert("last_tick".into(), json!(at));
        o.insert("ticks".into(), json!(n));
        o.insert("people".into(), json!(*PEOPLE.lock().unwrap_or_else(|e| e.into_inner())));
        o.insert("prepared".into(), crate::prepare_work::for_describe()); // "Prepare for me" (#1416)
    }
    if agent_reading {
        agenda::redact_for_agent(&mut v);
    }
    v
}

/// The Think arm's one call: the agenda's tick, then "Prepare for me". The agenda takes the
/// database for its own pass; the preparation takes it one statement at a time.
pub fn tick_all(companion: &yantrik_companion::CompanionService) {
    {
        let mut t = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        *t = (Local::now().timestamp() as f64, t.1 + 1);
    }
    tick(&companion.db.conn(), &companion.config.user_name);
    crate::prepare_work::tick(companion);
}

/// Whether the person's Brain switch is on. On until turned off; an unknown answer is on (the
/// default), because the store not having answered yet is not the person saying no.
pub(crate) fn brain_on() -> bool {
    crate::notice_desk::initiative_known().map_or(true, |s| s.moment_on(MOMENT_BRAIN))
}

/// One pass. Never panics and never blocks the Think arm on anything but the calendar call.
pub fn tick(conn: &Connection, user_name: &str) {
    let private = crate::private_mode::is_on();
    let enabled = brain_on();
    let now = Local::now().timestamp() as f64;
    let switches = Switches { private, enabled };
    let notes = notes_dir();
    let seen = std::cell::RefCell::new(None);
    let read = || {
        let events = read_calendar();
        *seen.borrow_mut() = events.clone();
        events
    };
    match agenda::tick(conn, now, switches, read, Some(notes.as_path())) {
        Ok(Some(_)) => {
            // The people table: calendar attendees and the mail's correspondents, one matcher (`people`).
            let events = seen.take().unwrap_or_default();
            let people = people_now(conn, &events, now, user_name);
            publish_people(&people);
            note_promises(conn, now, &events, &people, &notes);
            // The first anticipate rule: an event soon with a note about it (`prepare_moment`).
            crate::prepare_moment::run(conn, now, switches);
            match agenda::describe(conn, now) {
                Ok(d) => publish(d),
                Err(e) => tracing::warn!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "agenda describe failed"),
            }
            let here = Local::now();
            crate::briefing::publish(agenda::told(conn, now, switches, |at| crate::briefing::when_words(at, here)));
        }
        Ok(None) => {
            crate::briefing::publish(None);
            publish(json!({ "state": if private { "paused: private mode" } else { "off: the Brain switch" } }))
        }
        Err(e) => tracing::warn!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "agenda tick failed"),
    }
}

/// How many people the table holds, for `describe shell` (`agenda.people`): a count, never a name.
static PEOPLE: Mutex<usize> = Mutex::new(0);

fn publish_people(p: &yantrik_companion::people::People) {
    *PEOPLE.lock().unwrap_or_else(|e| e.into_inner()) = p.len();
}

/// The people the machine has seen: the attendees of the week's events and whoever wrote in the last
/// 90 days. Built each pass and kept nowhere.
/// The person is not in it, by the identity the meeting brief uses (`meeting_brief::local::own`): one of
/// their mail accounts' addresses, or their name written exactly as `user_name` has it. Limit: when
/// `user_name` is a first name only and the invitation spells it out ("Ada Lovelace") with an address
/// that is not a mail account here, the person is in the table. The brief has the same limit; the
/// calendar owner's flag is a follow-up.
pub(crate) fn people_now(conn: &Connection, events: &[CalEvent], now: f64, user_name: &str) -> yantrik_companion::people::People {
    use yantrik_companion::people::{People, RECENT_DAYS};
    let own = yantrik_companion::meeting_brief::local::own(conn, user_name);
    let mut table = People::new();
    for e in events {
        for (name, address) in &e.attendees {
            own.see_other(&mut table, name, address, now);
        }
    }
    for (name, address, at) in yantrik_companion::email::db::correspondents_since(conn, now - RECENT_DAYS * 86_400.0, 500) {
        own.see_other(&mut table, &name, &address, at);
    }
    table
}

/// A note's line becomes a promise (S4): the pass over the notes, then a receipt for each promise newly made,
/// through the made-receipt path (`receipts::made_own`).
fn note_promises(conn: &Connection, now: f64, events: &[CalEvent], people: &yantrik_companion::people::People, notes: &std::path::Path) {
    use yantrik_companion::agenda::{notes_dir, promise_from_note};
    let Some(lines) = notes_dir::read_lines(notes, now, agenda::senses::NOTE_RECENT_DAYS * 86_400.0) else { return };
    let day_start = Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|n| Local.from_local_datetime(&n).earliest()).map_or(now, |t| t.timestamp() as f64);
    // No model is wired in here yet: the plain-code first pass stands (`confirm` is where one goes).
    match promise_from_note::gather_promises(conn, now, day_start, &lines, events, people, None) {
        Ok(made) => {
            for m in made {
                let object = crate::receipts::Object { kind: "promise".into(), id: crate::receipts::clean(&m.object_id).unwrap_or_default(), label: crate::receipts::clean(&m.label).unwrap_or_default() };
                crate::receipts::made_own("notes", "promise_from_note", object);
            }
        }
        Err(e) => tracing::warn!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "promises from notes failed"),
    }
}

/// The next seven days from the calendar service, or `None` when it could not be read.
fn read_calendar() -> Option<Vec<CalEvent>> {
    // The service call runs on a thread so a hung service costs this tick its calendar, not
    // every later Think. A late answer is dropped.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("yos-agenda-calendar".into()).spawn(move || {
        let _ = tx.send(read_calendar_now());
    }).ok()?;
    match rx.recv_timeout(CALENDAR_TIMEOUT) {
        Ok(v) => v,
        Err(_) => {
            tracing::warn!("agenda: the calendar service did not answer in time; this tick goes without it");
            None
        }
    }
}

/// The notes field of one calendar event (its description), cut short; empty when it has none or
/// the calendar did not answer in time. Called only when a preparation is about to start.
pub(crate) fn event_notes(id: &str) -> String {
    #[cfg(test)]
    {
        let _ = id;
        return String::new();
    }
    #[cfg(not(test))]
    {
        let id = id.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new().name("yos-prepare-event".into()).spawn(move || {
            let _ = tx.send(ServiceCalendar.get(&id).map(|e| e.description));
        }).is_err() {
            return String::new();
        }
        match rx.recv_timeout(CALENDAR_TIMEOUT) {
            Ok(Ok(d)) => d.chars().filter(|c| !c.is_control() || *c == '\n').take(600).collect(),
            _ => String::new(),
        }
    }
}

fn read_calendar_now() -> Option<Vec<CalEvent>> {
    let today = Local::now().date_naive();
    let params = EventsParams {
        start_date: today.format("%Y-%m-%d").to_string(),
        end_date: (today + Duration::days(8)).format("%Y-%m-%d").to_string(),
    };
    let events = match ServiceCalendar.list(&params) {
        Ok(e) => e,
        Err(e) => {
            tracing::debug!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "agenda: calendar not readable this tick");
            return None;
        }
    };
    Some(
        events
            .into_iter()
            .filter_map(|e| Some(CalEvent { id: e.id, title: e.title, start: start_secs(&e.start)?, others: e.attendees.len(), attendees: e.attendees.iter().map(|a| (a.name.clone(), a.email.clone())).collect() }))
            .collect(),
    )
}

/// Unix seconds of an event's start: RFC 3339, a local date-time, or a date (local midnight).
fn start_secs(s: &str) -> Option<f64> {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp() as f64);
    }
    let local = |n: NaiveDateTime| Local.from_local_datetime(&n).earliest().map(|t| t.timestamp() as f64);
    if let Ok(n) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return local(n);
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).and_then(local)
}

/// Where the Notes library is, as the Notes app finds it: `$YANTRIK_NOTES_DIR`, else its data
/// folder (`$YANTRIK_HOME/data/yantrik/notes`, or `$XDG_DATA_HOME` / `~/.local/share`).
pub(crate) fn notes_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = env("YANTRIK_NOTES_DIR") {
        return d;
    }
    if let Some(h) = env("YANTRIK_HOME").filter(|h| h.is_absolute()) {
        return h.join("data").join("yantrik").join("notes");
    }
    let data = env("XDG_DATA_HOME").unwrap_or_else(|| env("HOME").unwrap_or_default().join(".local").join("share"));
    data.join("yantrik").join("notes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_parse_in_the_three_shapes_the_calendar_gives() {
        assert_eq!(start_secs("2026-11-27T15:00:00Z"), Some(1_795_791_600.0));
        assert!(start_secs("2026-11-27T15:00:00").is_some());
        assert!(start_secs("2026-11-27").is_some());
        assert!(start_secs("soon").is_none());
    }

    #[test]
    fn an_agent_reads_how_many_promises_and_not_whose_or_what() {
        publish(json!({ "count": 1, "promises": [{ "title": "send Priya the pump quote", "to": "Priya Rao" }],
            "top": [{ "kind": "promise", "source": "note_promise", "title": "send Priya the pump quote", "reason": "To Priya Rao." }] }));
        let person = for_describe_to(false).to_string();
        assert!(person.contains("Priya Rao"), "the person reads it whole: {person}");
        let agent = for_describe_to(true);
        assert_eq!(agent["promises"], json!({ "count": 1 }));
        assert!(!agent.to_string().contains("Priya"));
    }

    #[test]
    fn the_describe_before_a_first_pass_says_so() {
        assert!(for_describe().get("state").is_some() || for_describe().get("count").is_some());
    }
}
