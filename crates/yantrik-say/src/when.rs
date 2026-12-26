//! The day a question is about: today, tomorrow or a weekday. What has two readings has no answer here.
//! (A time of day is not read by this crate: a reminder and an event are not done without the person's
//! confirmation, #1931 round 3.)

use chrono::{Days, NaiveDate, NaiveDateTime, Weekday};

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

/// A day alone, for reading what is on it: today, tomorrow, or a weekday (not today's weekday, which
/// is this week's or next week's to different people).
pub fn day_only(words: &[&str], now: NaiveDateTime) -> Option<NaiveDate> {
    use chrono::Datelike;
    let today = now.date();
    match words {
        ["today"] => Some(today),
        ["tomorrow"] => today.checked_add_days(Days::new(1)),
        ["on", d] | [d] => {
            let wanted = weekday(d)?;
            let ahead = (wanted.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
            // On a Thursday, "thursday" may be today or a week from now.
            (ahead != 0).then(|| today.checked_add_days(Days::new(ahead.into())))?
        }
        _ => None,
    }
}

fn month(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    MONTHS.iter().position(|m| *m == word).map(|i| i as u32 + 1)
}

fn day_of_month(word: &str) -> Option<u32> {
    (matches!(word.len(), 1 | 2)
        && word.bytes().all(|b| b.is_ascii_digit())
        && !word.starts_with('0'))
    .then(|| word.parse().ok())?
}

fn year(word: &str) -> Option<i32> {
    (word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit()))
        .then(|| word.parse().ok().filter(|y| (2000..=2100).contains(y)))?
}

/// A date said whole: `25 december`, `december 25`, either with a year, or `2027-01-01`. Without a year it is the next
/// time that date comes (today counts); one that does not exist (30 February) is none. A day and a month are always said.
pub fn date_said(words: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    use chrono::Datelike;
    let ((day, mon), yr) = match words {
        [a, b] => (day_of_month(a).zip(month(b)).or(day_of_month(b).zip(month(a)))?, None),
        [a, b, y] => (day_of_month(a).zip(month(b)).or(day_of_month(b).zip(month(a)))?, Some(year(y)?)),
        [iso] => {
            let mut parts = iso.split('-');
            let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some() || m.len() != 2 || d.len() != 2 {
                return None;
            }
            return NaiveDate::from_ymd_opt(year(y)?, m.parse().ok()?, d.parse().ok()?);
        }
        _ => return None,
    };
    match yr {
        Some(y) => NaiveDate::from_ymd_opt(y, mon, day),
        None => (today.year()..today.year() + 5)
            .filter_map(|y| NaiveDate::from_ymd_opt(y, mon, day))
            .find(|d| *d >= today),
    }
}

/// A time of day said whole: `3 pm`, `3pm`, `3:30 pm`, or in 24 hours with a colon (`15:00`, `09:30`). A bare `3` could be either half
/// of the day and is none.
pub fn time_said(words: &[&str]) -> Option<chrono::NaiveTime> {
    let (digits, pm) = match words {
        [w] => match (w.strip_suffix("am"), w.strip_suffix("pm")) {
            (Some(d), _) => (d, Some(false)),
            (_, Some(d)) => (d, Some(true)),
            _ => (*w, None),
        },
        [w, "am"] => (*w, Some(false)),
        [w, "pm"] => (*w, Some(true)),
        _ => return None,
    };
    let (h, m) = digits
        .split_once(':')
        .map_or((digits, None), |(h, m)| (h, Some(m)));
    let minute = match m {
        None => 0,
        Some(m) if m.len() == 2 && m.bytes().all(|b| b.is_ascii_digit()) => {
            m.parse::<u32>().ok().filter(|m| *m < 60)?
        }
        Some(_) => return None,
    };
    if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hour: u32 = h.parse().ok()?;
    let hour = match pm {
        Some(pm) if (1..=12).contains(&hour) && !h.starts_with('0') => {
            hour % 12 + if pm { 12 } else { 0 }
        }
        Some(_) => return None,
        // 24 hours only with a colon, and not for an hour that could be either half.
        None if m.is_some() && (hour >= 13 || h.starts_with('0')) && hour < 24 => hour,
        None => return None,
    };
    chrono::NaiveTime::from_hms_opt(hour, minute, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thursday 24 December 2026, 10:00.
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }

    #[test]
    fn a_day_alone_is_today_tomorrow_or_a_weekday_that_is_not_today() {
        let day = |s: &str| day_only(&s.split(' ').collect::<Vec<_>>(), now()).map(|d| d.to_string());
        assert_eq!(day("today").as_deref(), Some("2026-12-24"));
        assert_eq!(day("tomorrow").as_deref(), Some("2026-12-25"));
        assert_eq!(day("friday").as_deref(), Some("2026-12-25"));
        assert_eq!(day("on friday").as_deref(), Some("2026-12-25"));
        for no in ["thursday", "on thursday", "next friday", "30 december", "tomorrow at 3 pm", "christmas", "monday friday", "on", "at 3 pm"] {
            assert_eq!(day(no), None, "{no}");
        }
    }
}
