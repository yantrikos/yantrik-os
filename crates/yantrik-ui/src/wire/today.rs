//! Today: what the clock's popover shows, read when it opens.
//!
//! Opening is not wired here. A click on the clock, Super+N and `act shell open_today` all set
//! `today-open`, and the one hook they reach is `shell-overlay-opened` (see `shell_overlays`), which
//! calls [`refresh_on_open`]. Nothing here runs while the popover is shut: no timer, no poll.
//!
//! The date and the month grid are drawn from the clock at once, so the panel never opens empty.
//! The calendar is the calendar service's, and the shell does not call a service on its UI thread
//! (a service that is down costs its whole timeout): the month's events are asked for on a worker
//! with a short timeout and handed back with `upgrade_in_event_loop`. Until they arrive the panel says
//! "Reading the calendar…"; if the service does not answer it says so, which is a different thing
//! from a day with nothing on it. The notifications are not read here: the poll keeps
//! `TodayState.notifications` current (`notifications::sync_to_ui`).
//!
//! One rule decides which day an event belongs to, and it is the Calendar app's: the day its start
//! falls on. The grid's dots and the list under it come from the same count, so they cannot disagree
//! with each other or with the app.

mod changes;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, Timelike};
use slint::{ComponentHandle, ModelRc, VecModel};
use yantrik_ipc_contracts::calendar::{method, month_grid, CalendarEvent, EventsParams, WeekStart};

use crate::{App, CalendarDay, DeskNextRow, DeskNextState, OneLineState, TodayEvent, TodayState};

/// How long the calendar gets to answer. The panel is open and waiting: past this it says the
/// calendar did not answer, and the next open asks again.
const CALENDAR_TIMEOUT: Duration = Duration::from_secs(2);

/// Which open the answer on the wire belongs to. An answer for an earlier open is dropped, so a slow
/// calendar cannot paint last month over this one.
static OPEN: AtomicU64 = AtomicU64::new(0);

/// A fresh open: the date and the month now, the events when the calendar answers.
pub(super) fn refresh_on_open(ui: &App) {
    let now = Local::now();
    let today = now.date_naive();
    let state = ui.global::<TodayState>();
    state.set_weekday(now.format("%A").to_string().into());
    state.set_date_line(now.format("%-d %B %Y").to_string().into());
    state.set_month_title(now.format("%B %Y").to_string().into());
    let first = week_start();
    state.set_week_starts_monday(first == WeekStart::Monday);
    state.set_days(days_model(today, &[], first));
    state.set_events_state("loading".into());
    state.set_events(ModelRc::default());

    let open = OPEN.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("yos-today-calendar".into()).spawn(move || {
        let answer = fetch_month(today);
        let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), move |ui| {
            if OPEN.load(Ordering::SeqCst) != open {
                return;
            }
            let state = ui.global::<TodayState>();
            match answer {
                Ok(events) => {
                    state.set_days(days_model(today, &events, first));
                    state.set_events(ModelRc::new(VecModel::from(
                        todays_events(&events, today)
                            .into_iter()
                            .map(|(title, time_text)| TodayEvent { title: title.into(), time_text: time_text.into() })
                            .collect::<Vec<_>>(),
                    )));
                    state.set_events_state("ok".into());
                }
                Err(why) => {
                    tracing::warn!(%why, "Today could not read the calendar");
                    state.set_events_state("unavailable".into());
                }
            }
        });
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "Today could not start its calendar read");
        ui.global::<TodayState>().set_events_state("unavailable".into());
    }
}

/// The month's events, from the calendar service. Runs on a worker.
fn fetch_month(today: NaiveDate) -> Result<Vec<CalendarEvent>, String> {
    let first = today.with_day(1).ok_or("no first of the month")?;
    let last = month_last(today);
    let client = yantrik_app_runtime::service::client("calendar")?.with_timeout(CALENDAR_TIMEOUT);
    let params = EventsParams {
        start_date: format!("{}T00:00:00", first.format("%Y-%m-%d")),
        end_date: format!("{}T23:59:59", last.format("%Y-%m-%d")),
    };
    let reply = client
        .call(method::EVENTS, serde_json::to_value(params).map_err(|e| e.to_string())?)
        .map_err(|e| e.message)?;
    serde_json::from_value(reply).map_err(|e| e.to_string())
}

