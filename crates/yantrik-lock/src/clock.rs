//! The only information that can change without an input or surface event.
//! Never retain a rendered frame or the entry, even when the eye was open.
use chrono::{Datelike, NaiveDateTime, NaiveTime, Timelike};
use std::time::Duration;
use yantrik_ui_kit::lock_shared::day_line;

#[derive(PartialEq, Eq, Debug)]
pub(super) struct Reading {
    minute: i32,
    date: String,
    battery: Option<(i32, bool)>,
}

impl Reading {
    pub(super) fn now() -> Self {
        Self::at(chrono::Local::now().naive_local(), super::battery())
    }

    fn at(local: NaiveDateTime, battery: Option<(i32, bool)>) -> Self {
        Self {
            minute: (local.hour() * 60 + local.minute()) as i32,
            date: day_line(local.weekday().num_days_from_sunday(), local.day(), local.month0()),
            battery,
        }
    }

    pub(super) fn apply(&self, view: &super::LockView) {
        view.set_time(format!("{:02}:{:02}", self.minute / 60, self.minute % 60).into());
        view.set_minute(self.minute);
        view.set_date(self.date.as_str().into());
        let (percent, charging) = self.battery.unwrap_or((-1, false));
        view.set_battery_percent(percent);
        view.set_battery_charging(charging);
    }
}

// Keep the battery check at most 15 seconds away. Wake just after a minute
// boundary if it comes first, even after a wall-clock adjustment.
pub(super) fn next_check(time: NaiveTime) -> Duration {
    let past = u64::from(time.second()) * 1000 + u64::from(time.nanosecond()) / 1_000_000;
    Duration::from_millis(60_010u64.saturating_sub(past).clamp(10, 15_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraw_only_when_a_visible_reading_changes() {
        let at = |s: &str, battery| Reading::at(s.parse().unwrap(), battery);
        let base = at("2026-12-17T23:59:00", None);
        assert_eq!(base.minute, 1439);
        assert_eq!(base.date, "Thursday 17 December", "as the bar writes it");
        assert_eq!(base, at("2026-12-17T23:59:59", None));
        assert_ne!(base, at("2026-12-18T23:59:00", None));
        let midnight = at("2026-12-18T00:00:00", None);
        assert_eq!(midnight.minute, 0);
        assert_ne!(base, midnight);
        let battery = at("2026-12-17T23:59:30", Some((70, false)));
        assert_ne!(base, battery);
        assert_ne!(battery, at("2026-12-17T23:59:31", Some((70, true))));
        assert_ne!(battery, at("2026-12-17T23:59:31", Some((69, false))));
    }

    #[test]
    fn battery_poll_does_not_delay_the_minute_boundary() {
        let delay = |s: &str| next_check(s.parse().unwrap()).as_millis();
        assert_eq!(delay("10:00:01"), 15_000);
        assert_eq!(delay("10:00:57.515"), 2495);
        assert_eq!(delay("23:59:59.999"), 11);
    }
}
