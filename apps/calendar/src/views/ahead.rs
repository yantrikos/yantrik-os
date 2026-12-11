//! What is coming after the day shown, and what a month's cell says of its day.
//!
//! Pure, and in the ledger's order: the cell, the day column and "Ahead" list a day's events the
//! same way.

use chrono::{Datelike, NaiveDate};

use super::ledger::{order, place, Placed};
use super::{month_short, weekday_short};
use crate::events::CalEvent;

/// How many events a month's cell carries; the cell counts the rest from the day's event count.
pub const CELL_LINES: usize = 8;

/// One of the next events, with its day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ahead {
    /// "Tomorrow", "Sat 12 Dec"; empty when it is the same day as the row above.
    pub day: String,
    /// "11:00"; empty for an all-day event.
    pub time: String,
    pub title: String,
}

/// One event as a month's cell names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// "09:30"; empty for an all-day event.
    pub time: String,
    pub title: String,
}

fn time_of(p: &Placed<'_>) -> String {
    if p.timed() {
        p.start.format("%H:%M").to_string()
    } else {
        String::new()
    }
}

/// The next `most` events that start after `after`, in order. `today` words the day: "Tomorrow",
/// otherwise "Sat 12 Dec".
pub fn ahead(events: &[CalEvent], after: NaiveDate, today: NaiveDate, most: usize) -> Vec<Ahead> {
    let mut coming: Vec<Placed> = events.iter().filter_map(place).filter(|p| p.start.date() > after).collect();
    // By day first, then the ledger's order within it.
    coming.sort_by_key(|p| p.start.date());
    let mut out = Vec::new();
    let mut previous: Option<NaiveDate> = None;
    let mut index = 0;
    while index < coming.len() && out.len() < most {
        let day = coming[index].start.date();
        let end = coming[index..].iter().position(|p| p.start.date() != day).map_or(coming.len(), |n| index + n);
        order(&mut coming[index..end]);
        for p in &coming[index..end] {
            if out.len() == most {
                break;
            }
            let label = if previous == Some(day) { String::new() } else { day_words(day, today) };
            previous = Some(day);
            out.push(Ahead { day: label, time: time_of(p), title: p.event.title.clone() });
        }
        index = end;
    }
    out
}

fn day_words(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        1 => "Tomorrow".into(),
        _ => format!("{} {} {}", weekday_short(day), day.day(), month_short(day.month())),
    }
}

/// The events that start on `day`, in the ledger's order, as a cell names them: at most
/// [`CELL_LINES`].
pub fn month_lines(events: &[CalEvent], day: NaiveDate) -> Vec<Line> {
    let mut on: Vec<Placed> = events.iter().filter_map(place).filter(|p| p.start.date() == day).collect();
    order(&mut on);
    on.iter().take(CELL_LINES).map(|p| Line { time: time_of(p), title: p.event.title.clone() }).collect()
}
