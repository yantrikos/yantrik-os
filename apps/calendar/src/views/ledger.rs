//! The day as a ledger: the events of one day in time order, the free time between them, what
//! overlaps, and where "now" falls.
//!
//! Pure, and the one place these facts are worked out. The window draws the rows, `describe`
//! reads the free time and the overlaps, and the month's cells and the "Ahead" list take their
//! order from here, so the screen and a Mind cannot be told two different things about one day.
//! Nothing in it is a model's sentence: every word is built from the events in hand.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};

use super::{month_name, parse_datetime, weekday_long, weekday_short};
use crate::events::CalEvent;

/// A day with a start before this has free time ahead of its first event worth saying.
const DAY_BEGINS: (u32, u32) = (8, 0);
/// A day with an end before this has free time after its last event worth saying.
const DAY_ENDS: (u32, u32) = (21, 0);
/// The shortest gap between two events that is a row of its own.
const LEAST_GAP: i64 = 15;

/// What a row is. The numbers are `DayRow.kind` in `day_ledger.slint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Event = 0,
    Free = 1,
    Now = 2,
}

/// One row of the day, mirroring `DayRow`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// The store's id (an event); empty on free time and "now".
    pub id: String,
    /// Which event this is among the day's events, in the order shown: what the trash icon hands
    /// back. `-1` on free time and "now".
    pub index: i32,
    pub start: String,
    pub end: String,
    pub length: String,
    pub title: String,
    pub place: String,
    pub note: String,
    pub overlap: String,
    pub by_y: String,
    pub past: bool,
}

/// Free time as a Mind is told it: a span of the day, in minutes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub from: String,
    pub to: String,
    pub minutes: i64,
}

/// Two events that overlap, by their ids, and for how long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub a: String,
    pub b: String,
    pub minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    /// "Thursday 10 December", with the year when it is not this year's.
    pub title: String,
    /// "TODAY", "IN 6 DAYS".
    pub from_now: String,
    /// "5 events · 2 still to come · next in 40 min"; empty on a clear day.
    pub sum: String,
    pub rows: Vec<Row>,
    /// The day's free time between 08:00 and 21:00, from the same rules as the free rows, not
    /// split at "now".
    pub free: Vec<Gap>,
    pub overlaps: Vec<Clash>,
}

impl Ledger {
    /// The ids of the day's events in the order shown: row `n` of the trash icon is `ids()[n]`.
    pub fn ids(&self) -> Vec<&str> {
        self.rows.iter().filter(|r| r.kind == Kind::Event).map(|r| r.id.as_str()).collect()
    }
}

/// An event with its times read, for the day being laid out.
#[derive(Clone, Debug)]
pub(super) struct Placed<'a> {
    pub event: &'a CalEvent,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
}

impl Placed<'_> {
    pub fn timed(&self) -> bool {
        !self.event.is_all_day
    }
}

/// An event's times, or `None` when they cannot be read (such an event has no place on a day).
pub(super) fn place(event: &CalEvent) -> Option<Placed<'_>> {
    let start = parse_datetime(&event.start)?;
    let end = parse_datetime(&event.end).filter(|e| *e >= start).unwrap_or(start);
    Some(Placed { event, start, end })
}

/// The order a day lists its events in: all-day first, then by start, then end, then id.
pub(super) fn order(items: &mut [Placed<'_>]) {
    items.sort_by(|a, b| {
        (a.timed(), a.start, a.end, &a.event.id).cmp(&(b.timed(), b.start, b.end, &b.event.id))
    });
}

fn midnight(day: NaiveDate) -> NaiveDateTime {
    day.and_time(NaiveTime::MIN)
}

/// The events that are on `day`: an all-day event whose days include it, a timed one that runs
/// through any part of it (or is a moment inside it). In the order the ledger shows them.
pub(super) fn on_day(events: &[CalEvent], day: NaiveDate) -> Vec<Placed<'_>> {
    let (from, to) = (midnight(day), midnight(day + Duration::days(1)));
    let mut items: Vec<Placed> = events
        .iter()
        .filter_map(place)
        .filter(|p| {
            if p.event.is_all_day {
                p.start.date() <= day && day <= p.end.date()
            } else {
                p.start < to && (p.end > from || (p.start == p.end && p.start >= from))
            }
        })
        .collect();
    order(&mut items);
    items
}

