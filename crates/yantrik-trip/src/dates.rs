//! Days as whole numbers since 1970-01-01, and what is said of them. No clock: `now` is handed in.

use crate::{Day, Event};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const FULL: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// The day number of a calendar date (proleptic Gregorian).
pub fn date(y: i64, m: i64, d: i64) -> Day {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The calendar date of a day number: `(year, month, day)`.
pub fn civil(z: Day) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn valid(y: i64, m: i64, d: i64) -> bool {
    (1..=12).contains(&m) && d >= 1 && civil(date(y, m, d)) == (y, m, d)
}

/// The day of an ISO date or timestamp ("2027-02-10", "2027-02-10T09:00:00"); `None` for anything else.
pub fn parse_day(s: &str) -> Option<Day> {
    let b = s.trim().as_bytes();
    if b.len() < 10 || !(b[4] == b'-' && b[7] == b'-') || !b[..4].iter().chain(&b[5..7]).chain(&b[8..10]).all(u8::is_ascii_digit) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| std::str::from_utf8(&b[r]).ok()?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    valid(y, m, d).then(|| date(y, m, d))
}

/// A calendar entry from the service's own text. An entry that ends exactly at midnight ends the day before (an all-day
/// event is sent that way); an entry whose start cannot be read has no days, and is counted by whoever has it.
pub fn event_from(title: &str, location: &str, start: &str, end: &str, all_day: bool) -> Event {
    let first = parse_day(start);
    let last = parse_day(end).map(|e| {
        let at_midnight = end.trim().get(10..).is_some_and(|t| t.starts_with('T') && t[1..].starts_with("00:00"));
        if at_midnight && first.is_some_and(|f| e > f) { e - 1 } else { e }
    });
    let end = match (first, last) {
        (Some(f), Some(l)) => Some(l.max(f)),
        (Some(f), None) => Some(f),
        _ => None,
    };
    Event { title: title.into(), location: location.into(), start: first, end: end.filter(|_| first.is_some()), all_day }
}

/// "9 Jan", "9 to 13 Jan", "30 Jan to 2 Feb"; the years only when it crosses one.
pub fn say_range(a: Day, b: Day) -> String {
    let (y1, m1, d1) = civil(a);
    let (y2, m2, d2) = civil(b);
    let mon = |m: i64| MONTHS[(m - 1) as usize];
    if a == b {
        format!("{d1} {}", mon(m1))
    } else if y1 != y2 {
        format!("{d1} {} {y1} to {d2} {} {y2}", mon(m1), mon(m2))
    } else if m1 == m2 {
        format!("{d1} to {d2} {}", mon(m1))
    } else {
        format!("{d1} {} to {d2} {}", mon(m1), mon(m2))
    }
}

fn month_of(word: &str) -> Option<i64> {
    let w = word.to_lowercase();
    if w.len() < 3 {
        return None;
    }
    FULL.iter().position(|f| *f == w || (w.len() == 3 && f.starts_with(w.as_str())) || (w == "sept" && *f == "september")).map(|i| i as i64 + 1)
}

fn day_number(word: &str) -> Option<i64> {
    let t = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[t.len()..];
    if !(suffix.is_empty() || matches!(suffix.to_lowercase().as_str(), "st" | "nd" | "rd" | "th")) || t.is_empty() || t.len() > 2 {
        return None;
    }
    t.parse().ok().filter(|d| (1..=31).contains(d))
}

/// The days a text names, within `from..=to`: "2027-02-11", "13 Feb", "Feb 13th". A date with no year is read in the year
/// of the trip's first day, or of its last.
pub fn named_days(text: &str, from: Day, to: Day) -> Vec<Day> {
    let years = [civil(from).0, civil(to).0];
    let mut found: Vec<Day> = Vec::new();
    let mut keep = |y: i64, m: i64, d: i64| {
        if valid(y, m, d) {
            let day = date(y, m, d);
            if (from..=to).contains(&day) && !found.contains(&day) {
                found.push(day);
            }
        }
    };
    let chars: Vec<char> = text.chars().take(crate::names::MAX_CHARS).collect();
    // ISO dates.
    let mut i = 0;
    while i + 10 <= chars.len() {
        let w = &chars[i..i + 10];
        if w[4] == '-' && w[7] == '-' && w.iter().enumerate().all(|(k, c)| matches!(k, 4 | 7) || c.is_ascii_digit()) {
            let s: String = w.iter().collect();
            let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().unwrap_or(0);
            keep(n(0..4), n(5..7), n(8..10));
            i += 10;
        } else {
            i += 1;
        }
    }
    // "13 Feb", "13th February", "Feb 13".
    let words: Vec<String> = chars.split(|c| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect();
    for pair in words.windows(2) {
        let (day, month) = match (day_number(&pair[0]), month_of(&pair[1])) {
            (Some(d), Some(m)) => (d, m),
            _ => match (month_of(&pair[0]), day_number(&pair[1])) {
                (Some(m), Some(d)) => (d, m),
                _ => continue,
            },
        };
        for y in years {
            keep(y, month, day);
        }
    }
    found
}
