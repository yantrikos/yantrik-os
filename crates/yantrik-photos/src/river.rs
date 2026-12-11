//! The river: one bar a month, from the oldest picture to now.

use chrono::{Datelike, TimeZone};

use crate::rows::local_date;

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// What `jump` hands back: "2026-12".
    pub key: String,
    pub year: i32,
    pub month: u32,
    /// The month's first letter, and the year on a January ("2026").
    pub label: String,
    pub count: usize,
    /// The month's count over the busiest month's: 0 to 1.
    pub share: f32,
}

pub fn month_key(year: i32, month: u32) -> String {
    format!("{year:04}-{month:02}")
}

/// "2026-12" back to (2026, 12).
pub fn parse_key(key: &str) -> Option<(i32, u32)> {
    let (y, m) = key.split_once('-')?;
    let (y, m) = (y.parse().ok()?, m.parse().ok()?);
    (1..=12).contains(&m).then_some((y, m))
}

const LETTERS: [&str; 12] = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];

/// The bars for pictures taken at `times` (Unix seconds), oldest month first, up to the month of
/// `now`. Empty when there are no pictures.
pub fn river<Tz: TimeZone>(times: &[i64], now: i64, tz: &Tz) -> Vec<Bar> {
    let months: Vec<(i32, u32)> = times
        .iter()
        // A time from the future is a camera with the wrong clock: it is counted in this month.
        .map(|t| local_date(*t.min(&now), tz))
        .map(|d| (d.year(), d.month()))
        .collect();
    let (Some(first), Some(last)) = (months.iter().min().copied(), Some(local_date(now, tz)).map(|d| (d.year(), d.month()))) else {
        return Vec::new();
    };
    let ordinal = |(y, m): (i32, u32)| y * 12 + (m as i32 - 1);
    let (from, to) = (ordinal(first), ordinal(last));
    let mut counts = vec![0usize; (to - from + 1).max(0) as usize];
    for m in &months {
        if let Some(c) = counts.get_mut((ordinal(*m) - from) as usize) {
            *c += 1;
        }
    }
    let busiest = counts.iter().copied().max().unwrap_or(0).max(1);
    counts
        .into_iter()
        .enumerate()
        .map(|(i, count)| {
            let o = from + i as i32;
            let (year, month) = (o.div_euclid(12), o.rem_euclid(12) as u32 + 1);
            let label = if month == 1 { year.to_string() } else { LETTERS[month as usize - 1].to_string() };
            Bar { key: month_key(year, month), year, month, label, count, share: count as f32 / busiest as f32 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn t(y: i32, m: u32, d: u32) -> i64 {
        FixedOffset::east_opt(0).unwrap().with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap().timestamp()
    }

    #[test]
    fn a_bar_a_month_with_shares_of_the_busiest() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let times = [t(2026, 10, 1), t(2026, 10, 9), t(2026, 10, 20), t(2026, 10, 30), t(2026, 12, 2), t(2026, 12, 3)];
        let bars = river(&times, t(2026, 12, 10), &tz);
        let keys: Vec<&str> = bars.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["2026-10", "2026-11", "2026-12"], "an empty month in between is a bar");
        assert_eq!(bars.iter().map(|b| b.count).collect::<Vec<_>>(), [4, 0, 2]);
        assert_eq!(bars.iter().map(|b| b.share).collect::<Vec<_>>(), [1.0, 0.0, 0.5]);
        assert_eq!(bars.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["O", "N", "D"]);
    }

    #[test]
    fn a_january_carries_its_year_and_the_year_turns() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let bars = river(&[t(2025, 12, 31), t(2026, 1, 1)], t(2026, 2, 3), &tz);
        let labels: Vec<&str> = bars.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["D", "2026", "F"]);
        assert_eq!(bars[1].key, "2026-01");
    }

    #[test]
    fn no_pictures_no_river_and_a_wrong_clock_is_this_month() {
        let tz = FixedOffset::east_opt(0).unwrap();
        assert!(river(&[], t(2026, 12, 10), &tz).is_empty());
        let bars = river(&[t(2031, 1, 1)], t(2026, 12, 10), &tz);
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].key, "2026-12");
    }

    #[test]
    fn keys_round_trip() {
        assert_eq!(parse_key("2026-12"), Some((2026, 12)));
        assert_eq!(parse_key("2026-13"), None);
        assert_eq!(parse_key("x"), None);
    }
}
