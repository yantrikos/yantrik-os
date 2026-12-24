//! Days and times as people say them. What has two readings has no answer here.

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

/// What was said of a moment: a day, a time, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
}

const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november",
    "december",
];

/// Read all of `words` (lower case) as a moment, or `None`. Nothing may be left over.
pub fn read(words: &[&str], now: NaiveDateTime) -> Option<When> {
    if words.is_empty() {
        return None;
    }
    let mut found: Option<When> = None;
    // A day, a time, or one after the other in either order.
    for cut in 0..=words.len() {
        let (a, b) = words.split_at(cut);
        for (day_words, time_words) in [(a, b), (b, a)] {
            let date = if day_words.is_empty() { Some(None) } else { day(day_words, now.date()).map(Some) };
            let time = if time_words.is_empty() { Some(None) } else { time(time_words).map(Some) };
            if let (Some(date), Some(time)) = (date, time) {
                let this = When { date, time };
                match found {
                    Some(other) if other != this => return None,
                    _ => found = Some(this),
                }
            }
        }
    }
    found
}

/// One day. "next friday" is this week's to some and next week's to others, so it is not read.
fn day(words: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    let words = match words {
        ["on" | "for", rest @ ..] => rest,
        all => all,
    };
    match words {
        ["today"] => Some(today),
        ["tomorrow"] => today.checked_add_days(Days::new(1)),
        [one] => {
            let wanted = weekday(one)?;
            let ahead = (wanted.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
            // On a Friday, "friday" may be today or a week from now.
            (ahead != 0).then(|| today.checked_add_days(Days::new(ahead.into())))?
        }
        [a, b] => month_day(a, b, today).or_else(|| month_day(b, a, today)),
        ["the", d, "of", m] | [d, "of", m] => month_day(m, d, today),
        _ => None,
    }
}

/// The next such day: 3 January said in December is next month's.
fn month_day(month: &str, day: &str, today: NaiveDate) -> Option<NaiveDate> {
    let m = MONTHS.iter().position(|name| *name == month || (month.len() == 3 && name.starts_with(month)))? as u32 + 1;
    let digits = day.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &day[digits.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    let d: u32 = digits.parse().ok()?;
    (0..=1).filter_map(|y| NaiveDate::from_ymd_opt(today.year() + y, m, d)).find(|date| *date >= today)
}

fn weekday(word: &str) -> Option<Weekday> {
    Some(match word {
        "monday" => Weekday::Mon,
        "tuesday" => Weekday::Tue,
        "wednesday" => Weekday::Wed,
        "thursday" => Weekday::Thu,
        "friday" => Weekday::Fri,
        "saturday" => Weekday::Sat,
        "sunday" => Weekday::Sun,
        _ => return None,
    })
}

/// One time of day. A bare hour is read only where people mean one thing by it: 8 to 11 in the
/// morning, 12 at noon, 1 to 6 in the afternoon. "at 7" is breakfast or dinner, so it is not read.
fn time(words: &[&str]) -> Option<NaiveTime> {
    let words = match words {
        ["at", rest @ ..] => rest,
        all => all,
    };
    let hm = NaiveTime::from_hms_opt;
    match words {
        ["noon"] => return hm(12, 0, 0),
        ["midnight"] => return None, // the start of the day said, or its end?
        _ => {}
    }
    let (clock, half) = match words {
        [clock, "am" | "a.m"] => (*clock, Some(false)),
        [clock, "pm" | "p.m"] => (*clock, Some(true)),
        [clock, "o'clock"] => (*clock, None),
        [clock, "in", "the", "morning"] => (*clock, Some(false)),
        [clock, "in", "the", "afternoon" | "evening"] => (*clock, Some(true)),
        [clock] => match (clock.strip_suffix("am"), clock.strip_suffix("pm")) {
            (Some(c), _) => (c, Some(false)),
            (_, Some(c)) => (c, Some(true)),
            _ => (*clock, None),
        },
        _ => return None,
    };
    let (h, m, exact) = match clock.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?, true),
        Some(_) => return None,
        None => (crate::words::number(clock)?.try_into().ok()?, 0, false),
    };
    let hour = match half {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(false) => h % 12,
        Some(true) => h % 12 + 12,
        None if exact && (h >= 13 || clock.starts_with('0')) => h,
        None => match h {
            1..=6 => h + 12,
            8..=12 => h,
            13..=23 => h,
            _ => return None,
        },
    };
    hm(hour, m, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thursday 24 December 2026, 10:00.
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }
    fn said(s: &str) -> Option<String> {
        let w = read(&s.split(' ').collect::<Vec<_>>(), now())?;
        Some(format!(
            "{} {}",
            w.date.map_or("-".into(), |d| d.to_string()),
            w.time.map_or("-".into(), |t| t.format("%H:%M").to_string())
        ))
    }

    #[test]
    fn days_and_times_as_people_say_them() {
        for (s, want) in [
            ("friday at 3", "2026-12-25 15:00"),
            ("at 3 on friday", "2026-12-25 15:00"),
            ("tomorrow", "2026-12-25 -"),
            ("today at 16:30", "2026-12-24 16:30"),
            ("monday at 9", "2026-12-28 09:00"),
            ("on 30 december at 11", "2026-12-30 11:00"),
            ("january 3rd", "2027-01-03 -"),
            ("the 3rd of january at 7 pm", "2027-01-03 19:00"),
            ("at noon", "- 12:00"),
            ("at 7am", "- 07:00"),
            ("at 12 am", "- 00:00"),
            ("at 12 pm", "- 12:00"),
            ("at 07:15", "- 07:15"),
            ("friday at three", "2026-12-25 15:00"),
            ("saturday at 9 in the evening", "2026-12-26 21:00"),
        ] {
            assert_eq!(said(s).as_deref(), Some(want), "{s}");
        }
    }

    #[test]
    fn what_has_two_readings_or_none_is_not_read() {
        for s in [
            "at 7", "thursday", "next friday", "friday next week", "soon", "31 february", "at 25", "at 3:5",
            "at 13 pm", "midnight", "friday at 3 or 4", "in the morning", "friday friday", "the weekend", "at 0",
            "to friday at 3",
        ] {
            assert_eq!(said(s), None, "{s}");
        }
    }
}
