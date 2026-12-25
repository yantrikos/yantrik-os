//! The shell's clock (#1971 round 2): `zone` and `after` of the machine, defined with `chrono::Local`, held against a
//! real zone with real changes of the clocks (America/New_York, 2026). Round 1 had them in the tests' own fake clock
//! only, so in the shell the defaults applied and a time that does not exist was taken.
//!
//! One test in this file, so that the zone is set once, before anything reads it.

use chrono::Local;
use yantrik_say::clock::{after_in, zone_in};
use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, World, Zone};

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}

/// What the shell's `ShellWorld` does for the clock, with `now` given: its `zone` and `after` are these two.
struct Shell(NaiveDateTime);
impl World for Shell {
    fn now(&self) -> NaiveDateTime {
        self.0
    }
    fn zone(&self, at: NaiveDateTime) -> Zone {
        zone_in(&Local, at)
    }
    fn after(&self, from: NaiveDateTime, minutes: i64) -> Option<NaiveDateTime> {
        after_in(&Local, from, minutes)
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(vec![])
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(vec![])
    }
    fn note_text(&self, _: &str) -> Option<String> {
        None
    }
    fn events(&self) -> Option<Vec<Event>> {
        Some(vec![])
    }
    fn volume(&self) -> Option<i64> {
        Some(50)
    }
}

fn shown(said: &str, now: NaiveDateTime) -> Option<String> {
    match answer(said, &Shell(now)) {
        Answer::Confirm { shown, .. } => Some(shown),
        _ => None,
    }
}

#[test]
fn a_time_that_does_not_exist_or_comes_twice_is_not_taken_and_eight_hours_across_the_change_is_right() {
    // SAFETY of the test: nothing else in this binary reads the zone, and it is set before the first read.
    std::env::set_var("TZ", "America/New_York");

    // The zone itself: 8 March 2026 02:00 to 03:00 never happens; 1 November 2026 01:00 to 02:00 happens twice.
    assert_eq!(zone_in(&Local, at(2026, 3, 8, 2, 30)), Zone::Never);
    assert_eq!(zone_in(&Local, at(2026, 3, 8, 1, 59)), Zone::One);
    assert_eq!(zone_in(&Local, at(2026, 3, 8, 3, 0)), Zone::One);
    assert_eq!(zone_in(&Local, at(2026, 11, 1, 1, 30)), Zone::Twice);
    assert_eq!(zone_in(&Local, at(2026, 11, 1, 2, 0)), Zone::One);
    assert_eq!(zone_in(&Local, at(2026, 6, 1, 12, 0)), Zone::One);

    // Real minutes across the change: 20:00 EST on the 7th, plus 8 hours, is 05:00 EDT on the 8th; the autumn night is
    // an hour longer, so 20:00 EDT plus 8 hours is 03:00 EST.
    assert_eq!(after_in(&Local, at(2026, 3, 7, 20, 0), 8 * 60), Some(at(2026, 3, 8, 5, 0)));
    assert_eq!(after_in(&Local, at(2026, 10, 31, 20, 0), 8 * 60), Some(at(2026, 11, 1, 3, 0)));
    assert_eq!(after_in(&Local, at(2026, 6, 1, 20, 0), 8 * 60), Some(at(2026, 6, 2, 4, 0)));
    // A start that is not one moment has no answer.
    assert_eq!(after_in(&Local, at(2026, 3, 8, 2, 30), 60), None);
    assert_eq!(after_in(&Local, at(2026, 11, 1, 1, 30), 60), None);

    // Through the lane, as the shell's world answers it.
    let evening = at(2026, 3, 7, 20, 0);
    assert_eq!(shown("remind me in 8 hours to call mum", evening).as_deref(), Some("Call mum \u{b7} Tomorrow, Sun 8 March, 05:00 \u{b7} Reminder"));
    assert_eq!(shown("remind me to call mum tomorrow at 02:30", evening), None, "a time that never happens");
    assert_eq!(shown("add dentist to my calendar tomorrow at 1:30 am", at(2026, 3, 7, 20, 0)).is_some(), true, "1:30 exists");
    assert_eq!(shown("remind me to call mum tomorrow at 1:30 am", at(2026, 10, 31, 20, 0)), None, "1 November 1:30 comes twice");
    assert_eq!(shown("remind me to call mum tomorrow at 2:30 am", at(2026, 10, 31, 20, 0)).is_some(), true);
    // An hour of real time from 01:30 on that night ends at 03:30 on the wall, and is shown so.
    assert_eq!(shown("add dentist to my calendar tomorrow at 1:30 am for 1 hour", evening).as_deref(), Some("Dentist \u{b7} Tomorrow, Sun 8 March, 01:30\u{2013}03:30 \u{b7} Event"));
}
