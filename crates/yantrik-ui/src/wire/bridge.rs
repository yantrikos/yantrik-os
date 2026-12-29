//! The Bridge desk's facts (Scenes, step 1, #1612): `BridgeState`, filled from the sources the
//! rest of the shell already reads. Every mapping here is a pure function with a test; the few
//! functions that touch the UI only compare with what was last drawn and set the difference.
//!
//! Cost rule: with `desk == "lake"` nothing here reads anything. `now-minute` and `machine` ride
//! the clock's minute tick and the system poll that already run; `events` rides the desk's calendar
//! read; `left` and `made` are read when the desk is shown, on the minute tick while it is, and
//! after a Take back. No timer of its own.

use std::collections::HashSet;
use std::sync::Mutex;

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use slint::{ComponentHandle, ModelRc, VecModel};
use yantrik_ipc_contracts::calendar::CalendarEvent;

use crate::receipts::{self, Receipt, State};
use crate::{App, BridgeEvent, BridgeGauge, BridgeLine, BridgeState};

// ── Pure mappings ──────────────────────────────────────────────────────────────────────────────

/// Minutes after local midnight.
pub(crate) fn minute_of_day(hour: u32, minute: u32) -> i32 {
    (hour * 60 + minute) as i32
}

/// One timed event of today as the horizon draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Post {
    pub title: String,
    pub when: String,
    pub minute: i32,
    pub prepared: bool,
}

use super::today::parse_start;

/// Every timed event that starts today, in order: not capped, past ones kept, and the event the
/// sentence is about kept (on the horizon it is the gold post). All-day events are left out.
/// `prepared` holds the `card_item_id` of every event with a prepared folder.
pub(crate) fn posts(events: &[CalendarEvent], today: NaiveDate, prepared: &HashSet<String>) -> Vec<Post> {
    let mut mine: Vec<(NaiveDateTime, &CalendarEvent)> =
        events.iter().filter(|e| !e.is_all_day).filter_map(|e| parse_start(&e.start).map(|t| (t, e))).filter(|(t, _)| t.date() == today).collect();
    mine.sort_by_key(|(t, _)| *t);
    mine.into_iter()
        .map(|(t, e)| Post {
            title: e.title.clone(),
            when: t.format("%H:%M").to_string(),
            minute: minute_of_day(t.hour(), t.minute()),
            prepared: prepared.contains(&yantrik_ipc_contracts::notifications::prepared::card_item_id(&e.id)),
        })
        .collect()
}

/// How many days the desk's "ahead" list holds.
const AHEAD_ROWS: usize = 6;

/// The day as the bar's date writes it ("Fri 11 Dec", `app_context::current_date_short`'s shape;
/// that helper reads the clock, not a given day, so the same format is applied to the day).
fn day_words(day: NaiveDate) -> String {
    day.format("%a %-d %b").to_string()
}

/// The first timed row that is not today's: `"Tomorrow 11:00 Haircut"` for tomorrow, `"Sat 11:00
/// Haircut"` for a later day; empty when there is none. The desk reads today through today + 6,
/// so no day read shares today's weekday and the weekday alone is never ambiguous.
pub(crate) fn beyond(events: &[CalendarEvent], today: NaiveDate) -> String {
    let next = events.iter().filter(|e| !e.is_all_day).filter_map(|e| parse_start(&e.start).map(|t| (t, e))).filter(|(t, _)| t.date() > today).min_by_key(|(t, _)| *t);
    match next {
        None => String::new(),
        Some((t, e)) => {
            let day = if (t.date() - today).num_days() == 1 { "Tomorrow".to_string() } else { t.format("%a").to_string() };
            format!("{day} {} {}", t.format("%H:%M"), e.title)
        }
    }
}

