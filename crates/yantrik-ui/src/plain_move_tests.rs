use super::*;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn lunch() -> Was {
    Was { title: "Lunch with Asha".into(), start: day(2026, 12, 30).and_hms_opt(12, 0, 0).unwrap(), all_day: false }
}

fn ask(args: &[&str], was: Option<Was>) -> Option<Plain> {
    let rows: Vec<String> = args.iter().map(|r| r.to_string()).collect();
    move_event(&rows, &|id| (id == "e1").then(|| was.clone()).flatten(), day(2026, 12, 30))
}

fn asked(plain: Option<Plain>) -> Plain {
    assert!(plain.is_some(), "the card kept its old words where a plain question was due");
    plain.unwrap()
}

#[test]
fn a_move_names_the_event_the_calendar_knows_and_the_new_time() {
    let plain = asked(ask(&["date: 2026-12-31", "id: e1", "time: 13:00"], Some(lunch())));
    assert_eq!(plain.title, "Move “Lunch with Asha” to 13:00 on Thursday, 31 December?");
    assert_eq!(plain.facts, "It is moved from 12:00 on Wednesday, 30 December.");
}

#[test]
fn a_date_alone_keeps_the_time_and_a_time_alone_keeps_the_day() {
    let plain = asked(ask(&["date: 2026-12-31", "id: e1"], Some(lunch())));
    assert_eq!(plain.title, "Move “Lunch with Asha” to 12:00 on Thursday, 31 December?");
    let plain = asked(ask(&["id: e1", "time: 09:30"], Some(lunch())));
    assert_eq!(plain.title, "Move “Lunch with Asha” to 09:30 on Wednesday, 30 December?");
}

#[test]
fn another_year_says_the_year_on_both_sides() {
    let plain = asked(ask(&["date: 2027-01-02", "id: e1"], Some(lunch())));
    assert_eq!(plain.title, "Move “Lunch with Asha” to 12:00 on Saturday, 2 January 2027?");
    let mut old = lunch();
    old.start = day(2025, 12, 30).and_hms_opt(8, 5, 0).unwrap();
    let plain = asked(ask(&["date: 2026-12-31", "id: e1"], Some(old)));
    assert_eq!(plain.facts, "It is moved from 08:05 on Tuesday, 30 December 2025.");
}

#[test]
fn an_all_day_event_is_moved_by_its_date_and_has_no_hour() {
    let mut all_day = lunch();
    all_day.all_day = true;
    let plain = asked(ask(&["date: 2026-12-31", "id: e1"], Some(all_day.clone())));
    assert_eq!(plain.title, "Move “Lunch with Asha” to Thursday, 31 December?");
    assert_eq!(plain.facts, "It is moved from all day on Wednesday, 30 December.");
    assert_eq!(ask(&["date: 2026-12-31", "id: e1", "time: 13:00"], Some(all_day)), None, "an hour on an all-day event is not understood");
}

#[test]
fn what_else_the_call_changes_is_said_beside_the_move() {
    let plain = asked(ask(
        &["date: 2026-12-31", "duration_min: 45", "id: e1", "notes: bring the plan", "reminder_minutes: 15", "title: Lunch with “Asha”"],
        Some(lunch()),
    ));
    assert_eq!(plain.title, "Move “Lunch with Asha” to 12:00 on Thursday, 31 December?");
    assert_eq!(
        plain.facts,
        "It is moved from 12:00 on Wednesday, 30 December. It also changes: its title to “Lunch with \\u201cAsha\\u201d”, how long it runs to 45 minutes, its notes, its reminder to 15 minutes before."
    );
}

#[test]
fn an_id_the_calendar_does_not_know_keeps_the_old_card() {
    assert_eq!(ask(&["date: 2026-12-31", "id: e1"], None), None);
    assert_eq!(ask(&["date: 2026-12-31", "id: other"], Some(lunch())), None);
}

#[test]
fn a_call_that_moves_nothing_or_is_not_understood_keeps_the_old_card() {
    for odd in [
        vec!["id: e1", "title: Brunch"],
        vec!["id: e1"],
        vec!["date: 31/12/2026", "id: e1"],
        vec!["date: 2026-12-3", "id: e1"],
        vec!["id: e1", "time: 1pm"],
        vec!["id: e1", "time: 25:00"],
        vec!["date: 2026-12-31"],
        vec!["date: 2026-12-31", "id: e1", "colour: red"],
        vec!["date: 2026-12-31", "id: e1", "duration_min: soon"],
        vec!["date: 2026-12-31", "id: e1", "reminder_minutes: -5"],
        vec!["date: 2026-12-31", "id: e1", "title: "],
        vec!["date: 2026-12-31", "id: e1", "notes: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa… (300 characters in full)"],
        vec!["… and 3 more argument(s); all of them are in `describe shell`", "date: 2026-12-31", "id: e1"],
    ] {
        assert_eq!(ask(&odd, Some(lunch())), None, "{odd:?}");
    }
}

#[test]
fn a_long_title_is_cut_in_the_middle_in_the_question_and_stands_whole_below() {
    let long = format!("Quarterly planning for the whole of the {} team", "very-large-and-distributed".repeat(2));
    let mut was = lunch();
    was.title = long.clone();
    let plain = asked(ask(&["date: 2026-12-31", "id: e1"], Some(was)));
    let inside = plain.title.strip_prefix("Move “").unwrap().split_once("” to ").unwrap().0;
    assert_eq!(inside.chars().count(), 40, "{inside}");
    assert!(inside.contains('…'));
    assert!(plain.facts.contains(&format!("The event is “{long}”.")), "{}", plain.facts);
}

#[test]
fn an_odd_title_cannot_close_the_quotes_or_start_a_line() {
    let mut was = lunch();
    was.title = "A”\nB\u{202e}".into();
    let plain = asked(ask(&["date: 2026-12-31", "id: e1"], Some(was)));
    assert_eq!(plain.title, "Move “A\\u201d\\nB<U+202E>” to 12:00 on Thursday, 31 December?");
}