fn month_last(day: NaiveDate) -> NaiveDate {
    let (y, m) = if day.month() == 12 { (day.year() + 1, 1) } else { (day.year(), day.month() + 1) };
    NaiveDate::from_ymd_opt(y, m, 1).and_then(|d| d.pred_opt()).unwrap_or(day)
}

/// The first day of the week: the settings file's `week_start`, else the locale's. Read where the
/// grid is built, because it is one small file and the panel opens on a click, not on a timer.
fn week_start() -> WeekStart {
    let text = std::fs::read_to_string(yantrik_app_runtime::theme::settings_path()).unwrap_or_default();
    WeekStart::system(&text)
}

/// The grid for `today`'s month, with a dot under each day that has an event starting on it.
fn days_model(today: NaiveDate, events: &[CalendarEvent], first: WeekStart) -> ModelRc<CalendarDay> {
    let counts = |d: u32| {
        let prefix = format!("{:04}-{:02}-{:02}", today.year(), today.month(), d);
        events.iter().filter(|e| e.start.starts_with(&prefix)).count() as i32
    };
    ModelRc::new(VecModel::from(
        month_grid(today.year(), today.month(), &counts, Some(today), first)
            .into_iter()
            .map(|c| CalendarDay {
                day_number: c.day as i32,
                is_today: c.is_today,
                is_selected: false,
                is_current_month: c.is_current_month,
                has_events: c.event_count > 0,
                event_count: c.event_count,
                // The compact grid names no events: dots only.
                lines: Default::default(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// Today's events as `(title, when)`: all-day ones first, then by start time.
pub(crate) fn todays_events(events: &[CalendarEvent], today: NaiveDate) -> Vec<(String, String)> {
    let prefix = today.format("%Y-%m-%d").to_string();
    let mut mine: Vec<&CalendarEvent> = events.iter().filter(|e| e.start.starts_with(&prefix)).collect();
    mine.sort_by(|a, b| (!a.is_all_day, &a.start).cmp(&(!b.is_all_day, &b.start)));
    mine.into_iter().map(|e| (e.title.clone(), when(e))).collect()
}

/// When an event runs, as a person reads it: "All day", or "09:30 – 10:00". Hours and minutes; the
/// store keeps seconds because it keeps ISO timestamps, and nobody reads their day in them.
fn when(event: &CalendarEvent) -> String {
    if event.is_all_day {
        return "All day".to_string();
    }
    let clock = |iso: &str| iso.split('T').nth(1).unwrap_or("").split(':').take(2).collect::<Vec<_>>().join(":");
    let (start, end) = (clock(&event.start), clock(&event.end));
    // An end on another day is not "10:00" today, so it is left off rather than shown wrong.
    if end.is_empty() || event.end.get(..10) != event.start.get(..10) {
        start
    } else {
        format!("{start} – {end}")
    }
}

// ── The desk's next rows (S18) ─────────────────────────────────────────────────────────────────
// Today's events through a week on, read on change and at each minute on a worker, kept
// here, and drawn under the sentence by `repaint_desk`. `None` is no calendar: no rows at all.

/// How many rows the desk shows.
const DESK_ROWS: usize = 3;

/// One row as the desk draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeskRow {
    pub title: String,
    pub when: String,
    pub minute: i32,
    pub tomorrow: bool,
    /// A prepared folder exists for it: the gold line.
    pub prepared: bool,
}

static DESK_EVENTS: Mutex<Option<Vec<CalendarEvent>>> = Mutex::new(None);
static DESK_DRAWN: Mutex<Vec<DeskRow>> = Mutex::new(Vec::new());
static DESK_READING: AtomicBool = AtomicBool::new(false);
static DESK_DIRTY: AtomicBool = AtomicBool::new(false);

/// The next rows from `events`: the person's own, not yet started, today or tomorrow, soonest
/// first, never the event the sentence is about (by its card id, else by its name), at most three.
/// `prepared` holds the `card_item_id` of every event with a prepared folder.
pub(crate) fn desk_rows(events: &[CalendarEvent], now: NaiveDateTime, subject_event: &str, subject_thing: &str, prepared: &HashSet<String>) -> Vec<DeskRow> {
    let today = now.date();
    let mut next: Vec<(NaiveDateTime, &CalendarEvent)> = events
        .iter()
        .filter(|e| !e.is_all_day)
        .filter_map(|e| parse_start(&e.start).map(|t| (t, e)))
        .filter(|(t, _)| *t >= now && (t.date() - today).num_days() <= 1)
        .collect();
    next.sort_by_key(|(t, _)| *t);
    next.into_iter()
        .filter(|(_, e)| {
            let key = yantrik_ipc_contracts::notifications::prepared::card_item_id(&e.id);
            let is_subject = (!subject_event.is_empty() && key == subject_event)
                || (!subject_thing.is_empty() && crate::one_line::shorten(&e.title) == subject_thing);
            !is_subject
        })
        .take(DESK_ROWS)
        .map(|(t, e)| DeskRow {
            title: e.title.clone(),
            when: t.format("%H:%M").to_string(),
            minute: super::bridge::minute_of_day(t.hour(), t.minute()),
            tomorrow: t.date() != today,
            prepared: prepared.contains(&yantrik_ipc_contracts::notifications::prepared::card_item_id(&e.id)),
        })
        .collect()
}

pub(super) fn parse_start(iso: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M:%S").or_else(|_| NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M")).ok()
}

/// What the river says of the calendar now, for the desktop's one line (`one_line::compose_with`). `None` is no calendar.
/// The rule is `yantrik_river`'s, through `yantrik_resident_wire::shell::greeting`; nothing is decided here.
pub(crate) fn greeting_now() -> Option<yantrik_resident_wire::shell::Greeting> {
    use yantrik_resident_wire::shell::{greeting, GreetEvent};
    let guard = DESK_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    let events = guard.as_ref()?;
    let now = Local::now();
    let keys: Vec<String> = events.iter().map(|e| yantrik_ipc_contracts::notifications::prepared::card_item_id(&e.id)).collect();
    let read: Vec<GreetEvent> = events
        .iter()
        .zip(&keys)
        .map(|(e, key)| GreetEvent { key, title: &e.title, start: &e.start, end: &e.end, all_day: e.is_all_day })
        .collect();
    Some(greeting(&read, &now.format("%Y-%m-%d").to_string(), (now.hour() * 60 + now.minute()) as f32))
}

/// Read today's events through a week on, off the UI thread, then draw. At most one read at a time.
pub(super) fn refresh_desk(ui: &App) {
    // The clock tick moves the marker even if the previous calendar read is still in flight.
    let now = Local::now();
    ui.global::<DeskNextState>().set_now_minute(super::bridge::minute_of_day(now.hour(), now.minute()));
    if DESK_READING.swap(true, Ordering::SeqCst) {
        DESK_DIRTY.store(true, Ordering::SeqCst);
        return;
    }
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("yos-desk-calendar".into()).spawn(move || {
        changes::follow(&weak);
        let answer = fetch_days(Local::now().date_naive());
        // If starting the service created its directory, close the gap before the watch.
        let started = changes::follow(&weak);
        let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), move |ui| {
            DESK_READING.store(false, Ordering::SeqCst);
            // Never paint an older read over a write that landed while it was in flight.
            if DESK_DIRTY.swap(false, Ordering::SeqCst) || started {
                refresh_desk(&ui);
                return;
            }
            // A calendar that does not answer is no calendar: no rows and no empty box.
            *DESK_EVENTS.lock().unwrap_or_else(|e| e.into_inner()) = answer.ok();
            // The one line says what is so now ("Stand-up is on until 10:30."): it moves with the minute, as the rows do.
            super::for_you::repaint_line(&ui);
        });
    });
    if spawned.is_err() {
        DESK_READING.store(false, Ordering::SeqCst);
    }
}

/// How many days past today the desk's calendar read reaches.
const AHEAD_DAYS: u64 = 6;

/// The read's `(start_date, end_date)`: today 00:00 through the end of today + 6.
fn days_range(today: NaiveDate) -> (String, String) {
    let last = today.checked_add_days(chrono::Days::new(AHEAD_DAYS)).unwrap_or(today);
    (format!("{}T00:00:00", today.format("%Y-%m-%d")), format!("{}T23:59:59", last.format("%Y-%m-%d")))
}

pub(crate) fn fetch_days(today: NaiveDate) -> Result<Vec<CalendarEvent>, String> {
    // Today through today + 6: seven days, so no day read shares today's weekday. `desk_rows`
    // keeps its own one-day reach.
    let (start_date, end_date) = days_range(today);
    fetch_span(start_date, end_date)
}

/// The events from the first day through the last, both whole days (Resident reads from yesterday).
pub(crate) fn fetch_between(first: NaiveDate, last: NaiveDate) -> Result<Vec<CalendarEvent>, String> {
    fetch_span(format!("{}T00:00:00", first.format("%Y-%m-%d")), format!("{}T23:59:59", last.format("%Y-%m-%d")))
}

fn fetch_span(start_date: String, end_date: String) -> Result<Vec<CalendarEvent>, String> {
    let client = yantrik_app_runtime::service::client("calendar")?.with_timeout(CALENDAR_TIMEOUT);
    let params = EventsParams { start_date, end_date };
    let reply = client.call(method::EVENTS, serde_json::to_value(params).map_err(|e| e.to_string())?).map_err(|e| e.message)?;
    serde_json::from_value(reply).map_err(|e| e.to_string())
}

/// Draw the rows from what was last read, the sentence as it stands now and the prepared folders
/// the inbox knows. Cheap, and called again whenever the sentence changes; touches the model only
/// when the rows differ.
pub(super) fn repaint_desk(ui: &App) {
    use yantrik_ipc_contracts::notifications::notice::ActionKind;
    let one = ui.global::<OneLineState>();
    let (subject_event, subject_thing) = (one.get_event().to_string(), one.get_thing().to_string());
    let prepared: HashSet<String> = super::notifications::with_mirror(|m| {
        m.all()
            .filter_map(|n| {
                let c = n.notice.as_ref()?;
                let key = c.notice_id.strip_prefix("prepared:")?;
                c.more.iter().any(|a| a.kind == ActionKind::OpenFolder).then(|| yantrik_ipc_contracts::notifications::prepared::card_item_id(key))
            })
            .collect()
    })
    .unwrap_or_default();
    // The Bridge's horizon reads the same events: all of today's, nothing hidden (a no-op on Lake).
    // No calendar answer paints an empty horizon, never the last one drawn.
    super::bridge::paint_events(ui, DESK_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).as_deref(), Local::now().naive_local(), &prepared);
    let rows = match DESK_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(events) => desk_rows(events, Local::now().naive_local(), &subject_event, &subject_thing, &prepared),
        None => Vec::new(),
    };
    let mut drawn = DESK_DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    if *drawn == rows {
        return;
    }
    ui.global::<DeskNextState>().set_rows(ModelRc::new(VecModel::from(
        rows.iter()
            .map(|r| DeskNextRow { title: r.title.as_str().into(), when: r.when.as_str().into(), minute: r.minute, tomorrow: r.tomorrow, prepared: r.prepared })
            .collect::<Vec<_>>(),
    )));
    *drawn = rows;
}