/// The events that touch any of `from..=to`: they start before the end of `to` and end after the
/// start of `from` (an all-day one by its days), whichever day they start on. An event whose start
/// cannot be read is not among them, as it is on no day's ledger.
pub fn touching(events: &[CalEvent], from: NaiveDate, to: NaiveDate) -> Vec<CalEvent> {
    let (begin, finish) = (midnight(from), midnight(to + Duration::days(1)));
    events
        .iter()
        .filter(|e| {
            let Some(p) = place(e) else { return false };
            if e.is_all_day {
                p.start.date() <= to && from <= p.end.date()
            } else {
                p.start < finish && (p.end > begin || (p.start == p.end && p.start >= begin))
            }
        })
        .cloned()
        .collect()
}

/// The ids of the events on `day`, in the order the ledger shows them.
pub fn ids_on(events: &[CalEvent], day: NaiveDate) -> Vec<String> {
    on_day(events, day).into_iter().map(|p| p.event.id.clone()).collect()
}

/// "15 min", "1 h", "2 h 30".
pub fn length_text(minutes: i64) -> String {
    let minutes = minutes.max(0);
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m}"),
    }
}

fn clock(at: NaiveDateTime) -> String {
    at.format("%H:%M").to_string()
}

/// A time on `day`'s ledger: the clock, with the weekday when it is on another day.
fn clock_on(at: NaiveDateTime, day: NaiveDate) -> String {
    if at.date() == day {
        clock(at)
    } else {
        format!("{} {}", weekday_short(at.date()), clock(at))
    }
}

/// "Thursday 10 December", with the year when it is not `now`'s.
pub fn day_title(day: NaiveDate, now: NaiveDate) -> String {
    let base = format!("{} {} {}", weekday_long(day), day.day(), month_name(day.month()));
    if day.year() == now.year() {
        base
    } else {
        format!("{base} {}", day.year())
    }
}

/// Where `day` stands from `today`: "TODAY", "TOMORROW", "YESTERDAY", "IN 6 DAYS", "6 DAYS AGO".
pub fn from_now(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "TODAY".into(),
        1 => "TOMORROW".into(),
        -1 => "YESTERDAY".into(),
        n if n > 1 => format!("IN {n} DAYS"),
        n => format!("{} DAYS AGO", -n),
    }
}