/// The days after today as `(when, text)` rows, soonest first, at most six: `"Fri 11 Dec · 11:00"`,
/// `"Fri 11 Dec · all day"` (placed at the start of its day), `"Tomorrow · 11:00"` for tomorrow.
pub(crate) fn ahead(events: &[CalendarEvent], today: NaiveDate) -> Vec<(String, String)> {
    let mut later: Vec<(NaiveDateTime, &CalendarEvent)> = events
        .iter()
        .filter_map(|e| parse_start(&e.start).map(|t| if e.is_all_day { (t.date().and_hms_opt(0, 0, 0).unwrap_or(t), e) } else { (t, e) }))
        .filter(|(t, _)| t.date() > today)
        .collect();
    later.sort_by_key(|(t, _)| *t);
    later
        .into_iter()
        .take(AHEAD_ROWS)
        .map(|(t, e)| {
            let day = if (t.date() - today).num_days() == 1 { "Tomorrow".to_string() } else { day_words(t.date()) };
            let at = if e.is_all_day { "all day".to_string() } else { t.format("%H:%M").to_string() };
            (format!("{day} \u{b7} {at}"), e.title.clone())
        })
        .collect()
}

/// One gauge as the desk draws it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gauge {
    pub label: &'static str,
    pub value: String,
    pub level: f32,
}

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// `5.1` and `16`: a tenth of a GB, and none when it is whole.
fn gb(bytes: u64) -> String {
    let v = bytes as f64 / GB;
    if (v - v.round()).abs() < 0.05 { format!("{:.0}", v.round()) } else { format!("{v:.1}") }
}

/// The four gauges from the system poll's snapshot. `network` is the kind the bar shows ("Wi-Fi",
/// "Ethernet", "VPN") or "Offline"; it has no bar (`level` -1).
pub(crate) fn gauges(cpu_percent: f32, mem_used: u64, mem_total: u64, disk_total: u64, disk_available: u64, network: &str) -> Vec<Gauge> {
    let share = |part: u64, whole: u64| if whole == 0 { -1.0 } else { (part as f64 / whole as f64).clamp(0.0, 1.0) as f32 };
    let cpu = cpu_percent.clamp(0.0, 100.0);
    let memory = if mem_total == 0 { "\u{2014}".to_string() } else { format!("{} of {} GB", gb(mem_used), gb(mem_total)) };
    let disk = if disk_total == 0 { "\u{2014}".to_string() } else { format!("{} GB free", (disk_available as f64 / GB).floor()) };
    vec![
        Gauge { label: "Processor", value: format!("{}%", cpu.round() as i32), level: cpu / 100.0 },
        Gauge { label: "Memory", value: memory, level: share(mem_used, mem_total) },
        Gauge { label: "Disk", value: disk, level: share(disk_total.saturating_sub(disk_available), disk_total) },
        Gauge { label: "Network", value: network.to_string(), level: -1.0 },
    ]
}

/// What the lines below need of a receipt: plain fields, so they are tested without the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facts {
    pub id: String,
    pub unix: u64,
    pub app: String,
    pub action: String,
    pub label: Option<String>,
    pub state: State,
    pub can_take_back: bool,
}

pub(crate) fn facts(r: &Receipt) -> Facts {
    Facts {
        id: r.id.clone(),
        unix: r.unix,
        app: r.app.clone(),
        action: r.action.clone(),
        label: r.object.as_ref().map(|o| o.label.clone()).filter(|l| !l.trim().is_empty()),
        state: r.state,
        // The same test `control_receipts::shown` publishes as `can_take_back`.
        can_take_back: r.state == State::Done && r.take_back.is_some(),
    }
}

/// One line of "left this machine": what kind of thing, never to whom (counts, as `left_today`).
fn left_text(f: &Facts) -> String {
    match f.action.as_str() {
        "send_chat_message" => "A chat message left this machine".to_string(),
        "push_to_google" => "An event went to Google Calendar".to_string(),
        _ => "An email left this machine".to_string(),
    }
}

/// What Y made, as a receipt row's two lines: the thing by its own name, then what was done to it.
/// The name comes first because it is what the person knows it by, and the row is narrow: "Wrote
/// the note Pump questions" lost the name to an ellipsis on the test VM (10 Dec). With no name,
/// the first line says what was done and the second names the app.
pub(crate) fn made_words(f: &Facts) -> (String, String) {
    let (done, plain) = match (f.app.as_str(), f.action.as_str()) {
        ("calendar", "add_event") => ("Added this event", "Added an event"),
        ("calendar", "update_own_event") => ("Corrected this event", "Corrected an event"),
        ("notes", "new_note") => ("Wrote this note", "Wrote a note"),
        ("email", "compose") => ("Drafted this mail", "Drafted a mail"),
        _ => ("Made this", "Made something"),
    };
    match &f.label {
        Some(l) => (l.clone(), done.to_string()),
        None => (plain.to_string(), app_word(&f.app)),
    }
}

