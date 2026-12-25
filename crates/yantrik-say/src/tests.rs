use super::*;

//  (Every sentence's verdict is in `tests/verdicts.rs`; these are the parts of the crate that are not
// a sentence.)

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

/// Thursday 24 December 2026, 10:00.
struct Desk;
impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(vec![("notes".into(), "Notes".into())])
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(["Shopping list", "Trip"].map(String::from).into())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        let e = |id: &str, title: &str, day, time: Option<(u32, u32)>| Event::new(id, title, d(day), time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).unwrap()));
        Some(vec![e("a", "Dentist", 29, Some((9, 0))), e("b", "Team sync", 28, Some((10, 0))), e("c", "Team sync", 28, Some((14, 0))), e("d", "Market day", 30, None)])
    }
    fn calendar_whole(&self) -> bool {
        true
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
}

#[test]
fn nothing_moves_an_event_or_touches_a_window_or_a_file() {
    for said in ["move the dentist to Friday at 3 pm", "close the calendar", "find files about the trip", "new folder Receipts"] {
        assert_eq!(answer(said, &Desk), Answer::NotMine, "{said}");
    }
    // No phrase of the crate can make a step the shell has no road for.
    for (_, patterns) in PHRASES {
        assert!(!patterns.is_empty());
    }
    let src = include_str!("lib.rs").split("#[cfg(test)]").next().unwrap();
    for gone in ["update_event", "close_window", "focus_window", "minimise_window", "maximise_window", "files_find", "files_new_folder", "may_move_events"] {
        assert!(!src.contains(gone), "{gone} is not this crate's any more");
    }
}

#[test]
fn a_line_joins_a_note_the_way_the_note_is_written() {
    for (note, want) in [
        ("", "milk\n"),
        ("- bread\n", "- milk\n"),
        ("- bread", "\n- milk\n"),
        ("* [x] bread\n\n", "* [ ] milk\n"),
        ("1. bread\n2. eggs\n", "3. milk\n"),
        ("  - bread\n", "  - milk\n"),
        ("Dear Dana,\n", "milk\n"),
        ("Version 2. More", "\nmilk\n"),
    ] {
        assert_eq!(as_next_line(note, "milk"), want, "{note:?}");
    }
}

#[test]
fn a_day_is_told_in_order() {
    let now = Desk.now();
    let e = Desk.events().unwrap();
    assert_eq!(day_words(d(28), now, &e, true).unwrap(), "Monday 28 December:\n10:00 Team sync\n14:00 Team sync");
    assert_eq!(day_words(d(30), now, &e, true).unwrap(), "Wednesday 30 December:\nAll day: Market day");
    assert_eq!(day_words(d(25), now, &e, true).unwrap(), "Tomorrow: nothing in your calendar.");
}

/// A day with nothing listed is "nothing" only of a calendar that is whole; a day with something on it is told either way, with a line that it may be short.
#[test]
fn nothing_is_said_of_a_whole_calendar_only() {
    let now = Desk.now();
    let e = Desk.events().unwrap();
    assert_eq!(day_words(d(25), now, &e, false), None);
    assert_eq!(day_words(d(28), now, &e, false).unwrap(), "Monday 28 December:\n10:00 Team sync\n14:00 Team sync\nSome entries could not be read.");
}

/// An event is on every day it covers, at every turn of month and year, and says so.
#[test]
fn an_event_of_several_days_is_on_each_of_them() {
    let day = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
    let now = day(2026, 12, 23).and_hms_opt(10, 0, 0).unwrap();
    let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
    let e = vec![
        Event::new("h", "Holiday", day(2026, 12, 23), None).lasting(day(2026, 12, 27), None),
        Event::new("t", "Night train", day(2026, 12, 31), Some(t(22, 0))).lasting(day(2027, 1, 1), Some(day(2027, 1, 1).and_hms_opt(7, 0, 0).unwrap())),
        Event::new("m", "Move out", day(2027, 1, 30), Some(t(18, 0))).lasting(day(2027, 2, 2), Some(day(2027, 2, 2).and_hms_opt(12, 0, 0).unwrap())),
    ];
    let said = |date| day_words(date, now, &e, true).unwrap();
    assert_eq!(said(day(2026, 12, 23)), "Today:\nAll day: Holiday, until Sun 27 December");
    assert_eq!(said(day(2026, 12, 24)), "Tomorrow:\nAll day: Holiday, until Sun 27 December");
    assert_eq!(said(day(2026, 12, 27)), "Sunday 27 December:\nAll day: Holiday");
    assert_eq!(said(day(2026, 12, 28)), "Monday 28 December: nothing in your calendar.");
    assert_eq!(said(day(2026, 12, 31)), "Thursday 31 December:\n22:00 Night train, until Fri 1 January 07:00");
    assert_eq!(said(day(2027, 1, 1)), "Friday 1 January:\nUntil 07:00: Night train");
    assert_eq!(said(day(2027, 1, 31)), "Sunday 31 January:\nAll day: Move out, until Tue 2 February 12:00");
    assert_eq!(said(day(2027, 2, 1)), "Monday 1 February:\nAll day: Move out, until Tue 2 February 12:00");
    assert_eq!(said(day(2027, 2, 2)), "Tuesday 2 February:\nUntil 12:00: Move out");
    assert_eq!(said(day(2027, 1, 30)), "Saturday 30 January:\n18:00 Move out, until Tue 2 February 12:00");
}

/// The direct lane is for a machine with nothing to spare: a sentence costs well under a millisecond's
/// worth of work even at its longest.
#[test]
fn the_longest_sentence_is_read_quickly() {
    let long = format!("add {} to my shopping list", "a ".repeat(85).trim());
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let _ = answer(&long, &Desk);
    }
    assert!(t.elapsed().as_millis() < 2000, "{:?} for 20", t.elapsed());
}

/// Why a listing may be short is said as it is: an entry that could not be read, or Google that was not asked just now.
#[test]
fn a_short_listing_says_why() {
    use crate::Whole;
    let now = Desk.now();
    let e = Desk.events().unwrap();
    let said = |whole: Whole| day_words(d(28), now, &e, whole).unwrap();
    assert!(said(Whole::Yes).ends_with("14:00 Team sync"));
    assert!(said(Whole::Unread).ends_with("\nSome entries could not be read."));
    assert!(said(Whole::NotChecked).ends_with("\nGoogle Calendar was not checked just now."));
    assert_eq!(day_words(d(28), now, &e, true), day_words(d(28), now, &e, Whole::Yes));
    assert_eq!(day_words(d(25), now, &e, Whole::NotChecked), None, "nothing is not said of days that were not checked");
}