/// The first line of an event's notes that says anything.
fn first_line(notes: &str) -> String {
    notes.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

/// "<name> added this" for an event a mind created (`agent <mind>:<conversation>`); empty for
/// anyone else.
fn added_by(creator: Option<&str>, mind_name: &dyn Fn(&str) -> String) -> String {
    let Some(rest) = creator.and_then(|c| c.trim().strip_prefix("agent ")) else {
        return String::new();
    };
    let mind = rest.split(':').next().unwrap_or_default().trim();
    let name = mind_name(mind);
    let name = name.trim();
    if name.is_empty() {
        "A mind added this".into()
    } else {
        format!("{name} added this")
    }
}

/// The minutes two timed events share inside `day`, `0` when they do not overlap there: for an
/// event cut at midnight, the part on the day shown.
fn shared(a: &Placed<'_>, b: &Placed<'_>, day: NaiveDate) -> i64 {
    let (from, to) = (midnight(day), midnight(day + Duration::days(1)));
    let (start, end) = (a.start.max(b.start).max(from), a.end.min(b.end).min(to));
    if a.start < b.end && b.start < a.end && start < end {
        (end - start).num_minutes()
    } else {
        0
    }
}

/// How the day's timed events overlap: for each, the others it overlaps with the minutes shared,
/// longest first. Indexed as `items`.
fn overlaps_of(items: &[Placed<'_>], day: NaiveDate) -> Vec<Vec<(usize, i64)>> {
    let mut all = vec![Vec::new(); items.len()];
    for (i, a) in items.iter().enumerate() {
        for (j, b) in items.iter().enumerate() {
            if i == j || !a.timed() || !b.timed() {
                continue;
            }
            let minutes = shared(a, b, day);
            if minutes > 0 {
                all[i].push((j, minutes));
            }
        }
        // Longest first; ties in the order shown.
        all[i].sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
    }
    all
}

fn overlap_words(others: &[(usize, i64)], items: &[Placed<'_>]) -> String {
    let Some(&(first, minutes)) = others.first() else {
        return String::new();
    };
    let mut text = format!("Overlaps {} by {}", items[first].event.title, length_text(minutes));
    if others.len() > 1 {
        text.push_str(&format!(", and {} more", others.len() - 1));
    }
    text
}

/// A stretch of free time inside the day, before it is split at "now".
struct Free {
    from: NaiveDateTime,
    to: NaiveDateTime,
    kind: FreeKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FreeKind {
    Before,
    Between,
    After,
}

/// The free time around and between the timed events, measured inside `day` against the latest
/// end so far, so an event inside a longer one makes no gap. A day with no timed event has none.
fn free_time(items: &[Placed<'_>], day: NaiveDate) -> Vec<(usize, Free)> {
    let (day_from, day_to) = (midnight(day), midnight(day + Duration::days(1)));
    let at = |(h, m): (u32, u32)| day.and_hms_opt(h, m, 0).unwrap_or(day_from);
    // The row the free time goes before: the index of the event that follows it.
    let mut out = Vec::new();
    let mut reach: Option<NaiveDateTime> = None;
    for (i, p) in items.iter().enumerate().filter(|(_, p)| p.timed()) {
        let (start, end) = (p.start.max(day_from), p.end.min(day_to));
        match reach {
            None if start > at(DAY_BEGINS) => {
                out.push((i, Free { from: day_from, to: start, kind: FreeKind::Before }));
            }
            Some(reached) if (start - reached).num_minutes() >= LEAST_GAP => {
                out.push((i, Free { from: reached, to: start, kind: FreeKind::Between }));
            }
            _ => {}
        }
        reach = Some(reach.map_or(end, |r| r.max(end)));
    }
    if let Some(reached) = reach.filter(|r| *r < at(DAY_ENDS)) {
        out.push((items.len(), Free { from: reached, to: at(DAY_ENDS).max(reached), kind: FreeKind::After }));
    }
    out
}

fn free_row(title: String, start: String, past: bool) -> Row {
    Row {
        kind: Kind::Free,
        id: String::new(),
        index: -1,
        start,
        end: String::new(),
        length: String::new(),
        title,
        place: String::new(),
        note: String::new(),
        overlap: String::new(),
        by_y: String::new(),
        past,
    }
}

fn now_row(now: NaiveDateTime) -> Row {
    let mut row = free_row(String::new(), clock(now), false);
    row.kind = Kind::Now;
    row
}

/// The day, laid out. `now` is the clock; `mind_name` says what a mind's id is called to the
/// person.
pub fn ledger(
    events: &[CalEvent],
    day: NaiveDate,
    now: NaiveDateTime,
    mind_name: impl Fn(&str) -> String,
) -> Ledger {
    // To the minute: the clock ticks just after a minute turns, so a `now` with seconds makes every
    // length counted from it a minute short ("39 min" for 40, "0 min" at a gap's start).
    let now = now.with_second(0).and_then(|n| n.with_nanosecond(0)).unwrap_or(now);
    let today = now.date();
    let items = on_day(events, day);
    let overlaps = overlaps_of(&items, day);
    let free = free_time(&items, day);
    let day_from = midnight(day);
    let ended = |at: NaiveDateTime| day < today || (day == today && at <= now);

    // The rows before "now" is placed: events and free time in order, each with when it begins.
    let mut rows: Vec<(NaiveDateTime, Vec<Row>)> = Vec::new();
    let mut next_free = free.iter().peekable();
    for slot in 0..=items.len() {
        while let Some((_, gap)) = next_free.next_if(|(before, _)| *before == slot) {
            rows.push((gap.from, free_rows(gap, day, now)));
        }
        let Some(p) = items.get(slot) else { break };
        let event = p.event;
        let started = if p.timed() { p.start.max(day_from) } else { day_from };
        let past = if p.timed() { ended(p.end) } else { day < today };
        let (start, end, length) = if p.timed() {
            let length = (p.end - p.start).num_minutes();
            (
                clock_on(p.start, day),
                if p.end > p.start { clock_on(p.end, day) } else { String::new() },
                if length > 0 { length_text(length) } else { String::new() },
            )
        } else {
            ("All day".to_string(), String::new(), String::new())
        };
        rows.push((
            started,
            vec![Row {
                kind: Kind::Event,
                id: event.id.clone(),
                index: slot as i32,
                start,
                end,
                length,
                title: event.title.clone(),
                place: event.place.clone().unwrap_or_default(),
                note: first_line(&event.notes),
                overlap: overlaps.get(slot).map(|o| overlap_words(o, &items)).unwrap_or_default(),
                by_y: added_by(event.creator.as_deref(), &mind_name),
                past,
            }],
        ));
    }

    // "Now": after every row that has started, before the first that has not. A free row that
    // contains it was split by `free_rows`, which left the line in it as a `Now` row.
    let mut out: Vec<Row> = Vec::new();
    let mut placed = day != today || rows.is_empty();
    for (begins, group) in rows {
        let has_now = group.iter().any(|r| r.kind == Kind::Now);
        if !placed && !has_now && begins > now {
            out.push(now_row(now));
            placed = true;
        }
        placed |= has_now;
        out.extend(group);
    }
    if !placed {
        out.push(now_row(now));
    }

    let day_events = items.len();
    let begins = day.and_hms_opt(DAY_BEGINS.0, DAY_BEGINS.1, 0).unwrap_or(day_from);
    Ledger {
        title: day_title(day, today),
        from_now: from_now(day, today),
        sum: sum_line(&items, day, now, day_events),
        rows: out,
        free: free
            .iter()
            .map(|(_, g)| {
                let from = g.from.max(begins);
                Gap { from: clock(from), to: clock(g.to), minutes: (g.to - from).num_minutes() }
            })
            .collect(),
        overlaps: overlaps
            .iter()
            .enumerate()
            .flat_map(|(i, others)| {
                let items = &items;
                others.iter().filter(move |(j, _)| *j > i).map(move |&(j, minutes)| Clash {
                    a: items[i].event.id.clone(),
                    b: items[j].event.id.clone(),
                    minutes,
                })
            })
            .collect(),
    }
}

/// The rows for one stretch of free time: one row, or on today when it contains `now`, the part
/// before, the "now" line and the part after.
fn free_rows(gap: &Free, day: NaiveDate, now: NaiveDateTime) -> Vec<Row> {
    let words = |to: NaiveDateTime| match gap.kind {
        FreeKind::Before => format!("Free until {}", clock(to)),
        FreeKind::Between => format!("Free · {}", length_text((to - gap.from).num_minutes())),
        FreeKind::After => format!("Free from {}", clock(gap.from)),
    };
    let start = match gap.kind {
        FreeKind::Before => String::new(),
        _ => clock(gap.from),
    };
    let today = now.date();
    if day < today {
        return vec![free_row(words(gap.to), start, true)];
    }
    if day > today || !(gap.from < now && now < gap.to) {
        return vec![free_row(words(gap.to), start, day == today && gap.to <= now)];
    }
    // Split at now. What came before is over; what is left counts from now.
    let mut rows = Vec::new();
    match gap.kind {
        // Nothing to say of the hours before the first event that already went by.
        FreeKind::Before => {}
        FreeKind::Between => rows.push(free_row(words(now), start, true)),
        FreeKind::After => rows.push(free_row(format!("Free · {}", length_text((now - gap.from).num_minutes())), start, true)),
    }
    rows.push(now_row(now));
    rows.push(match gap.kind {
        FreeKind::Before => free_row(words(gap.to), String::new(), false),
        FreeKind::Between => free_row(format!("Free · {}", length_text((gap.to - now).num_minutes())), clock(now), false),
        FreeKind::After => free_row(format!("Free from {}", clock(now)), clock(now), false),
    });
    rows
}

/// The line under the day's title.
fn sum_line(items: &[Placed<'_>], day: NaiveDate, now: NaiveDateTime, count: usize) -> String {
    if count == 0 {
        return String::new();
    }
    let mut parts = vec![if count == 1 { "1 event".to_string() } else { format!("{count} events") }];
    let timed: Vec<&Placed> = items.iter().filter(|p| p.timed()).collect();
    if day == now.date() {
        if !timed.is_empty() {
            let to_come: Vec<&&Placed> = timed.iter().filter(|p| p.start > now).collect();
            let running = timed.iter().find(|p| p.start <= now && now < p.end);
            if !to_come.is_empty() {
                parts.push(format!("{} still to come", to_come.len()));
            }
            if let Some(p) = running {
                parts.push(format!("now: {}", p.event.title));
            }
            match to_come.first() {
                Some(next) => parts.push(format!("next in {}", length_text((next.start - now).num_minutes()))),
                None if running.is_none() => parts.push("all done".into()),
                None => {}
            }
        }
    } else {
        let booked = booked_minutes(&timed, day);
        if booked > 0 {
            parts.push(format!("{} booked", length_text(booked)));
        }
    }
    parts.join(" · ")
}

/// The minutes of `day` the timed events cover, an overlap counted once.
fn booked_minutes(timed: &[&Placed<'_>], day: NaiveDate) -> i64 {
    let (from, to) = (midnight(day), midnight(day + Duration::days(1)));
    let mut spans: Vec<(NaiveDateTime, NaiveDateTime)> =
        timed.iter().map(|p| (p.start.max(from), p.end.min(to))).filter(|(s, e)| s < e).collect();
    spans.sort();
    let mut total = 0;
    let mut reached: Option<NaiveDateTime> = None;
    for (start, end) in spans {
        let from = reached.map_or(start, |r| r.max(start));
        if end > from {
            total += (end - from).num_minutes();
        }
        reached = Some(reached.map_or(end, |r| r.max(end)));
    }
    total
}

/// What a mind's id is called to the person: the name the Mind desk shows for it (its id, made
/// plain), with a capital. Empty when the id is not a plain name, and the row then says "A mind".
pub fn mind_called(id: &str) -> String {
    let name = yantrik_ipc_contracts::mind_desk::display_name(id);
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