fn newest_first(mut v: Vec<Facts>) -> Vec<Facts> {
    v.sort_by(|a, b| b.unix.cmp(&a.unix));
    v
}

/// The lines for what left today, newest first: the same receipts `left_today` counts.
pub(crate) fn left_lines(all: &[Facts], clock: &dyn Fn(u64) -> String) -> Vec<Line> {
    let sent = all.iter().filter(|f| f.state == State::Sent || (f.state == State::TakenBack && receipts::is_send(&f.app, &f.action))).cloned().collect();
    newest_first(sent).iter().map(|f| (clock(f.unix), left_text(f), String::new(), String::new())).collect()
}

/// The app as a word, for a receipt row's second line.
pub(crate) fn app_word(app: &str) -> String {
    match app {
        "notes" => "Notes".to_string(),
        "calendar" => "Calendar".to_string(),
        "email" => "Mail".to_string(),
        other => {
            let mut c = other.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// The lines for what Y made today, newest first: `(when, text, undo)`, `undo` the receipt's id
/// when it can be taken back and empty when it cannot.
pub(crate) fn made_lines(all: &[Facts], clock: &dyn Fn(u64) -> String) -> Vec<Line> {
    let made = all.iter().filter(|f| f.state == State::Done && !receipts::makes_nothing(&f.app, &f.action)).cloned().collect();
    newest_first(made)
        .iter()
        .map(|f| {
            let (name, done) = made_words(f);
            (clock(f.unix), name, if f.can_take_back { f.id.clone() } else { String::new() }, done)
        })
        .collect()
}

fn local_clock(unix: u64) -> String {
    Local.timestamp_opt(unix as i64, 0).single().map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

// ── The UI side ────────────────────────────────────────────────────────────────────────────────

/// One line of a panel: `(when, text, undo, app)`.
pub(crate) type Line = (String, String, String, String);

#[derive(Default)]
struct Drawn {
    minute: Option<i32>,
    events: Option<Horizon>,
    machine: Vec<Gauge>,
    left: Option<Vec<Line>>,
    made: Option<Vec<Line>>,
}

/// What the desk draws of the calendar: the posts, `beyond`, and `ahead`.
pub(crate) type Horizon = (Vec<Post>, String, Vec<(String, String)>);

static DRAWN: Mutex<Option<Drawn>> = Mutex::new(None);

fn with_drawn<R>(f: impl FnOnce(&mut Drawn) -> R) -> R {
    let mut g = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Drawn::default))
}

fn is_bridge(ui: &App) -> bool {
    // The Bridge is not drawn in agent mode (`desktop.slint`), so nothing is read for it there.
    ui.get_desk().as_str() == "bridge" && !ui.get_agent_mode()
}

/// Whether the Bridge's desk is on the screen: the Bridge is the desk, and neither focus mode nor
/// agent mode has taken its place.
pub(crate) fn desk_drawn(desk: &str, focus_mode: bool, agent_mode: bool) -> bool {
    desk == "bridge" && !focus_mode && !agent_mode
}

/// How many AHEAD rows `describe shell` may list: the ones drawn, and 0 when the desk is not.
/// `ahead-drawn` keeps its last value once the desk is destroyed.
pub(crate) fn ahead_described(drawn: bool, ahead_drawn: i32) -> usize {
    if drawn { ahead_drawn.max(0) as usize } else { 0 }
}

/// What the person is told after a Take back, as a toast's `(summary, body)`. The toast keeps
/// ~96 characters, so a long answer keeps the sentence that matters and drops the other:
/// - taken back: the LAST part ("the copy in Google Calendar is still there; remove it there");
/// - not taken back: the FIRST sentence, which is the reason ("That note is not as it was made:
///   it was changed since"). On the test VM a refusal showed only "Check whether it is still
///   there; the receipt stays as it was", with the reason cut off (10 Dec).
pub(crate) fn take_back_words(outcome: &Result<String, String>) -> (String, String) {
    let (summary, text, taken) = match outcome {
        Ok(t) => ("Taken back", t.trim(), true),
        // The thing itself is gone and only the receipt could not be marked: not "Not taken back".
        Err(t) if t.trim_start().starts_with("It was taken back") => ("Taken back, with a problem", t.trim(), false),
        Err(t) => ("Not taken back", t.trim(), false),
    };
    let long = text.chars().count() > 96;
    let body = match (taken, long) {
        // The last sentence, split from the end: a label inside the first one may hold ". " itself.
        (true, true) => text.rsplit_once(". ").map_or(text, |(_, rest)| rest).to_string(),
        (false, true) => text.split_once(". ").map_or_else(|| text.to_string(), |(reason, _)| format!("{reason}.")),
        _ => text.to_string(),
    };
    (summary.to_string(), body)
}

fn lines_model(lines: &[Line]) -> ModelRc<BridgeLine> {
    ModelRc::new(VecModel::from(
        lines.iter().map(|(w, t, u, a)| BridgeLine { when: w.as_str().into(), text: t.as_str().into(), undo: u.as_str().into(), app: a.as_str().into() }).collect::<Vec<_>>(),
    ))
}

/// (2) `now-minute`, where the clock text is set: once a minute, and only when it changes.
pub(crate) fn paint_minute(ui: &App) {
    // On Lake nothing runs: no set, no read.
    if !is_bridge(ui) {
        return;
    }
    let now = Local::now();
    let m = minute_of_day(now.hour(), now.minute());
    if with_drawn(|d| d.minute.replace(m)) != Some(m) {
        ui.global::<BridgeState>().set_now_minute(m);
    }
    // The minute is also when the lines may have changed under the desk.
    refresh_lines(ui);
}

/// The desk changed: forget what was drawn, so the first paint of the new desk is not skipped.
pub(crate) fn forget_drawn() {
    with_drawn(|d| *d = Drawn::default());
}

/// The horizon for what the calendar answered; nothing at all when it did not.
pub(crate) fn horizon(events: Option<&[CalendarEvent]>, today: NaiveDate, prepared: &HashSet<String>) -> Horizon {
    match events {
        Some(e) => (posts(e, today, prepared), beyond(e, today), ahead(e, today)),
        None => (Vec::new(), String::new(), Vec::new()),
    }
}

/// (3) `events`, `beyond` and `ahead`, from the desk's calendar read. Called by `repaint_desk`.
/// `None` is a calendar that did not answer: an empty horizon and an empty `beyond`.
pub(crate) fn paint_events(ui: &App, events: Option<&[CalendarEvent]>, now: NaiveDateTime, prepared: &HashSet<String>) {
    if !is_bridge(ui) {
        return;
    }
    let next = horizon(events, now.date(), prepared);
    if with_drawn(|d| d.events.as_ref() == Some(&next)) {
        return;
    }
    let s = ui.global::<BridgeState>();
    s.set_events(ModelRc::new(VecModel::from(
        next.0.iter().map(|p| BridgeEvent { title: p.title.as_str().into(), when: p.when.as_str().into(), minute: p.minute, prepared: p.prepared }).collect::<Vec<_>>(),
    )));
    s.set_beyond(next.1.as_str().into());
    s.set_ahead(ModelRc::new(VecModel::from(
        next.2.iter().map(|(w, t)| BridgeLine { when: w.as_str().into(), text: t.as_str().into(), undo: "".into(), app: "".into() }).collect::<Vec<_>>(),
    )));
    with_drawn(|d| d.events = Some(next));
}

/// The `ahead` rows as drawn, `(when, text)`, for `describe shell`.
pub(crate) fn drawn_ahead() -> Vec<(String, String)> {
    with_drawn(|d| d.events.as_ref().map(|h| h.2.clone()).unwrap_or_default())
}

/// (4) `machine`, from the snapshot the system poll already took; set only when a shown text changes.
pub(crate) fn paint_machine(ui: &App, snap: &yantrik_os::SystemSnapshot) {
    // Five numbers kept so `shown` can paint before the next poll; no read, no allocation.
    *LAST_READING.lock().unwrap_or_else(|e| e.into_inner()) = Some((snap.cpu_usage_percent, snap.memory_used_bytes, snap.memory_total_bytes, snap.disk_total_bytes, snap.disk_available_bytes));
    paint_gauges(ui);
}

type Reading = (f32, u64, u64, u64, u64);
static LAST_READING: Mutex<Option<Reading>> = Mutex::new(None);

/// The desk was just shown: the last reading, not the next poll.
fn repaint_machine(ui: &App) {
    paint_gauges(ui);
}

fn paint_gauges(ui: &App) {
    if !is_bridge(ui) {
        return;
    }
    let Some((cpu, used, total, disk_total, disk_free)) = *LAST_READING.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    let net = if ui.get_network_online() { ui.get_network_label().to_string() } else { "Offline".to_string() };
    let g = gauges(cpu, used, total, disk_total, disk_free, &net);
    if with_drawn(|d| d.machine.iter().map(|x| (x.label, &x.value)).eq(g.iter().map(|x| (x.label, &x.value)))) {
        return;
    }
    ui.global::<BridgeState>().set_machine(ModelRc::new(VecModel::from(
        g.iter().map(|x| BridgeGauge { label: x.label.into(), value: x.value.as_str().into(), level: x.level }).collect::<Vec<_>>(),
    )));
    with_drawn(|d| d.machine = g);
}

/// (5) and (6): read today's receipts on a worker, map them, set what differs on the UI thread.
pub(crate) fn refresh_lines(ui: &App) {
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("yos-bridge-receipts".into()).spawn(move || {
        let all: Vec<Facts> = receipts::since(crate::control_receipts::day_start()).iter().map(facts).collect();
        let (left, made) = (left_lines(&all, &local_clock), made_lines(&all, &local_clock));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let s = ui.global::<BridgeState>();
            if with_drawn(|d| d.left.as_ref() != Some(&left)) {
                s.set_left(lines_model(&left));
                with_drawn(|d| d.left = Some(left));
            }
            if with_drawn(|d| d.made.as_ref() != Some(&made)) {
                s.set_made(lines_model(&made));
                with_drawn(|d| d.made = Some(made));
            }
        });
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "The Bridge could not start its receipts read");
    }
}

