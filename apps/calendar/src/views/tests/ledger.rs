//! The day's ledger: order, length, free time, overlaps, "now", who added it, and the words.

use chrono::{NaiveDate, NaiveDateTime};

use super::super::{ledger, Kind, Ledger, Row};
use crate::events::CalEvent;

fn ev(id: &str, title: &str, start: &str, end: &str) -> CalEvent {
    CalEvent {
        id: id.into(),
        title: title.into(),
        start: start.into(),
        end: end.into(),
        notes: String::new(),
        is_all_day: false,
        creator: None,
        place: None,
        stamp: String::new(),
    }
}

fn all_day(id: &str, title: &str, day: &str) -> CalEvent {
    CalEvent { is_all_day: true, ..ev(id, title, &format!("{day}T00:00:00"), &format!("{day}T23:59:59")) }
}

fn at(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

/// Thursday 10 December 2026, 14:20 by default.
fn on(events: &[CalEvent], date: &str, now: &str) -> Ledger {
    ledger(events, day(date), at(now), |id| id.to_uppercase())
}

fn today(events: &[CalEvent]) -> Ledger {
    on(events, "2026-12-10", "2026-12-10 14:20")
}

/// A row as one line: "kind start-end title [past]".
fn line(r: &Row) -> String {
    let kind = match r.kind {
        Kind::Event => "event",
        Kind::Free => "free",
        Kind::Now => "now",
    };
    let times = match (r.start.as_str(), r.end.as_str()) {
        (s, "") => s.to_string(),
        (s, e) => format!("{s}-{e}"),
    };
    format!("{kind} {times} {}{}", r.title, if r.past { " (past)" } else { "" })
}

fn lines(l: &Ledger) -> Vec<String> {
    l.rows.iter().map(line).collect()
}

#[test]
fn order_puts_all_day_first_then_start_then_end_then_id() {
    let events = [
        ev("c", "Late", "2026-12-11T16:00:00", "2026-12-11T17:00:00"),
        ev("b", "Same start, longer", "2026-12-11T09:00:00", "2026-12-11T11:00:00"),
        ev("a", "Same start", "2026-12-11T09:00:00", "2026-12-11T10:00:00"),
        ev("z", "Same times, later id", "2026-12-11T09:00:00", "2026-12-11T10:00:00"),
        all_day("d", "Holiday", "2026-12-11"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    let titles: Vec<&str> = l.rows.iter().filter(|r| r.kind == Kind::Event).map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Holiday", "Same start", "Same times, later id", "Same start, longer", "Late"]);
    assert_eq!(l.rows[0].start, "All day");
    assert_eq!((l.rows[0].end.as_str(), l.rows[0].length.as_str()), ("", ""), "no end and no length");
    assert_eq!(l.ids(), ["d", "a", "z", "b", "c"], "the trash icon's row is the position in this order");
}

#[test]
fn an_event_from_an_earlier_day_shows_its_start_with_that_day_and_one_to_a_later_day_its_end() {
    let events = [
        ev("a", "Night shift", "2026-12-08T23:30:00", "2026-12-11T01:00:00"),
        ev("b", "Handover", "2026-12-11T09:00:00", "2026-12-11T10:00:00"),
    ];
    let l = on(&events, "2026-12-10", "2026-12-09 12:00");
    assert_eq!((l.rows[0].start.as_str(), l.rows[0].end.as_str()), ("Tue 23:30", "Fri 01:00"));
    assert_eq!(l.rows.len(), 1, "no free time before or after an event that fills the day: {:?}", lines(&l));
    // Free time is measured only inside the day shown: on the 11th it ends at 01:00.
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    assert_eq!(
        lines(&l),
        ["event Tue 23:30-01:00 Night shift", "free 01:00 Free · 8 h", "event 09:00-10:00 Handover", "free 10:00 Free from 10:00"]
    );
}

#[test]
fn length_reads_as_minutes_hours_and_hours_and_minutes_and_a_moment_has_none() {
    let events = [
        ev("a", "Quick", "2026-12-11T09:00:00", "2026-12-11T09:15:00"),
        ev("b", "Hour", "2026-12-11T10:00:00", "2026-12-11T11:00:00"),
        ev("c", "Long", "2026-12-11T12:00:00", "2026-12-11T14:30:00"),
        ev("d", "Moment", "2026-12-11T15:00:00", "2026-12-11T15:00:00"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    let lengths: Vec<&str> = l.rows.iter().filter(|r| r.kind == Kind::Event).map(|r| r.length.as_str()).collect();
    assert_eq!(lengths, ["15 min", "1 h", "2 h 30", ""]);
    assert_eq!(l.rows.iter().find(|r| r.title == "Moment").unwrap().end, "", "a moment has no end to show");
}

#[test]
fn free_time_lies_between_events_before_the_first_after_08_and_after_the_last_before_21() {
    let events = [
        ev("a", "One", "2026-12-11T10:00:00", "2026-12-11T11:00:00"),
        ev("b", "Two", "2026-12-11T11:10:00", "2026-12-11T12:00:00"),
        ev("c", "Three", "2026-12-11T12:30:00", "2026-12-11T17:30:00"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    assert_eq!(
        lines(&l),
        [
            "free  Free until 10:00",
            "event 10:00-11:00 One",
            "event 11:10-12:00 Two",
            "free 12:00 Free · 30 min",
            "event 12:30-17:30 Three",
            "free 17:30 Free from 17:30",
        ]
    );
}

#[test]
fn a_gap_of_under_15_minutes_is_not_a_row_and_a_day_that_runs_08_to_21_has_no_free_rows() {
    let events = [
        ev("a", "Early", "2026-12-11T08:00:00", "2026-12-11T10:00:00"),
        ev("b", "Soon", "2026-12-11T10:14:00", "2026-12-11T20:00:00"),
        ev("c", "Late", "2026-12-11T20:00:00", "2026-12-11T21:00:00"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    assert!(l.rows.iter().all(|r| r.kind == Kind::Event), "{:?}", lines(&l));
}

#[test]
fn an_event_inside_a_longer_one_makes_no_gap() {
    let events = [
        ev("a", "Workshop", "2026-12-11T09:00:00", "2026-12-11T15:00:00"),
        ev("b", "Call", "2026-12-11T10:00:00", "2026-12-11T10:30:00"),
        ev("c", "After", "2026-12-11T15:10:00", "2026-12-11T16:00:00"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    let free: Vec<&str> = l.rows.iter().filter(|r| r.kind == Kind::Free).map(|r| r.title.as_str()).collect();
    assert_eq!(free, ["Free until 09:00", "Free from 16:00"], "the 10:30 to 15:00 stretch is not free");
}

#[test]
fn a_day_with_no_timed_event_has_no_free_rows_and_all_day_events_make_none() {
    let l = on(&[all_day("a", "Holiday", "2026-12-11")], "2026-12-11", "2026-12-10 12:00");
    assert_eq!(l.rows.len(), 1);
    assert!(l.free.is_empty());
    assert_eq!(on(&[], "2026-12-11", "2026-12-10 12:00").rows, []);
}

#[test]
fn overlaps_say_so_on_both_events_with_the_longest_first_and_how_many_more() {
    let events = [
        ev("a", "Call with Priya", "2026-12-11T10:00:00", "2026-12-11T11:00:00"),
        ev("b", "Review", "2026-12-11T10:30:00", "2026-12-11T11:30:00"),
        ev("c", "Lunch", "2026-12-11T10:50:00", "2026-12-11T12:00:00"),
        ev("d", "Back to back", "2026-12-11T12:00:00", "2026-12-11T13:00:00"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    let said = |title: &str| l.rows.iter().find(|r| r.title == title).unwrap().overlap.clone();
    assert_eq!(said("Call with Priya"), "Overlaps Review by 30 min, and 1 more");
    assert_eq!(said("Review"), "Overlaps Lunch by 40 min, and 1 more");
    assert_eq!(said("Lunch"), "Overlaps Review by 40 min, and 1 more");
    assert_eq!(said("Back to back"), "", "touching is not overlapping");
    let pairs: Vec<(&str, &str, i64)> = l.overlaps.iter().map(|c| (c.a.as_str(), c.b.as_str(), c.minutes)).collect();
    assert_eq!(pairs, [("a", "b", 30), ("a", "c", 10), ("b", "c", 40)]);
}

#[test]
fn one_overlap_is_said_plainly_and_all_day_events_never_overlap() {
    let events = [
        ev("a", "Call with Priya", "2026-12-11T10:00:00", "2026-12-11T11:00:00"),
        ev("b", "Review", "2026-12-11T10:30:00", "2026-12-11T11:30:00"),
        all_day("c", "Holiday", "2026-12-11"),
    ];
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    let said = |title: &str| l.rows.iter().find(|r| r.title == title).unwrap().overlap.clone();
    assert_eq!(said("Review"), "Overlaps Call with Priya by 30 min");
    assert_eq!(said("Holiday"), "");
}

#[test]
fn today_dims_what_has_ended_and_puts_now_among_the_rows_splitting_the_free_time_it_is_in() {
    let events = [
        ev("a", "Standup", "2026-12-10T09:30:00", "2026-12-10T10:00:00"),
        ev("b", "Planning", "2026-12-10T15:00:00", "2026-12-10T16:00:00"),
    ];
    let l = today(&events);
    assert_eq!(
        lines(&l),
        ["free  Free until 09:30 (past)", "event 09:30-10:00 Standup (past)", "free 10:00 Free · 4 h 20 (past)",
         "now 14:20 ", "free 14:20 Free · 40 min", "event 15:00-16:00 Planning", "free 16:00 Free from 16:00"]
    );
}

#[test]
fn now_comes_after_every_row_that_has_started_and_before_the_first_that_has_not() {
    let events = [
        ev("a", "Dentist", "2026-12-10T14:00:00", "2026-12-10T15:00:00"),
        ev("b", "Later", "2026-12-10T15:30:00", "2026-12-10T16:00:00"),
    ];
    // Now is inside the first event: it comes after that row, before the free time after it.
    let l = today(&events);
    let at_now = l.rows.iter().position(|r| r.kind == Kind::Now).unwrap();
    assert_eq!(l.rows[at_now - 1].title, "Dentist");
    assert!(!l.rows[at_now - 1].past, "running, not ended");
    assert_eq!(l.rows[at_now + 1].title, "Free · 30 min");
    // And exactly one.
    assert_eq!(l.rows.iter().filter(|r| r.kind == Kind::Now).count(), 1);
}

#[test]
fn a_free_row_before_the_first_event_that_holds_now_keeps_its_words_on_the_part_after_now() {
    let events = [ev("a", "Standup", "2026-12-10T09:30:00", "2026-12-10T10:00:00")];
    let l = on(&events, "2026-12-10", "2026-12-10 08:40");
    assert_eq!(lines(&l), ["now 08:40 ", "free  Free until 09:30", "event 09:30-10:00 Standup", "free 10:00 Free from 10:00"]);
}

#[test]
fn a_free_row_after_the_last_event_that_holds_now_is_split_and_counts_from_now() {
    let events = [ev("a", "Standup", "2026-12-10T09:30:00", "2026-12-10T10:00:00")];
    let l = on(&events, "2026-12-10", "2026-12-10 11:15");
    assert_eq!(
        lines(&l),
        ["free  Free until 09:30 (past)", "event 09:30-10:00 Standup (past)", "free 10:00 Free · 1 h 15 (past)",
         "now 11:15 ", "free 11:15 Free from 11:15"]
    );
}

#[test]
fn other_days_have_no_now_row_and_days_before_today_are_all_past() {
    let events = [ev("a", "Standup", "2026-12-09T09:30:00", "2026-12-09T10:00:00")];
    let yesterday = on(&events, "2026-12-09", "2026-12-10 14:20");
    assert!(yesterday.rows.iter().all(|r| r.kind != Kind::Now && r.past), "{:?}", lines(&yesterday));
    let tomorrow_events = [ev("a", "Standup", "2026-12-11T09:30:00", "2026-12-11T10:00:00")];
    let tomorrow = on(&tomorrow_events, "2026-12-11", "2026-12-10 14:20");
    assert!(tomorrow.rows.iter().all(|r| r.kind != Kind::Now && !r.past), "{:?}", lines(&tomorrow));
}

#[test]
fn a_mind_that_added_an_event_is_named_and_anyone_else_is_not() {
    let mut a = ev("a", "Brief", "2026-12-11T10:00:00", "2026-12-11T11:00:00");
    a.creator = Some("agent hermes:main".into());
    let mut b = ev("b", "Mine", "2026-12-11T12:00:00", "2026-12-11T13:00:00");
    b.creator = Some("yantrik-calendar".into());
    let mut c = ev("c", "Odd", "2026-12-11T14:00:00", "2026-12-11T15:00:00");
    c.creator = Some("agent :x".into());
    let d = ev("d", "Nobody", "2026-12-11T16:00:00", "2026-12-11T17:00:00");
    let l = on(&[a, b, c, d], "2026-12-11", "2026-12-10 12:00");
    let by = |title: &str| l.rows.iter().find(|r| r.title == title).unwrap().by_y.clone();
    assert_eq!(by("Brief"), "HERMES added this", "the name the caller's mapping gives");
    assert_eq!(by("Mine"), "");
    assert_eq!(by("Odd"), "A mind added this", "an agent whose id names nothing is still a mind's");
    assert_eq!(by("Nobody"), "");
}

#[test]
fn a_mind_with_no_name_is_a_mind() {
    let mut a = ev("a", "Brief", "2026-12-11T10:00:00", "2026-12-11T11:00:00");
    a.creator = Some("agent :x".into());
    let l = ledger(&[a], day("2026-12-11"), at("2026-12-10 12:00"), |_| String::new());
    assert_eq!(l.rows.iter().find(|r| r.title == "Brief").unwrap().by_y, "A mind added this");
    assert_eq!(super::super::mind_called("hermes"), "Hermes");
    assert_eq!(super::super::mind_called(""), "");
}

#[test]
fn the_note_is_the_first_line_that_says_anything_and_the_place_is_kept() {
    let mut a = ev("a", "Dentist", "2026-12-11T10:00:00", "2026-12-11T11:00:00");
    a.notes = "\n  \n  bring the form  \nsecond line".into();
    a.place = Some("12 High St".into());
    let l = on(&[a, ev("b", "Bare", "2026-12-11T12:00:00", "2026-12-11T13:00:00")], "2026-12-11", "2026-12-10 12:00");
    assert_eq!((l.rows[1].note.as_str(), l.rows[1].place.as_str()), ("bring the form", "12 High St"));
    assert_eq!((l.rows[3].note.as_str(), l.rows[3].place.as_str()), ("", ""));
}

#[test]
fn the_title_names_the_day_and_the_year_only_when_it_is_not_this_year() {
    let l = today(&[]);
    assert_eq!(l.title, "Thursday 10 December");
    let next = on(&[], "2027-12-10", "2026-12-10 14:20");
    assert_eq!(next.title, "Friday 10 December 2027");
}

#[test]
fn from_now_counts_the_days_from_today() {
    let said = |date: &str| on(&[], date, "2026-12-10 14:20").from_now;
    assert_eq!(
        ["2026-12-10", "2026-12-11", "2026-12-09", "2026-12-16", "2026-12-04"].map(said),
        ["TODAY", "TOMORROW", "YESTERDAY", "IN 6 DAYS", "6 DAYS AGO"]
    );
}

#[test]
fn the_sum_of_today_counts_what_is_still_to_come_and_when_the_next_is() {
    let events = [
        ev("a", "One", "2026-12-10T08:00:00", "2026-12-10T09:00:00"),
        ev("b", "Two", "2026-12-10T10:00:00", "2026-12-10T11:00:00"),
        ev("c", "Three", "2026-12-10T11:00:00", "2026-12-10T12:00:00"),
        ev("d", "Four", "2026-12-10T15:00:00", "2026-12-10T16:00:00"),
        ev("e", "Five", "2026-12-10T17:00:00", "2026-12-10T18:00:00"),
    ];
    assert_eq!(today(&events).sum, "5 events · 2 still to come · next in 40 min");
    assert_eq!(on(&events, "2026-12-10", "2026-12-10 18:30").sum, "5 events · all done");
    assert_eq!(on(&events, "2026-12-10", "2026-12-10 10:30").sum, "5 events · 3 still to come · now: Two · next in 30 min");
    assert_eq!(on(&events[3..4], "2026-12-10", "2026-12-10 15:30").sum, "1 event · now: Four");
    assert_eq!(today(&[]).sum, "");
}

#[test]
fn the_sum_of_another_day_says_how_long_is_booked_counting_an_overlap_once() {
    let events = [
        ev("a", "One", "2026-12-11T09:00:00", "2026-12-11T10:00:00"),
        ev("b", "Two", "2026-12-11T09:30:00", "2026-12-11T11:00:00"),
        ev("c", "Three", "2026-12-11T13:00:00", "2026-12-11T14:30:00"),
    ];
    assert_eq!(on(&events, "2026-12-11", "2026-12-10 12:00").sum, "3 events · 3 h 30 booked");
    assert_eq!(on(&events[..1], "2026-12-11", "2026-12-10 12:00").sum, "1 event · 1 h booked");
    let only_all_day = [all_day("d", "Holiday", "2026-12-11")];
    assert_eq!(on(&only_all_day, "2026-12-11", "2026-12-10 12:00").sum, "1 event");
}

#[test]
fn the_free_time_a_mind_is_told_is_the_free_rows_unsplit_between_08_and_21() {
    let events = [
        ev("a", "Standup", "2026-12-10T09:30:00", "2026-12-10T10:00:00"),
        ev("b", "Planning", "2026-12-10T15:00:00", "2026-12-10T16:00:00"),
    ];
    let l = today(&events);
    let spans: Vec<(&str, &str, i64)> = l.free.iter().map(|g| (g.from.as_str(), g.to.as_str(), g.minutes)).collect();
    assert_eq!(spans, [("08:00", "09:30", 90), ("10:00", "15:00", 300), ("16:00", "21:00", 300)]);
}


/// `now` as the app's clock gives it: with seconds and a fraction ("2026-12-10 10:20:00.3").
fn at_exact(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").unwrap()
}

fn on_exact(events: &[CalEvent], date: &str, now: &str) -> Ledger {
    ledger(events, day(date), at_exact(now), |id| id.to_uppercase())
}

fn two_hours() -> [CalEvent; 2] {
    [
        ev("a", "One", "2026-12-10T09:00:00", "2026-12-10T10:00:00"),
        ev("b", "Two", "2026-12-10T11:00:00", "2026-12-10T12:00:00"),
    ]
}

#[test]
fn a_now_with_seconds_at_a_gaps_start_reads_the_gaps_full_length() {
    let l = on_exact(&two_hours(), "2026-12-10", "2026-12-10 10:00:00.3");
    let all = lines(&l);
    assert!(all.iter().any(|r| r == "free 10:00 Free · 1 h"), "the gap reads its full length: {all:?}");
    assert!(!all.iter().any(|r| has_number(r, "0 min")), "no 0 min row: {all:?}");
}

#[test]
fn a_now_with_seconds_one_minute_before_an_event_says_next_in_1_min() {
    let l = on_exact(&two_hours(), "2026-12-10", "2026-12-10 10:59:00.3");
    assert!(l.sum.contains("next in 1 min"), "{}", l.sum);
    assert!(!lines(&l).iter().any(|r| has_number(r, "0 min")), "{:?}", lines(&l));
}

#[test]
fn a_now_with_a_fraction_counts_whole_minutes_from_the_minute() {
    let l = on_exact(&two_hours(), "2026-12-10", "2026-12-10 10:20:00.3");
    assert!(l.sum.contains("next in 40 min"), "{}", l.sum);
    assert!(lines(&l).iter().any(|r| r.contains("Free · 40 min")), "{:?}", lines(&l));
    assert!(!lines(&l).iter().any(|r| r.contains("39 min")), "{:?}", lines(&l));
}

/// Whether `text` holds `needle` as a whole number ("0 min", not the end of "30 min").
fn has_number(text: &str, needle: &str) -> bool {
    text.match_indices(needle).any(|(at, _)| !text[..at].ends_with(|c: char| c.is_ascii_digit()))
}

#[test]
fn no_minute_of_a_busy_day_reads_0_min_0_h_or_1_events() {
    let events = [
        ev("a", "One", "2026-12-10T09:00:00", "2026-12-10T10:00:00"),
        ev("b", "Two", "2026-12-10T10:00:00", "2026-12-10T10:30:00"),
        ev("c", "Three", "2026-12-10T11:00:00", "2026-12-10T12:00:00"),
        ev("d", "Four", "2026-12-10T12:14:00", "2026-12-10T12:15:00"),
        ev("e", "Five", "2026-12-10T15:00:00", "2026-12-10T15:00:00"),
    ];
    for minute in 0..24 * 60 {
        let now = format!("2026-12-10 {:02}:{:02}:00.3", minute / 60, minute % 60);
        let l = on_exact(&events, "2026-12-10", &now);
        let mut text = lines(&l);
        text.push(l.sum.clone());
        text.extend(l.rows.iter().map(|r| r.length.clone()));
        for t in &text {
            assert!(
                !has_number(t, "0 min") && !has_number(t, "0 h") && !t.contains("1 events"),
                "at {now}: {t:?} in {text:?}"
            );
        }
    }
}

#[test]
fn an_event_cut_at_midnight_overlaps_by_the_minutes_inside_the_day_shown() {
    let events = [
        ev("a", "Night", "2026-12-10T22:00:00", "2026-12-11T02:00:00"),
        ev("b", "Late", "2026-12-10T23:00:00", "2026-12-11T03:00:00"),
    ];
    let l = on(&events, "2026-12-10", "2026-12-10 12:00");
    assert_eq!(l.overlaps.iter().map(|c| c.minutes).collect::<Vec<_>>(), [60], "23:00 to midnight");
    let l = on(&events, "2026-12-11", "2026-12-10 12:00");
    assert_eq!(l.overlaps.iter().map(|c| c.minutes).collect::<Vec<_>>(), [120], "midnight to 02:00");
}
