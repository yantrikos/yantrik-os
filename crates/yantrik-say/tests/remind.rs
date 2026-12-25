//! A reminder or a calendar entry in one line, with no AI (#1971): what is taken, with the exact day and time for a
//! fixed "now"; what is not (it goes to the mind as it does today); the "at 5" table; and the days that are odd
//! (daylight saving, 29 February, midnight). Beside `remind.txt`: 60+ sentences taken, 60+ near misses.

use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, World, Zone};

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}

/// A machine with a clock, and a zone that may have a change in it.
struct Clock {
    now: NaiveDateTime,
    /// Wall-clock times that happen twice, and times that never happen: `[from, to)`.
    twice: Option<(NaiveDateTime, NaiveDateTime)>,
    never: Option<(NaiveDateTime, NaiveDateTime)>,
}
impl Clock {
    fn at(now: NaiveDateTime) -> Self {
        Clock { now, twice: None, never: None }
    }
}
impl World for Clock {
    fn now(&self) -> NaiveDateTime {
        self.now
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(vec![("notes".into(), "Notes".into())])
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(vec!["Shopping list".into()])
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        Some(vec![])
    }
    fn volume(&self) -> Option<i64> {
        Some(50)
    }
    fn zone(&self, t: NaiveDateTime) -> Zone {
        if self.never.is_some_and(|(a, b)| a <= t && t < b) {
            Zone::Never
        } else if self.twice.is_some_and(|(a, b)| a <= t && t < b) {
            Zone::Twice
        } else {
            Zone::One
        }
    }
    /// Real minutes: a clock that skips an hour at `never.0` is an hour ahead after it; one that repeats
    /// an hour at `twice` is an hour behind after it.
    fn after(&self, from: NaiveDateTime, minutes: i64) -> Option<NaiveDateTime> {
        let mut t = from + chrono::Duration::minutes(minutes);
        if let Some((a, b)) = self.never {
            if from < a && t >= a {
                t += b - a;
            }
        }
        if let Some((a, b)) = self.twice {
            if from < b && t >= b && from < a {
                t -= b - a;
            }
        }
        Some(t)
    }
}

fn thursday_ten() -> Clock {
    Clock::at(at(2026, 12, 24, 10, 0))
}

/// What a taken sentence comes to, as `Title | start | kind`; `None` when it is not taken.
fn taken(said: &str, world: &Clock) -> Option<String> {
    match answer(said, world) {
        Answer::Confirm { shown, steps, done, undo, .. } => {
            assert_eq!(steps.len(), 1, "{said}");
            let s = &steps[0];
            assert_eq!((s.app, s.action), ("calendar", "add_event"), "{said}");
            assert!(!shown.is_empty() && done.starts_with("Added: "), "{said}: {shown} / {done}");
            assert_eq!(undo.len(), 1, "{said}");
            assert_eq!((undo[0].app, undo[0].action), ("calendar", "delete_made_event"), "{said}");
            assert_eq!(undo[0].args, serde_json::json!({ "from": yantrik_say::MADE }), "{said}");
            let a = &s.args;
            let all_day = a["all_day"] == true;
            // The Calendar app's own words (#1971 round 2): `date`, `time`, `end_time`, `end_date`, `all_day`,
            // `reminder_minutes`. `start` and `end` are the service's, and the app refuses a call that has no `date`.
            assert!(a.get("start").is_none() && a.get("end").is_none(), "{said}: the service's words, not the app's");
            let date = a["date"].as_str().unwrap_or_else(|| panic!("{said}: no date: {a}"));
            let start = if all_day { date.to_string() } else { format!("{date}T{}:00", a["time"].as_str().unwrap()) };
            let kind = if all_day {
                assert!(a.get("time").is_none() && a.get("end_time").is_none() && a.get("duration_min").is_none(), "{said}: a whole day has no clock");
                assert!(a.get("reminder_minutes").is_none(), "{said}: an all-day event is never announced");
                "allday".to_string()
            } else {
                let from = NaiveDateTime::parse_from_str(&start, "%Y-%m-%dT%H:%M:%S").unwrap();
                let last = a.get("end_date").and_then(|d| d.as_str()).unwrap_or(date);
                let to = NaiveDateTime::parse_from_str(&format!("{last}T{}:00", a["end_time"].as_str().unwrap()), "%Y-%m-%dT%H:%M:%S").unwrap();
                let mins = (to - from).num_minutes();
                match a["reminder_minutes"].as_i64().unwrap() {
                    0 => {
                        assert_eq!(mins, 0, "{said}: a reminder is a point in time");
                        "reminder".to_string()
                    }
                    10 => format!("event {mins}"),
                    other => panic!("{said}: {other} minutes before"),
                }
            };
            Some(format!("{} | {start} | {kind}", a["title"].as_str().unwrap()))
        }
        _ => None,
    }
}

