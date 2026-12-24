use crate::shell::*;
use yantrik_river::record::{EventRec, Guard, MadeRec, Origin, PromiseRec};

#[test]
fn resident_is_known_by_its_names_and_nothing_near_them() {
    for yes in ["resident", "Resident", "yantrik-resident", "yantrik_resident", "/opt/yantrik/bin/yantrik-resident", " resident "] {
        assert!(is_resident(yes), "{yes}");
    }
    for no in ["", "residential", "notes", "yantrik-notes", "president", "resident-evil"] {
        assert!(!is_resident(no), "{no}");
    }
}

#[test]
fn with_the_switch_off_it_is_not_listed_and_nothing_else_is_touched() {
    assert!(!listed("yantrik-resident", false));
    assert!(listed("yantrik-resident", true));
    for other in ["yantrik-notes", "weather", "files"] {
        assert!(listed(other, false) && listed(other, true), "{other}");
    }
}

#[test]
fn it_is_given_the_day_only_when_on_and_only_on_the_persons_own_desktop() {
    assert!(gets_the_day("resident", true, false));
    assert!(!gets_the_day("resident", false, false), "off: not started at all");
    assert!(!gets_the_day("resident", true, true), "a mind's launch, in Mind View: no pipe");
    assert!(!gets_the_day("notes", true, false), "no other app is given the day");
}

#[test]
fn locked_beats_private_beats_open() {
    assert_eq!(guard(false, false), Guard::Open);
    assert_eq!(guard(true, false), Guard::Private);
    assert_eq!(guard(false, true), Guard::Locked);
    assert_eq!(guard(true, true), Guard::Locked);
}

#[test]
fn an_event_of_today_is_placed_by_its_minutes() {
    let e = event_rec("Standup", "2026-12-24T09:00:00", "2026-12-24T09:15:00", false, "2026-12-24").unwrap();
    assert_eq!(e, EventRec { title: "Standup".into(), start: 540.0, end: 555.0 });
    assert!(event_rec("Y", "2026-12-24T09:00", "2026-12-24T09:15", false, "2026-12-24").is_some(), "without seconds");
}

#[test]
fn an_event_of_another_day_or_with_no_hour_is_not_a_knot_and_one_past_midnight_ends_there() {
    assert_eq!(event_rec("x", "2026-12-25T09:00:00", "2026-12-25T10:00:00", false, "2026-12-24"), None);
    assert_eq!(event_rec("x", "2026-12-24", "2026-12-24", true, "2026-12-24"), None, "all day: no hour to put it at");
    assert_eq!(event_rec("x", "nonsense", "nonsense", false, "2026-12-24"), None);
    let late = event_rec("Night", "2026-12-24T23:00:00", "2026-12-25T01:00:00", false, "2026-12-24").unwrap();
    assert_eq!((late.start, late.end), (1380.0, 1439.0));
    let odd = event_rec("Back", "2026-12-24T10:00:00", "2026-12-24T09:00:00", false, "2026-12-24").unwrap();
    assert_eq!(odd.end, odd.start, "an end before the start is no longer than a moment");
}

#[test]
fn a_promise_with_a_due_time_today_is_a_knot_that_is_not_done() {
    let midnight = 1_000_000.0;
    let p = promise_rec("Send the plan", midnight + 9.5 * 3600.0, midnight).unwrap();
    assert_eq!(p, PromiseRec { text: "Send the plan".into(), due: 570.0, done: false });
    assert_eq!(promise_rec("x", midnight - 1.0, midnight), None, "yesterday's");
    assert_eq!(promise_rec("x", midnight + 86_400.0, midnight), None, "tomorrow's");
}

#[test]
fn a_receipt_that_is_done_today_is_made_and_its_words_come_from_the_receipt() {
    let midnight = 1_000_000;
    let m = made_rec("Calendar", "create_event", "Dentist", midnight + 630 * 60, midnight).unwrap();
    assert_eq!(m, MadeRec { what: "Calendar: create event, Dentist".into(), at: 630.0 });
    let bare = made_rec("notes", "append_note", "", midnight + 60, midnight).unwrap();
    assert_eq!(bare.what, "Notes: append note");
    assert_eq!(made_rec("a", "b", "", midnight - 1, midnight), None);
}

#[test]
fn only_what_has_a_real_place_to_open_is_openable() {
    assert_eq!(opens(Origin::Event(0)), Some(Opens::Calendar));
    assert_eq!(opens(Origin::Promise(3)), Some(Opens::Notes));
    assert_eq!(opens(Origin::Made(1)), None, "there is no receipts screen yet");
    assert_eq!(opens(Origin::Mail(0)), None, "mail is not wired");
    assert!(openable(Origin::Event(0)) && !openable(Origin::Made(0)));
}
