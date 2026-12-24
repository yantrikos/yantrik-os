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
