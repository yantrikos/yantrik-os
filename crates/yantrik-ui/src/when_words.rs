//! How a time reads in the desktop's note of what is going on (#1416, #2153).

use chrono::{DateTime, Local, TimeZone, Timelike};

/// How a time reads to the person, always with the weekday and date in their zone, and a plain
/// "today" or "tomorrow" after it when that is true: "Fri 27 Nov, 15:00 (tomorrow)".
pub fn when_words(at: f64, now: DateTime<Local>) -> String {
    let Some(t) = Local.timestamp_opt(at as i64, 0).single() else { return String::new() };
    let days = (t.date_naive() - now.date_naive()).num_days();
    let near = match days {
        0 => " (today)",
        1 => " (tomorrow)",
        _ => "",
    };
    // A day with no hour is stored from the first minute of the day. Said as a clock, "00:00" reads as
    // an appointment at midnight, and the person's mind took it for one (#2153).
    if (t.hour(), t.minute(), t.second()) == (0, 0, 0) {
        return format!("{}, all day{near}", t.format("%a %-d %b"));
    }
    format!("{}{near}", t.format("%a %-d %b, %H:%M"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, min: u32) -> f64 {
        Local.with_ymd_and_hms(2026, 11, day, hour, min, 0).unwrap().timestamp() as f64
    }

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 26, 9, 0, 0).unwrap()
    }

    /// An all-day event is stored from the first minute of its day, and used to read "00:00".
    #[test]
    fn a_day_with_no_hour_reads_all_day_and_not_midnight() {
        assert_eq!(when_words(at(27, 0, 0), now()), "Fri 27 Nov, all day (tomorrow)");
        assert_eq!(when_words(at(26, 0, 0), now()), "Thu 26 Nov, all day (today)");
        assert_eq!(when_words(at(30, 0, 0), now()), "Mon 30 Nov, all day");
        for said in [at(27, 0, 0), at(30, 0, 0)] {
            assert!(!when_words(said, now()).contains("00:00"));
        }
    }

    #[test]
    fn an_hour_reads_as_it_did() {
        assert_eq!(when_words(at(27, 15, 0), now()), "Fri 27 Nov, 15:00 (tomorrow)");
        assert_eq!(when_words(at(26, 18, 0), now()), "Thu 26 Nov, 18:00 (today)");
        assert_eq!(when_words(at(1, 14, 0), now()), "Sun 1 Nov, 14:00");
        assert_eq!(when_words(at(27, 0, 1), now()), "Fri 27 Nov, 00:01 (tomorrow)", "a minute past midnight is an hour");
        assert_eq!(when_words(at(27, 23, 59), now()), "Fri 27 Nov, 23:59 (tomorrow)");
    }
}
