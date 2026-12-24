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

/// One time of day, said so that it has one reading: with am or pm (1 to 11: "at 12" is noon to
/// some and midnight to others), or on the 24-hour clock with minutes and two digits for the hour
/// ("17:00", "09:30"; "10:30" and "12:00" could be either, so they are not read). "At 6", "at
/// noon", "at 4.30" and "in the evening" are not read.
fn time(words: &[&str]) -> Option<NaiveTime> {
    let words = match words {
        ["at", rest @ ..] => rest,
        all => all,
    };
    let (clock, half) = match words {
        [clock, "am" | "a.m"] => (*clock, Some(false)),
        [clock, "pm" | "p.m"] => (*clock, Some(true)),
        [clock] => match (clock.strip_suffix("am"), clock.strip_suffix("pm")) {
            (Some(c), _) => (c, Some(false)),
            (_, Some(c)) => (c, Some(true)),
            _ => (*clock, None),
        },
        _ => return None,
    };
    let (hour_said, m, exact) = match clock.split_once(':') {
        Some((h, m)) if m.len() == 2 && m.bytes().all(|b| b.is_ascii_digit()) => (h, m.parse::<u32>().ok()?, true),
        Some(_) => return None,
        None if clock.contains('.') => return None,
        None => (clock, 0, false),
    };
    let h: u32 = if half.is_some() && !exact { crate::words::number(hour_said)?.try_into().ok()? } else if hour_said.bytes().all(|b| b.is_ascii_digit()) && !hour_said.is_empty() && hour_said.len() <= 2 { hour_said.parse().ok()? } else { return None };
    let hour = match half {
        Some(pm) => {
            if !(1..=11).contains(&h) {
                return None;
            }
            h + if pm { 12 } else { 0 }
        }
        None => {
            // Only minutes said, on the 24-hour clock, with an hour that cannot be read otherwise.
            if !exact || hour_said.len() != 2 || !(h >= 13 || hour_said.starts_with('0')) || h > 23 {
                return None;
            }
            h
        }
    };
    NaiveTime::from_hms_opt(hour, m, 0)
}

/// A day alone, for reading what is on it: today, tomorrow, or a weekday (not today's weekday, which
/// is this week's or next week's to different people).
pub fn day_only(words: &[&str], now: NaiveDateTime) -> Option<NaiveDate> {
    match words {
        ["today"] | ["tomorrow"] => day(words, now.date()),
        ["on", d] | [d] if weekday(d).is_some() => day(&[d], now.date()),
        _ => None,
    }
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
            ("friday at 3 pm", "2026-12-25 15:00"),
            ("at 3 pm on friday", "2026-12-25 15:00"),
            ("tomorrow", "2026-12-25 -"),
            ("today at 16:30", "2026-12-24 16:30"),
            ("monday at 9 am", "2026-12-28 09:00"),
            ("on 30 december at 11 am", "2026-12-30 11:00"),
            ("january 3rd", "2027-01-03 -"),
            ("the 3rd of january at 7 pm", "2027-01-03 19:00"),
            ("at 7am", "- 07:00"),
            ("at 07:15", "- 07:15"),
            ("at 5:30 pm", "- 17:30"),
            ("at 17:00", "- 17:00"),
            ("friday at three pm", "2026-12-25 15:00"),
            ("tomorrow at 00:30", "2026-12-25 00:30"),
        ] {
            assert_eq!(said(s).as_deref(), Some(want), "{s}");
        }
    }

    #[test]
    fn what_has_two_readings_or_none_is_not_read() {
        for s in [
            "at 7", "at 6", "at 3", "friday at 3", "friday at three", "thursday", "next friday", "friday next week", "soon", "31 february",
            "at 25", "at 3:5", "at 13 pm", "midnight", "at noon", "at 12 am", "at 12 pm", "at 0 am", "friday at 3 or 4", "in the morning",
            "at 9 in the evening", "friday friday", "the weekend", "at 0", "to friday at 3", "at 10:30", "at 12:00", "at 5:00", "at 9:00", "at 4.30",
            "at 4.30 pm", "at 24:00", "at 7 o'clock", "at 17:61",
        ] {
            assert_eq!(said(s), None, "{s}");
        }
    }

    #[test]
    fn a_day_alone_is_today_tomorrow_or_a_weekday_that_is_not_today() {
        let day = |s: &str| day_only(&s.split(' ').collect::<Vec<_>>(), now()).map(|d| d.to_string());
        assert_eq!(day("today").as_deref(), Some("2026-12-24"));
        assert_eq!(day("tomorrow").as_deref(), Some("2026-12-25"));
        assert_eq!(day("friday").as_deref(), Some("2026-12-25"));
        assert_eq!(day("on friday").as_deref(), Some("2026-12-25"));
        for no in ["thursday", "on thursday", "next friday", "30 december", "tomorrow at 3 pm", "christmas", "monday friday", "on"] {
            assert_eq!(day(no), None, "{no}");
        }
    }
}