#[test]
fn what_is_taken_is_taken_exactly_and_the_rest_is_the_minds() {
    let world = thursday_ten();
    let (mut ok, mut no) = (0, 0);
    for line in include_str!("remind.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = line.split(" | ").collect();
        match parts[0] {
            "ok" => {
                ok += 1;
                let want = format!("{} | {} | {}", parts[2], parts[3], parts[4]);
                assert_eq!(taken(parts[1], &world).as_deref(), Some(want.as_str()), "{}", parts[1]);
            }
            "no" => {
                no += 1;
                assert_eq!(answer(parts[1], &world), Answer::NotMine, "{}", parts[1]);
            }
            other => panic!("unknown verdict {other}"),
        }
    }
    assert!(ok >= 60 && no >= 60, "{ok} taken and {no} near misses");
}

/// The table for "at 5" with no am or pm: the first reading between 07:00 and 21:59 that is ahead of now, on
/// the day said or, with no day, today and then tomorrow. Always shown in 24 hours.
#[test]
fn at_five_with_no_am_or_pm_is_the_next_reading_between_seven_and_ten_at_night() {
    // (now, said, start)
    let table = [
        ((2026, 12, 24, 10, 0), "at 5", "2026-12-24T17:00:00"),
        ((2026, 12, 24, 6, 0), "at 5", "2026-12-24T17:00:00"),
        ((2026, 12, 24, 17, 0), "at 5", "2026-12-25T17:00:00"),
        ((2026, 12, 24, 16, 59), "at 5", "2026-12-24T17:00:00"),
        ((2026, 12, 24, 22, 30), "at 5", "2026-12-25T17:00:00"),
        ((2026, 12, 24, 17, 15), "at 5:30", "2026-12-24T17:30:00"),
        ((2026, 12, 24, 17, 45), "at 5:30", "2026-12-25T17:30:00"),
        ((2026, 12, 24, 10, 0), "at 7", "2026-12-24T19:00:00"),
        ((2026, 12, 24, 6, 0), "at 7", "2026-12-24T07:00:00"),
        ((2026, 12, 24, 0, 30), "at 7", "2026-12-24T07:00:00"),
        ((2026, 12, 24, 10, 0), "at 8", "2026-12-24T20:00:00"),
        ((2026, 12, 24, 10, 0), "at 9", "2026-12-24T21:00:00"),
        ((2026, 12, 24, 21, 30), "at 9", "2026-12-25T09:00:00"),
        // 22:00 tonight is ahead and nearer than tomorrow 10:00, and is outside 07:00 to 21:59: nothing is guessed (round 2).
        ((2026, 12, 24, 10, 0), "at 10", "none"),
        ((2026, 12, 24, 22, 30), "at 10", "2026-12-25T10:00:00"),
        ((2026, 12, 24, 22, 30), "at 11", "none"),
        ((2026, 12, 24, 10, 0), "at 11", "2026-12-24T11:00:00"),
        ((2026, 12, 24, 19, 30), "at 10", "none"),
        ((2026, 12, 24, 19, 30), "at 11", "none"),
        ((2026, 12, 24, 21, 30), "at 10", "none"),
        ((2026, 12, 24, 21, 30), "at 11", "none"),
        ((2026, 12, 24, 10, 0), "at 12", "2026-12-24T12:00:00"),
        ((2026, 12, 24, 13, 0), "at 12", "2026-12-25T12:00:00"),
        ((2026, 12, 24, 10, 0), "at 1", "2026-12-24T13:00:00"),
        ((2026, 12, 24, 10, 0), "at 6", "2026-12-24T18:00:00"),
        ((2026, 12, 24, 6, 0), "at 6:30", "none"),
        ((2026, 12, 24, 20, 0), "at 9:59", "2026-12-24T21:59:00"),
        ((2026, 12, 24, 20, 0), "at 10:30", "none"),
        // A day said: the first reading of that day.
        ((2026, 12, 24, 10, 0), "tomorrow at 5", "2026-12-25T17:00:00"),
        ((2026, 12, 24, 10, 0), "tomorrow at 8", "2026-12-25T08:00:00"),
        ((2026, 12, 24, 10, 0), "today at 8", "2026-12-24T20:00:00"),
        ((2026, 12, 24, 21, 0), "today at 8", "none"),
        // Said with an am or a pm, or in 24 hours, it is taken as said.
        ((2026, 12, 24, 10, 0), "at 5 am", "2026-12-25T05:00:00"),
        ((2026, 12, 24, 10, 0), "at 17", "2026-12-24T17:00:00"),
    ];
    for ((y, m, d, h, min), said, want) in table {
        let world = Clock::at(at(y, m, d, h, min));
        let got = taken(&format!("remind me {said} to call mum"), &world);
        let got = got.map(|g| g.split(" | ").nth(1).unwrap().to_string()).unwrap_or_else(|| "none".into());
        assert_eq!(got, want, "{y}-{m}-{d} {h}:{min:02}, \"{said}\"");
    }
}

