//! The machine's clock for the sentences of #1971, written once against any `chrono` zone: the shell gives it
//! `chrono::Local`, and the tests give it a real zone with real changes of the clocks. A time that does not exist
//! (the clocks go forward) or happens twice (they go back) is not one moment, and nothing is guessed for it.
//!
//! `chrono` can name a moment that is not one at the very edge of a change (it reports 02:00:00 on the night the clocks
//! go back as happening twice, though the first reading is the same instant as 01:00), so each moment it names is
//! checked by turning it back into a wall-clock time: only one that comes back as the time asked for counts.

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone};

use crate::Zone;

/// The moments `at` is in `tz`, each checked to read as `at` on the wall.
fn moments<Tz: TimeZone>(tz: &Tz, at: NaiveDateTime) -> Vec<DateTime<Tz>> {
    let named = tz.from_local_datetime(&at);
    [named.clone().earliest(), named.latest()]
        .into_iter()
        .flatten()
        .filter(|m| tz.from_utc_datetime(&m.naive_utc()).naive_local() == at)
        .fold(Vec::new(), |mut found: Vec<DateTime<Tz>>, m| {
            if !found.iter().any(|f| f.naive_utc() == m.naive_utc()) {
                found.push(m);
            }
            found
        })
}

/// How `at` stands in `tz` on its day.
pub fn zone_in<Tz: TimeZone>(tz: &Tz, at: NaiveDateTime) -> Zone {
    match moments(tz, at).len() {
        0 => Zone::Never,
        1 => Zone::One,
        _ => Zone::Twice,
    }
}

/// The wall-clock time `minutes` real minutes after `from` in `tz`, across a change of the clocks. `None` when `from`
/// is not one moment.
pub fn after_in<Tz: TimeZone>(tz: &Tz, from: NaiveDateTime, minutes: i64) -> Option<NaiveDateTime> {
    let [start] = <[DateTime<Tz>; 1]>::try_from(moments(tz, from)).ok()?;
    start.checked_add_signed(Duration::try_minutes(minutes)?).map(|t| t.naive_local())
}