/// The desk was just shown: now-minute, the lines, the events from what the desk last read.
pub(crate) fn shown(ui: &App) {
    paint_minute(ui);
    refresh_lines(ui);
    super::today::refresh_desk(ui);
    repaint_machine(ui);
}

/// (6) and (7): the desk's callbacks.
pub(crate) fn wire(ui: &App) {
    let s = ui.global::<BridgeState>();
    let weak = ui.as_weak();
    // The same function the `take_back` action calls, on a worker, as the person's own press.
    s.on_take_back(move |id| {
        let (id, weak) = (id.to_string(), weak.clone());
        if id.is_empty() {
            return;
        }
        let _ = std::thread::Builder::new().name("yos-bridge-take-back".into()).spawn(move || {
            let outcome = crate::control_receipts::take_back_now(&id);
            if let Err(why) = &outcome {
                tracing::warn!(%why, "Take back from the Bridge was refused");
            }
            let (summary, body) = take_back_words(&outcome);
            // The words are the person's: "the copy in Google Calendar is still there" is one.
            let _ = weak.upgrade_in_event_loop(move |ui| {
                super::toast::local(&ui.as_weak(), "Desktop", &summary, &body, 1);
                refresh_lines(&ui);
            });
        });
    });
    // No Receipts screen and no "left this machine" screen exist in the shell yet: nothing to open.
    s.on_open_receipts(|| tracing::info!("The Bridge asked for the receipts screen; there is none yet"));
    s.on_open_left(|| tracing::info!("The Bridge asked for the left-this-machine screen; there is none yet"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_lists_ahead_only_while_the_desk_is_drawn() {
        assert!(desk_drawn("bridge", false, false));
        assert!(!desk_drawn("bridge", true, false));
        assert!(!desk_drawn("bridge", false, true));
        assert!(!desk_drawn("lake", false, false));
        assert_eq!(ahead_described(true, 3), 3);
        assert_eq!(ahead_described(true, -1), 0);
        assert_eq!(ahead_described(false, 3), 0);
    }

    fn ev(id: &str, title: &str, start: &str, all_day: bool) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: title.into(),
            description: String::new(),
            start: start.into(),
            end: start.into(),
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

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()
    }

    #[test]
    fn the_minute_of_the_day() {
        assert_eq!(minute_of_day(0, 0), 0);
        assert_eq!(minute_of_day(9, 30), 570);
        assert_eq!(minute_of_day(23, 59), 1439);
    }

    #[test]
    fn events_are_todays_timed_ones_in_order_with_nothing_capped_or_left_out() {
        let events = [
            ev("e5", "Late", "2026-12-10T21:00:00", false),
            ev("e1", "Stand-up", "2026-12-10T09:30:00", false),
            ev("e2", "Rent due", "2026-12-10T00:00:00", true),
            ev("e3", "Haircut", "2026-12-11T11:00:00", false),
            ev("e4", "Lunch", "2026-12-10T12:00:00", false),
            ev("e6", "Review", "2026-12-10T15:00:00", false),
        ];
        let prepared: HashSet<String> = [yantrik_ipc_contracts::notifications::prepared::card_item_id("e4")].into();
        let got = posts(&events, day(), &prepared);
        assert_eq!(got.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Stand-up", "Lunch", "Review", "Late"], "four rows: not capped at three, all-day and tomorrow out");
        assert_eq!((got[0].when.as_str(), got[0].minute), ("09:30", 570));
        assert_eq!(got.iter().map(|p| p.prepared).collect::<Vec<_>>(), [false, true, false, false]);
    }

    #[test]
    fn the_event_the_sentence_is_about_stays_a_post() {
        // `posts` takes no subject: the row the desk's "next" list hides is the horizon's gold post.
        let got = posts(&[ev("e1", "Dentist", "2026-12-10T16:00:00", false)], day(), &HashSet::new());
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn beyond_is_the_first_row_that_is_not_todays() {
        let events = [ev("a", "Later", "2026-12-11T15:00:00", false), ev("b", "Haircut", "2026-12-11T11:00:00", false), ev("c", "Today", "2026-12-10T10:00:00", false), ev("d", "Holiday", "2026-12-11T00:00:00", true)];
        assert_eq!(beyond(&events, day()), "Tomorrow 11:00 Haircut");
        assert_eq!(beyond(&[ev("c", "Today", "2026-12-10T10:00:00", false)], day()), "");
        assert_eq!(beyond(&[], day()), "");
    }

    #[test]
    fn ahead_is_the_later_days_soonest_first_without_today() {
        let events = [
            ev("a", "Later", "2026-12-12T09:00:00", false),
            ev("b", "Today", "2026-12-10T10:00:00", false),
            ev("c", "Haircut", "2026-12-11T11:00:00", false),
            ev("d", "Today all day", "2026-12-10T00:00:00", true),
        ];
        let got = ahead(&events, day());
        assert_eq!(got, [("Tomorrow \u{b7} 11:00".to_string(), "Haircut".to_string()), ("Sat 12 Dec \u{b7} 09:00".to_string(), "Later".to_string())]);
        assert!(ahead(&[], day()).is_empty());
    }

    #[test]
    fn an_all_day_event_leads_its_day() {
        let events = [ev("a", "Standup", "2026-12-11T08:00:00", false), ev("b", "Holiday", "2026-12-11T00:00:00", true), ev("c", "Trip", "2026-12-11T14:30:00", true)];
        let got = ahead(&events, day());
        assert_eq!(got.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["Holiday", "Trip", "Standup"]);
        assert_eq!(got[0].0, "Tomorrow \u{b7} all day");
        let far = ahead(&[ev("d", "Conf", "2026-12-18T00:00:00", true)], day());
        assert_eq!(far[0].0, "Fri 18 Dec \u{b7} all day");
    }

    #[test]
    fn ahead_holds_at_most_six() {
        let events: Vec<CalendarEvent> = (0..9).map(|i| ev(&format!("e{i}"), &format!("T{i}"), &format!("2026-12-{:02}T09:00:00", 11 + i), false)).collect();
        let got = ahead(&events, day());
        assert_eq!(got.len(), 6);
        assert_eq!(got[5].1, "T5");
    }

    #[test]
    fn beyond_names_a_day_past_tomorrow() {
        assert_eq!(beyond(&[ev("a", "Haircut", "2026-12-12T11:00:00", false)], day()), "Sat 11:00 Haircut");
        assert_eq!(beyond(&[ev("a", "Haircut", "2026-12-11T11:00:00", false)], day()), "Tomorrow 11:00 Haircut");
    }

    #[test]
    fn the_last_day_read_is_worded_with_its_weekday_and_is_not_todays() {
        // Today is Thu 10 Dec: today + 6 is Wed 16 Dec, a weekday no earlier day read has.
        let got = beyond(&[ev("a", "Haircut", "2026-12-16T11:00:00", false)], day());
        assert_eq!(got, "Wed 11:00 Haircut");
        assert!(!got.starts_with("Thu"));
    }

    #[test]
    fn no_calendar_answer_is_an_empty_horizon() {
        let events = [ev("e1", "Stand-up", "2026-12-10T09:30:00", false), ev("e3", "Haircut", "2026-12-11T11:00:00", false)];
        let none = HashSet::new();
        assert_eq!(horizon(None, day(), &none), (Vec::new(), String::new(), Vec::new()));
        let some = horizon(Some(&events), day(), &none);
        assert_eq!(some.0.len(), 1);
        assert_eq!(some.1, "Tomorrow 11:00 Haircut");
        assert_eq!(horizon(Some(&[]), day(), &none), (Vec::new(), String::new(), Vec::new()));
    }

    #[test]
    fn what_take_back_says_reaches_the_person_with_the_google_warning_last() {
        let long = "Removed here: Wrote the note \u{201c}Quarterly planning for the whole team\u{201d}. The copy in Google Calendar is still there; remove it there.".to_string();
        let (s, b) = take_back_words(&Ok(long));
        assert_eq!(s, "Taken back");
        assert!(b.starts_with("The copy in Google Calendar is still there"), "{b}");
        assert_eq!(take_back_words(&Ok("Removed here: A note.".into())).1, "Removed here: A note.");
        let (s, b) = take_back_words(&Err("That is being taken back now".into()));
        assert_eq!((s.as_str(), b.as_str()), ("Not taken back", "That is being taken back now"));
        // A long refusal keeps its reason, the first sentence.
        let refused = "That note is not as it was made: it was changed since, or this is not a take-back this app made, so it was left where it is. Check whether it is still there; the receipt stays as it was.";
        let (s, b) = take_back_words(&Err(refused.into()));
        assert_eq!(s, "Not taken back");
        assert!(b.starts_with("That note is not as it was made") && b.ends_with("left where it is."), "{b}");
        // A label with ". " inside it does not cut a long success in the wrong place.
        let dotted = "Removed here: the event \u{201c}Dr. Rao, 3 p.m. check\u{201d} from the calendar on this machine and from its list. The copy in Google Calendar is still there; remove it there.";
        let (_, b) = take_back_words(&Ok(dotted.into()));
        assert_eq!(b, "The copy in Google Calendar is still there; remove it there.");
        // Taken back, but the receipt could not be marked: the heading does not say "Not taken back".
        let (s, _) = take_back_words(&Err("It was taken back, but the receipt could not be marked.".into()));
        assert_eq!(s, "Taken back, with a problem");
    }

    #[test]
    fn the_gauges_read_as_the_desk_shows_them() {
        let gb = |n: f64| (n * GB) as u64;
        let g = gauges(12.4, gb(5.1), gb(16.0), gb(500.0), gb(212.6), "Wi-Fi");
        assert_eq!(g.iter().map(|x| x.label).collect::<Vec<_>>(), ["Processor", "Memory", "Disk", "Network"]);
        assert_eq!(g[0].value, "12%");
        assert!((g[0].level - 0.124).abs() < 1e-6);
        assert_eq!(g[1].value, "5.1 of 16 GB");
        assert!((g[1].level - 5.1 / 16.0).abs() < 1e-3);
        assert_eq!(g[2].value, "212 GB free");
        assert!((g[2].level - (500.0 - 212.6) / 500.0).abs() < 1e-3, "used share");
        assert_eq!((g[3].value.as_str(), g[3].level), ("Wi-Fi", -1.0));
        // Nothing measured yet: a dash and no bar, never a made-up number.
        let none = gauges(0.0, 0, 0, 0, 0, "Offline");
        assert_eq!((none[1].value.as_str(), none[1].level), ("\u{2014}", -1.0));
        assert_eq!((none[2].value.as_str(), none[2].level), ("\u{2014}", -1.0));
    }

    fn fact(id: &str, unix: u64, app: &str, action: &str, state: State, can: bool) -> Facts {
        Facts { id: id.into(), unix, app: app.into(), action: action.into(), label: Some("Plan".into()), state, can_take_back: can }
    }

    fn clock(unix: u64) -> String {
        format!("{:02}:{:02}", unix / 3600 % 24, unix / 60 % 60)
    }

    #[test]
    fn made_is_newest_first_and_undo_is_empty_when_it_cannot_be_taken_back() {
        let all = [
            fact("old", 9 * 3600, "notes", "new_note", State::Done, true),
            fact("new", 14 * 3600 + 120, "calendar", "add_event", State::Done, true),
            fact("stuck", 11 * 3600, "email", "compose", State::Done, false),
            fact("sent", 12 * 3600, "email", "send", State::Sent, false),
            fact("back", 13 * 3600, "notes", "new_note", State::TakenBack, false),
        ];
        let got = made_lines(&all, &clock);
        assert_eq!(got.iter().map(|l| l.2.as_str()).collect::<Vec<_>>(), ["new", "", "old"]);
        assert_eq!(got.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["14:02", "11:00", "09:00"]);
        assert_eq!(got[0].1, "Plan", "the thing by its name");
        assert_eq!(got[1].2, "", "no take-back, no undo");
        assert_eq!(got.iter().map(|l| l.3.as_str()).collect::<Vec<_>>(), ["Added this event", "Drafted this mail", "Wrote this note"], "what was done to it");
        // With no name, the first line says what was done and the second names the app.
        let mut nameless = fact("n", 15 * 3600, "notes", "new_note", State::Done, true);
        nameless.label = None;
        let got = made_lines(&[nameless], &clock);
        assert_eq!((got[0].1.as_str(), got[0].3.as_str()), ("Wrote a note", "Notes"));
    }

    /// A search or a page read makes nothing: no "Made something" line for its card.
    #[test]
    fn a_web_search_or_a_page_read_is_not_something_made() {
        let all = [
            fact("s", 9 * 3600, "shell", "web_search_question", State::Done, false),
            fact("p", 10 * 3600, "shell", "web_fetch_question", State::Done, false),
            fact("n", 11 * 3600, "notes", "new_note", State::Done, true),
            fact("x", 12 * 3600, "shell", "something_else", State::Done, false),
        ];
        let got = made_lines(&all, &clock);
        assert_eq!(got.iter().map(|l| l.2.as_str()).collect::<Vec<_>>(), ["", "n"], "only what was made, and the other shell action as before");
    }

    #[test]
    fn left_is_newest_first_counts_what_left_and_names_no_one() {
        let all = [
            fact("a", 8 * 3600, "shell", "send_mail", State::Sent, false),
            fact("b", 10 * 3600, "calendar", "push_to_google", State::Sent, false),
            fact("c", 9 * 3600, "notes", "new_note", State::Done, true),
            fact("d", 7 * 3600, "shell", "send_chat_message", State::Sent, false),
        ];
        let got = left_lines(&all, &clock);
        assert_eq!(got.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["10:00", "08:00", "07:00"]);
        assert_eq!(got[0].1, "An event went to Google Calendar");
        assert_eq!(got[1].1, "An email left this machine");
        assert_eq!(got[2].1, "A chat message left this machine");
        assert!(got.iter().all(|l| l.2.is_empty()), "what left cannot be taken back");
    }
}