#[test]
fn the_line_shows_the_full_24_hour_time_and_the_day_in_words() {
    let shown = |said: &str, world: &Clock| match answer(said, world) {
        Answer::Confirm { shown, .. } => shown,
        other => panic!("{said}: {other:?}"),
    };
    let w = thursday_ten();
    assert_eq!(shown("remind me tomorrow at 9 to send the invoice", &w), "Send the invoice \u{b7} Tomorrow, Fri 25 December, 09:00 \u{b7} Reminder");
    assert_eq!(shown("remind me to call mum at 5", &w), "Call mum \u{b7} Today, Thu 24 December, 17:00 \u{b7} Reminder");
    assert_eq!(shown("remind me to call mum at 5:30 pm on monday", &w), "Call mum \u{b7} Mon 28 December, 17:30 \u{b7} Reminder");
    assert_eq!(shown("remind me to call mum on 3 january at 9 am", &w), "Call mum \u{b7} Sun 3 January 2027, 09:00 \u{b7} Reminder");
    assert_eq!(shown("add dentist to my calendar tomorrow at 3 pm", &w), "Dentist \u{b7} Tomorrow, Fri 25 December, 15:00\u{2013}16:00 \u{b7} Event");
    assert_eq!(shown("add dentist to my calendar tomorrow", &w), "Dentist \u{b7} Tomorrow, Fri 25 December, all day \u{b7} Event");
    match answer("remind me tomorrow at 9 to send the invoice", &w) {
        Answer::Confirm { done, .. } => assert_eq!(done, "Added: Send the invoice, tomorrow 09:00."),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_date_that_has_passed_this_year_is_next_years_and_the_year_is_shown() {
    let w = thursday_ten();
    assert_eq!(taken("remind me to call mum on 1 december at 9 am", &w).unwrap(), "Call mum | 2027-12-01T09:00:00 | reminder");
    match answer("remind me to call mum on 1 december at 9 am", &w) {
        Answer::Confirm { shown, .. } => assert!(shown.contains("Wed 1 December 2027"), "{shown}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn next_friday_is_not_taken_on_a_friday_or_the_two_days_before_it() {
    // Monday 21 December 2026 to Sunday 27: "next friday" is taken on Saturday, Sunday, Monday and Tuesday only.
    for (day, want) in [(21, true), (22, true), (23, false), (24, false), (25, false), (26, true), (27, true)] {
        let w = Clock::at(at(2026, 12, day, 10, 0));
        assert_eq!(taken("remind me to call mum next friday at 5", &w).is_some(), want, "day {day}");
    }
    // On Saturday 26: Friday 1 January.
    let w = Clock::at(at(2026, 12, 26, 10, 0));
    assert_eq!(taken("remind me to call mum next friday at 5", &w).unwrap(), "Call mum | 2027-01-01T17:00:00 | reminder");
    // "on friday" on a Friday is today's or next week's: not taken.
    assert!(taken("remind me to call mum on friday at 5", &Clock::at(at(2026, 12, 25, 8, 0))).is_none());
}

#[test]
fn daylight_saving_a_time_that_never_happens_or_happens_twice_is_not_taken() {
    // Clocks go forward on Sunday 14 March 2027: 02:00 to 03:00 never happens.
    let mut w = Clock::at(at(2027, 3, 13, 20, 0));
    w.never = Some((at(2027, 3, 14, 2, 0), at(2027, 3, 14, 3, 0)));
    assert!(taken("remind me tomorrow at 2:30 am to call mum", &w).is_none(), "02:30 does not exist that night");
    assert_eq!(taken("remind me tomorrow at 3 am to call mum", &w).unwrap(), "Call mum | 2027-03-14T03:00:00 | reminder");
    assert_eq!(taken("remind me tomorrow at 1:59 am to call mum", &w).unwrap(), "Call mum | 2027-03-14T01:59:00 | reminder");
    // Clocks go back on Sunday 1 November 2026: 01:00 to 02:00 happens twice.
    let mut w = Clock::at(at(2026, 10, 31, 20, 0));
    w.twice = Some((at(2026, 11, 1, 1, 0), at(2026, 11, 1, 2, 0)));
    assert!(taken("remind me tomorrow at 1:30 am to call mum", &w).is_none(), "01:30 is two moments");
    assert_eq!(taken("remind me tomorrow at 2 am to call mum", &w).unwrap(), "Call mum | 2026-11-01T02:00:00 | reminder");
    assert!(taken("add dentist to my calendar tomorrow at 1:30 am", &w).is_none());
}

#[test]
fn in_20_minutes_is_20_real_minutes_even_across_a_clock_change() {
    // 01:50, and the clocks go forward at 02:00: 20 minutes on is 03:10 on the wall.
    let mut w = Clock::at(at(2027, 3, 14, 1, 50));
    w.never = Some((at(2027, 3, 14, 2, 0), at(2027, 3, 14, 3, 0)));
    assert_eq!(taken("remind me in 20 minutes to call mum", &w).unwrap(), "Call mum | 2027-03-14T03:10:00 | reminder");
    // 00:50, and the clocks go back at 02:00 (01:00 to 02:00 twice): 20 minutes on is 01:10, which is two moments.
    let mut w = Clock::at(at(2026, 11, 1, 0, 50));
    w.twice = Some((at(2026, 11, 1, 1, 0), at(2026, 11, 1, 2, 0)));
    assert!(taken("remind me in 20 minutes to call mum", &w).is_none());
    // Now itself is two moments: not taken.
    let mut w = Clock::at(at(2026, 11, 1, 1, 30));
    w.twice = Some((at(2026, 11, 1, 1, 0), at(2026, 11, 1, 2, 0)));
    assert!(taken("remind me in 20 minutes to call mum", &w).is_none());
}

#[test]
fn twenty_nine_february_is_this_years_next_leap_years_or_nobodys() {
    let said = "remind me to call mum on 29 february at 9 am";
    assert_eq!(taken(said, &Clock::at(at(2028, 1, 10, 10, 0))).unwrap(), "Call mum | 2028-02-29T09:00:00 | reminder");
    // 2027 has none: not taken, and not moved to the 28th, the 1st of March or 2028.
    assert!(taken(said, &Clock::at(at(2027, 12, 24, 10, 0))).is_none());
    // Past this year, and next year has none.
    assert!(taken(said, &Clock::at(at(2028, 3, 10, 10, 0))).is_none());
    assert!(taken("add dentist to my calendar on 29 february", &Clock::at(at(2027, 1, 5, 10, 0))).is_none());
    assert_eq!(taken("add dentist to my calendar on 29 february", &Clock::at(at(2028, 1, 5, 10, 0))).unwrap(), "Dentist | 2028-02-29 | allday");
}

#[test]
fn midnight_and_the_days_around_it() {
    let late = Clock::at(at(2026, 12, 24, 23, 50));
    assert_eq!(taken("remind me in 20 minutes to call mum", &late).unwrap(), "Call mum | 2026-12-25T00:10:00 | reminder");
    match answer("remind me in 20 minutes to call mum", &late) {
        Answer::Confirm { shown, done, .. } => {
            assert_eq!(shown, "Call mum \u{b7} Tomorrow, Fri 25 December, 00:10 \u{b7} Reminder");
            assert_eq!(done, "Added: Call mum, tomorrow 00:10.");
        }
        other => panic!("{other:?}"),
    }
    let w = Clock::at(at(2026, 12, 24, 23, 30));
    assert_eq!(taken("remind me to call mum at 12 am", &w).unwrap(), "Call mum | 2026-12-25T00:00:00 | reminder");
    assert_eq!(taken("remind me to call mum at 00:00", &w).unwrap(), "Call mum | 2026-12-25T00:00:00 | reminder");
    assert_eq!(taken("remind me to call mum tomorrow at 12 am", &w).unwrap(), "Call mum | 2026-12-25T00:00:00 | reminder");
    // An event across midnight ends on the next day.
    assert_eq!(taken("add party to my calendar tomorrow at 11 pm for 2 hours", &w).unwrap(), "Party | 2026-12-25T23:00:00 | event 120");
    // At 00:00 sharp, "today at 12 am" is now, not ahead.
    assert!(taken("remind me to call mum today at 12 am", &Clock::at(at(2026, 12, 24, 0, 0))).is_none());
}

#[test]
fn what_is_kept_word_for_word_with_its_first_letter_raised() {
    let w = thursday_ten();
    assert_eq!(taken("remind me to ring the Smiths at 5", &w).unwrap(), "Ring the Smiths | 2026-12-24T17:00:00 | reminder");
    assert_eq!(taken("remind me to pick up mum\u{2019}s coat at 5", &w).unwrap(), "Pick up mum\u{2019}s coat | 2026-12-24T17:00:00 | reminder");
    assert_eq!(taken("remind me to buy ice-cream at 5", &w).unwrap(), "Buy ice-cream | 2026-12-24T17:00:00 | reminder");
}

/// "at 10" at night (#1971 round 2): when a reading outside 07:00 to 21:59 is ahead today and nearer than the one
/// that would be shown, the person most likely means it, and nothing is guessed: the mind gets it.
#[test]
fn a_reading_tonight_that_is_nearer_than_the_one_shown_is_not_taken() {
    let said = |h: u32, m: u32, line: &str| taken(line, &Clock::at(at(2026, 12, 24, h, m)));
    for (h, m) in [(19, 30), (21, 30)] {
        for line in ["remind me to lock up at 10", "remind me to lock up at 11", "remind me at 10 to lock up", "remind me to lock up at 10:30", "add lock up to my calendar at 10"] {
            assert_eq!(said(h, m, line), None, "{h}:{m} {line}");
        }
    }
    // A time with a day said has no "tonight" in it, and a time with am/pm or 24 hours is exactly what it says.
    assert_eq!(said(21, 30, "remind me to lock up tomorrow at 10").as_deref(), Some("Lock up | 2026-12-25T10:00:00 | reminder"));
    assert_eq!(said(21, 30, "remind me to lock up at 10 am").as_deref(), Some("Lock up | 2026-12-25T10:00:00 | reminder"));
    assert_eq!(said(21, 30, "remind me to lock up at 22:00").as_deref(), Some("Lock up | 2026-12-24T22:00:00 | reminder"));
    // Where the nearer reading is itself the one shown, or the other is not ahead, nothing changes.
    assert_eq!(said(10, 0, "remind me to lock up at 11").as_deref(), Some("Lock up | 2026-12-24T11:00:00 | reminder"));
    assert_eq!(said(20, 0, "remind me to lock up at 9").as_deref(), Some("Lock up | 2026-12-24T21:00:00 | reminder"));
    assert_eq!(said(6, 0, "remind me to lock up at 5").as_deref(), Some("Lock up | 2026-12-24T17:00:00 | reminder"));
}

/// Words that are a day in another language are the mind's, as "mañana" is.
#[test]
fn a_word_that_is_a_day_in_another_language_is_the_minds() {
    let world = thursday_ten();
    for word in ["demain", "hoy", "manana", "morgen", "heute", "domani", "oggi", "lundi", "vendredi", "viernes", "lunes", "freitag", "montag", "sabado", "domingo", "amanha", "hier", "ayer"] {
        for line in [format!("remind me to call mum {word} at 5"), format!("remind me to {word} call mum at 5"), format!("add dentist {word} to my calendar tomorrow"), format!("remind me {word} at 5 to call mum")] {
            assert_eq!(answer(&line, &world), Answer::NotMine, "{line}");
        }
    }
    assert_eq!(answer("rappeler demain at 5", &world), Answer::NotMine);
}

/// "look at 7 tomorrow": the "at" belongs to the verb, and "Look" is not what the person asked to be told.
#[test]
fn a_verb_that_takes_at_is_not_cut_off_from_it() {
    let world = thursday_ten();
    for line in ["remind me to look at 7 tomorrow", "remind me to look at 5", "remind me to glance at 5 pm", "remind me to stare at 3 tomorrow", "remind me to arrive at 5"] {
        assert_eq!(answer(line, &world), Answer::NotMine, "{line}");
    }
    // The time before the verb has no such doubt.
    assert!(taken("remind me at 7 tomorrow to look", &world).is_some());
    assert!(taken("remind me to look tomorrow at 7", &world).is_some() || answer("remind me to look tomorrow at 7", &world) == Answer::NotMine);
}

/// The exact arguments of the Calendar app's `add_event` (round 2): the lane's steps are the app's own words, the
/// shape `apps/calendar`'s dispatch test (`say_lane.rs`) puts through the real app, on the same Wednesday morning.
#[test]
fn the_steps_are_the_calendar_apps_own_arguments() {
    let world = Clock::at(at(2026, 9, 23, 10, 0));
    let args = |said: &str| match answer(said, &world) {
        Answer::Confirm { steps, .. } => steps[0].args.clone(),
        other => panic!("{said}: {other:?}"),
    };
    let j = |v: &str| serde_json::from_str::<serde_json::Value>(v).unwrap();
    assert_eq!(args("remind me to call mum tomorrow at 9 am"), j(r#"{"title":"Call mum","date":"2026-09-24","time":"09:00","end_time":"09:00","reminder_minutes":0}"#));
    assert_eq!(args("add dentist to my calendar tomorrow at 3 pm for 30 minutes"), j(r#"{"title":"Dentist","date":"2026-09-24","time":"15:00","end_time":"15:30","reminder_minutes":10}"#));
    assert_eq!(args("add party to my calendar today at 11 pm for 2 hours"), j(r#"{"title":"Party","date":"2026-09-23","time":"23:00","end_time":"01:00","end_date":"2026-09-24","reminder_minutes":10}"#));
    assert_eq!(args("add dentist to my calendar on friday"), j(r#"{"title":"Dentist","date":"2026-09-25","all_day":true}"#));
}