/// The desk as `describe` says it with nothing drawn and no calendar: the shape, empty (#1708).
pub(crate) fn describe_desk_empty() -> serde_json::Value {
    desk_words(&[], false, &[], false, 0)
}

/// What `describe shell` says about the desk's rows: the words on them, so a check reads text and
/// not pixels. `mind` is whether a mind is asking: every title goes through `notice_title`.
/// `ahead` is the rows the desk draws (the first `ahead_drawn` of the list); `ahead_read` is the
/// length of the whole list.
pub(crate) fn describe_desk(mind: bool, ahead_drawn: usize) -> serde_json::Value {
    let drawn = DESK_DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let calendar = DESK_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    desk_words(&drawn, calendar, &super::bridge::drawn_ahead(), mind, ahead_drawn)
}

fn desk_words(drawn: &[DeskRow], calendar: bool, read: &[(String, String)], mind: bool, ahead_drawn: usize) -> serde_json::Value {
    let ahead_read = read.len();
    let title = |t: &str| crate::control_window_titles::notice_title(t, mind).0;
    serde_json::json!({
        "calendar": calendar,
        "ahead": read.iter().take(ahead_drawn).map(|(w, t)| serde_json::json!({ "when": w, "text": title(t) })).collect::<Vec<_>>(),
        "ahead_read": ahead_read,
        "next": drawn.iter().map(|r| serde_json::json!({ "title": title(&r.title), "when": r.when, "tomorrow": r.tomorrow, "prepared": r.prepared })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, start: &str, end: &str, all_day: bool) -> CalendarEvent {
        CalendarEvent {
            id: title.into(),
            title: title.into(),
            description: String::new(),
            start: start.into(),
            end: end.into(),
            is_all_day: all_day,
            location: None,
            attendees: Vec::new(),
            recurrence: None,
            calendar_id: "default".into(),
            remote_id: None,
            creator: None,
            reminder_minutes: 10,
        }
    }

    fn oct2() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 2).unwrap()
    }

    /// Only events that start today, all-day first and then in the order they happen.
    #[test]
    fn today_lists_its_own_events_in_the_order_they_happen() {
        let events = [
            event("Dentist", "2026-10-02T16:00:00", "2026-10-02T17:00:00", false),
            event("Tomorrow", "2026-10-03T09:00:00", "2026-10-03T10:00:00", false),
            event("Stand-up", "2026-10-02T09:30:00", "2026-10-02T09:45:00", false),
            event("Rent due", "2026-10-02T00:00:00", "2026-10-02T23:59:59", true),
        ];
        let got = todays_events(&events, oct2());
        let titles: Vec<&str> = got.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(titles, ["Rent due", "Stand-up", "Dentist"]);
        assert_eq!(got[0].1, "All day");
        assert_eq!(got[1].1, "09:30 – 09:45");
    }

    /// An event that ends on another day does not get an end time that belongs to that day.
    #[test]
    fn an_event_that_runs_past_midnight_shows_only_when_it_starts() {
        let night = event("Deploy", "2026-10-02T23:00:00", "2026-10-03T01:00:00", false);
        assert_eq!(when(&night), "23:00");
    }

    /// The grid's dots and the list are one count: a day with an event starting on it has a dot.
    #[test]
    fn the_grid_dots_the_days_events_start_on() {
        let events = [event("Stand-up", "2026-10-02T09:30:00", "2026-10-02T09:45:00", false)];
        let model = days_model(oct2(), &events, WeekStart::Sunday);
        let cells: Vec<CalendarDay> = slint::Model::iter(&model).collect();
        let with: Vec<i32> = cells.iter().filter(|c| c.has_events).map(|c| c.day_number).collect();
        assert_eq!(with, [2]);
        assert_eq!(cells.iter().filter(|c| c.is_today).count(), 1);
    }

    /// The Today grid takes the same week start as the Calendar app: 1 October 2026 is a
    /// Thursday, column 3 when the week starts on Monday and column 4 when it starts on Sunday.
    #[test]
    fn the_grid_starts_its_weeks_where_the_calendar_does() {
        let first_col = |first| {
            let model = days_model(oct2(), &[], first);
            slint::Model::iter(&model).position(|c| c.day_number == 1).unwrap()
        };
        assert_eq!((first_col(WeekStart::Sunday), first_col(WeekStart::Monday)), (4, 3));
    }

    #[test]
    fn the_last_day_of_a_month_is_found_across_a_year_end() {
        assert_eq!(month_last(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap()), NaiveDate::from_ymd_opt(2026, 12, 31).unwrap());
        assert_eq!(month_last(NaiveDate::from_ymd_opt(2028, 2, 1).unwrap()), NaiveDate::from_ymd_opt(2028, 2, 29).unwrap());
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        oct2().and_hms_opt(h, m, 0).unwrap()
    }

    fn day_events() -> Vec<CalendarEvent> {
        vec![
            event("Past", "2026-10-02T08:00:00", "2026-10-02T09:00:00", false),
            event("Stand-up", "2026-10-02T09:30:00", "2026-10-02T09:45:00", false),
            event("Design review", "2026-10-02T11:00:00", "2026-10-02T12:00:00", false),
            event("Dentist", "2026-10-02T16:00:00", "2026-10-02T17:00:00", false),
            event("Planning", "2026-10-03T09:00:00", "2026-10-03T10:00:00", false),
            event("Rent due", "2026-10-02T00:00:00", "2026-10-02T23:59:59", true),
            event("Later", "2026-10-04T09:00:00", "2026-10-04T10:00:00", false),
        ]
    }

    /// Three rows at most, soonest first, none already started, nothing all-day or past tomorrow.
    #[test]
    fn the_desk_shows_three_upcoming_rows_and_tomorrow_when_it_is() {
        let rows = desk_rows(&day_events(), at(9, 0), "", "", &HashSet::new());
        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Stand-up", "Design review", "Dentist"]);
        assert!(rows.iter().all(|r| !r.tomorrow && !r.prepared));
        let late = desk_rows(&day_events(), at(15, 0), "", "", &HashSet::new());
        assert_eq!(late.iter().map(|r| (r.title.as_str(), r.tomorrow)).collect::<Vec<_>>(), [("Dentist", false), ("Planning", true)]);
    }

    /// The sentence's own event is never a row, by its card id or by its name.
    #[test]
    fn the_sentences_subject_is_not_a_row() {
        let by_id = desk_rows(&day_events(), at(9, 0), "Stand-up", "", &HashSet::new());
        assert_eq!(by_id[0].title, "Design review");
        assert_eq!(by_id.iter().map(|r| r.minute).collect::<Vec<_>>(), [660, 960, 540]);
        assert!(by_id[2].tomorrow);
        let by_name = desk_rows(&day_events(), at(9, 0), "", "Design review", &HashSet::new());
        assert_eq!(by_name.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Stand-up", "Dentist", "Planning"]);
    }

    /// Only an event with a prepared folder gets the gold line.
    #[test]
    fn only_a_prepared_event_has_the_gold_line() {
        let prepared: HashSet<String> = ["Dentist".to_string()].into();
        let rows = desk_rows(&day_events(), at(9, 0), "", "", &prepared);
        assert_eq!(rows.iter().map(|r| r.prepared).collect::<Vec<_>>(), [false, false, true]);
    }

    /// A week in hand changes nothing the desk's rows say: an event three days out is no row.
    #[test]
    fn an_event_three_days_out_is_no_desk_row() {
        let base = desk_rows(&day_events(), at(9, 0), "", "", &HashSet::new());
        let mut more = day_events();
        more.push(event("Far", "2026-10-05T09:00:00", "2026-10-05T10:00:00", false));
        assert_eq!(desk_rows(&more, at(9, 0), "", "", &HashSet::new()), base);
        let late = desk_rows(&day_events(), at(15, 0), "", "", &HashSet::new());
        assert_eq!(desk_rows(&more, at(15, 0), "", "", &HashSet::new()), late);
    }

    /// No events: no rows.
    #[test]
    fn no_events_gives_no_rows() {
        assert!(desk_rows(&[], at(9, 0), "", "", &HashSet::new()).is_empty());
    }

    /// Seven days are read, today through today + 6: nothing on today + 7 is asked for.
    #[test]
    fn the_desk_reads_seven_days_not_eight() {
        let (start, end) = days_range(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
        assert_eq!(start, "2026-12-10T00:00:00");
        assert_eq!(end, "2026-12-16T23:59:59");
    }

    fn row(title: &str) -> DeskRow {
        DeskRow { title: title.into(), when: "09:00".into(), minute: 540, tomorrow: false, prepared: false }
    }

    /// A mind gets the judged form of a title that names a secret; the person's own `yos` the words.
    #[test]
    fn describe_judges_every_title_for_a_mind() {
        let drawn = [row("Review tokens.json")];
        let read = [("Fri 11 Dec \u{b7} 11:00".to_string(), "Rotate tokens.json".to_string())];
        let mind = desk_words(&drawn, true, &read, true, 1);
        assert_eq!(mind["next"][0]["title"], "a notification");
        assert_eq!(mind["ahead"][0]["text"], "a notification");
        let own = desk_words(&drawn, true, &read, false, 1);
        assert_eq!(own["next"][0]["title"], "Review tokens.json");
        assert_eq!(own["ahead"][0]["text"], "Rotate tokens.json");
    }

    /// `ahead` is what is drawn; `ahead_read` is the whole list.
    #[test]
    fn describe_reports_the_drawn_rows_and_the_count_read() {
        let read: Vec<(String, String)> = (0..4).map(|i| (format!("d{i}"), format!("T{i}"))).collect();
        let got = desk_words(&[], true, &read, false, 2);
        assert_eq!(got["ahead"].as_array().unwrap().len(), 2);
        assert_eq!(got["ahead"][1]["text"], "T1");
        assert_eq!(got["ahead_read"], 4);
        assert!(desk_words(&[], true, &read, false, 0)["ahead"].as_array().unwrap().is_empty());
        assert_eq!(desk_words(&[], true, &read, false, 0)["ahead_read"], 4);
    }

    /// The calendar is asked on a worker with a timeout, never on the UI thread.
    #[test]
    fn the_calendar_is_read_off_the_ui_thread_with_a_timeout() {
        let src = include_str!("today.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        let open = &code[code.find("pub(super) fn refresh_on_open").unwrap()..code.find("fn fetch_month").unwrap()];
        assert!(open.contains("std::thread::Builder"), "the read runs on a worker");
        assert!(open.contains("timer_census::upgrade("), "and is handed back to the UI thread");
        assert!(open.find("spawn").unwrap() < open.find("fetch_month(today)").unwrap(), "fetched inside the worker, not before it");
        assert!(code.contains("with_timeout(CALENDAR_TIMEOUT)"), "with the short timeout");
        assert!(!code.contains("Timer"), "Today runs no timer");
    }
}
