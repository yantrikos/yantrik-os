//! The hour the time grids open on.

use chrono::{NaiveTime, Timelike};

use super::TimeEvent;

/// The latest hour a grid opens on: the working day starts here at the latest, whatever the
/// events are.
pub const LATEST_OPEN: i32 = 8;

/// The hour to open a grid at: an hour before the earliest thing in view, floored at midnight and
/// never later than [`LATEST_OPEN`]. "The earliest thing" is the start of a block, and `now` when
/// today is in view (`None` otherwise). Nothing in view opens at 08:00.
pub fn open_hour(blocks: &[TimeEvent], now: Option<NaiveTime>) -> i32 {
    let earliest = blocks
        .iter()
        .map(|b| b.start_hour * 60 + b.start_min)
        .chain(now.map(|t| (t.hour() * 60 + t.minute()) as i32))
        .min();
    match earliest {
        Some(minutes) => ((minutes - 60).max(0) / 60).min(LATEST_OPEN),
        None => LATEST_OPEN,
    }
}
