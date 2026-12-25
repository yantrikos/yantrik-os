use crate::shell::*;
use yantrik_river::record::{EventRec, Guard, MadeRec, Origin, PromiseRec, Source};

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

const OURS: &str = "/opt/yantrik/bin/yantrik-resident";

#[test]
fn the_pipe_goes_to_the_installed_program_and_only_for_the_person() {
    use std::path::Path;
    let ours = Path::new(OURS);
    assert!(gets_the_day(ours, ours, true, true));
    assert!(!gets_the_day(ours, ours, false, true), "off: not started at all");
    assert!(!gets_the_day(ours, ours, true, false), "a mind asked: the person's road or not, no pipe");
    assert_eq!(no_pipe_because(ours, ours, true, false), Some("it was not the person who asked"));
    assert_eq!(no_pipe_because(ours, ours, true, true), None);
}

#[test]
fn a_program_of_the_persons_own_with_the_installed_name_is_given_nothing() {
    use std::path::Path;
    let ours = Path::new(OURS);
    for other in ["/home/p/bin/yantrik-resident", "/opt/yantrik/bin/yantrik-notes", "yantrik-resident", "/opt/yantrik/bin/../bin/yantrik-resident", "/tmp/opt/yantrik/bin/yantrik-resident", ""] {
        assert!(!gets_the_day(Path::new(other), ours, true, true), "{other:?}");
        assert_eq!(no_pipe_because(Path::new(other), ours, true, true), Some("the program is not the installed Resident"), "{other:?}");
    }
}

#[test]
fn a_guard_for_running_residents_forgets_only_their_own_numbers() {
    let slot = Slot::new();
    assert!(slot.take().is_empty());
    slot.set(41);
    slot.clear(40);
    assert_eq!(slot.take(), vec![41], "another's exit does not clear ours, and ours is ended only by taking it");
    assert!(slot.take().is_empty(), "taken once");
    slot.set(7);
    slot.clear(7);
    assert!(slot.take().is_empty(), "it exited: switching off signals nobody");
    slot.set(9);
    slot.set(10);
    slot.clear(9);
    assert_eq!(slot.take(), vec![10], "a late exit of the first does not clear the second");
}

#[test]
fn two_starts_at_once_are_both_held_and_switching_off_ends_both() {
    let slot = Slot::new();
    slot.set(21);
    slot.set(22);
    slot.set(22);
    let mut both = slot.take();
    both.sort_unstable();
    assert_eq!(both, vec![21, 22], "each once");
    assert!(slot.take().is_empty());
    slot.set(31);
    slot.set(32);
    slot.clear(31);
    assert_eq!(slot.take(), vec![32], "one exits, the other is still ours");
}

#[test]
fn an_all_day_event_of_today_and_one_that_began_before_are_records() {
    assert_eq!(event_rec("Offsite", "2026-12-24", "2026-12-25", true, "2026-12-24"), Some(EventRec::all_day("Offsite")));
    assert_eq!(event_rec("Offsite", "2026-12-24T00:00:00", "2026-12-24T23:59:59", true, "2026-12-24"), Some(EventRec::all_day("Offsite")));
    assert_eq!(event_rec("Fair", "2026-12-22", "2026-12-26", true, "2026-12-24"), Some(EventRec::all_day("Fair")), "a several-day all-day event covers today");
    assert_eq!(event_rec("Retreat", "2026-12-23T22:00:00", "2026-12-24T11:00:00", false, "2026-12-24"), Some(EventRec::carried("Retreat", 660.0)));
    assert_eq!(event_rec("Long", "2026-12-23T22:00:00", "2026-12-25T11:00:00", false, "2026-12-24"), Some(EventRec::carried("Long", 1439.0)));
}

#[test]
fn a_promise_the_agenda_only_inferred_is_left_out_as_told_rs_leaves_it_out() {
    let midnight = 1_000_000.0;
    assert_eq!(promise_rec("Send", midnight + 3600.0, midnight, true), None);
    assert!(promise_rec("Send", midnight + 3600.0, midnight, false).is_some());
}

#[test]
fn receipts_through_the_checked_read_say_when_they_cannot_be_read_and_an_unwritten_ledger_is_empty() {
    let f = |n: &u32| Some(MadeRec { what: format!("n{n}"), at: *n as f32, ..MadeRec::default() });
    assert_eq!(made_source(Ledger::Read(vec![1u32, 2]), f), Source::Read(vec![MadeRec { what: "n1".into(), at: 1.0, ..MadeRec::default() }, MadeRec { what: "n2".into(), at: 2.0, ..MadeRec::default() }]));
    assert_eq!(made_source(Ledger::Absent::<u32>, f), Source::Read(vec![]), "a ledger never written is nothing made");
    assert_eq!(made_source(Ledger::Unreadable::<u32>, f), Source::Unreadable, "a file that cannot be read is said, not read as empty");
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
    assert_eq!(e, EventRec::timed("Standup", 540.0, 555.0));
    assert!(event_rec("Y", "2026-12-24T09:00", "2026-12-24T09:15", false, "2026-12-24").is_some(), "without seconds");
}

#[test]
fn an_event_of_another_day_or_with_no_hour_is_not_a_knot_and_one_past_midnight_ends_there() {
    assert_eq!(event_rec("x", "2026-12-25T09:00:00", "2026-12-25T10:00:00", false, "2026-12-24"), None);
    assert_eq!(event_rec("x", "2026-12-22T09:00:00", "2026-12-23T10:00:00", false, "2026-12-24"), None, "ended yesterday");
    assert_eq!(event_rec("x", "2026-12-25", "2026-12-25", true, "2026-12-24"), None, "an all-day event of tomorrow");
    assert_eq!(event_rec("x", "2026-12-20", "2026-12-23", true, "2026-12-24"), None, "an all-day event that ended before today");
    assert_eq!(event_rec("x", "nonsense", "nonsense", false, "2026-12-24"), None);
    let late = event_rec("Night", "2026-12-24T23:00:00", "2026-12-25T01:00:00", false, "2026-12-24").unwrap();
    assert_eq!((late.start, late.end), (1380.0, 1439.0));
    let odd = event_rec("Back", "2026-12-24T10:00:00", "2026-12-24T09:00:00", false, "2026-12-24").unwrap();
    assert_eq!(odd.end, odd.start, "an end before the start is no longer than a moment");
}

#[test]
fn a_promise_with_a_due_time_today_is_a_knot_that_is_not_done() {
    let midnight = 1_000_000.0;
    let p = promise_rec("Send the plan", midnight + 9.5 * 3600.0, midnight, false).unwrap();
    assert_eq!(p, PromiseRec { text: "Send the plan".into(), due: 570.0, done: false });
    assert_eq!(promise_rec("x", midnight - 1.0, midnight, false), None, "yesterday's");
    assert_eq!(promise_rec("x", midnight + 86_400.0, midnight, false), None, "tomorrow's");
}

#[test]
fn only_what_has_a_real_place_to_open_is_openable() {
    assert_eq!(opens(Origin::Event(0)), Some(Opens::Calendar));
    assert_eq!(opens(Origin::Promise(3)), Some(Opens::Notes));
    assert_eq!(opens(Origin::Made(1)), None, "there is no receipts screen yet");
    assert_eq!(opens(Origin::Mail(0)), None, "mail is not wired");
    assert!(openable(Origin::Event(0)) && !openable(Origin::Made(0)));
}

#[test]
fn with_the_switch_off_resident_is_not_started_under_any_name_or_by_its_program() {
    assert!(refusal("resident", "yantrik-resident", true, false).is_some());
    assert!(refusal("my-river", "/opt/yantrik/bin/yantrik-resident", true, false).is_some(), "another id for the same program");
    assert!(refusal("my-river", "river", true, false).is_some(), "resolved to the installed program");
    assert!(refusal("resident", "yantrik-resident", true, true).is_none());
    assert!(refusal("notes", "yantrik-notes", false, false).is_none(), "no other app is touched");
}

#[test]
fn an_event_whose_time_cannot_be_read_is_told_apart_from_one_that_is_not_today() {
    use crate::shell::{event_read, EventRead};
    let read = |s: &str, e: &str, all_day| event_read("X", s, e, all_day, "2026-12-24");
    assert!(matches!(read("2026-12-24T09:00:00", "2026-12-24T10:00:00", false), EventRead::Rec(_)));
    assert!(matches!(read("2026-12-25T09:00:00", "2026-12-25T10:00:00", false), EventRead::NotToday), "tomorrow's");
    assert!(matches!(read("2026-12-20T09:00:00", "2026-12-20T10:00:00", false), EventRead::NotToday), "last week's");
    assert!(matches!(read("sometime", "later", false), EventRead::Unreadable));
    assert!(matches!(read("", "", false), EventRead::Unreadable));
    assert!(matches!(read("2026-12-24T25:00:00", "2026-12-24T26:00:00", false), EventRead::Unreadable), "an hour that does not exist");
    assert!(matches!(read("garbled", "garbled", true), EventRead::Unreadable), "an all-day event with no date");
    assert!(matches!(read("2026-12-23T22:00:00", "no end", false), EventRead::Unreadable), "began before today and its end cannot be read");
    assert!(matches!(read("2026-12-24", "2026-12-25", true), EventRead::Rec(_)));
}

#[test]
fn the_installed_resident_is_started_by_its_resolved_path_and_without_arguments() {
    use crate::shell::start_for;
    use std::path::PathBuf;
    let (p, a) = start_for(Some(PathBuf::from("/opt/yantrik/bin/yantrik-resident")), PathBuf::from("/usr/local/bin/link-to-it"), &["--evil", "x"]);
    assert_eq!(p, PathBuf::from("/opt/yantrik/bin/yantrik-resident"), "the resolved path, not the one asked for");
    assert!(a.is_empty(), "no argument from a desktop entry");
    let (p, a) = start_for(None, PathBuf::from("/usr/bin/notes"), &["a", "b"]);
    assert_eq!((p, a), (PathBuf::from("/usr/bin/notes"), &["a", "b"][..]), "every other launch is as it was");
}

fn ev<'a>(key: &'a str, title: &'a str, start: &'a str, end: &'a str) -> GreetEvent<'a> {
    GreetEvent { key, title, start, end, all_day: false }
}

#[test]
fn the_greeting_says_what_the_river_says_while_an_event_is_on() {
    let standup = ev("s", "Stand-up", "2026-12-25T10:00:00", "2026-12-25T10:30:00");
    let g = greeting(&[standup], "2026-12-25", 617.0);
    assert_eq!(g.says, "Stand-up is on until 10:30.", "at 10:17 it was still \"Stand-up is at 10.\"");
    assert!(g.over.is_empty());
    assert_eq!(g.on, vec!["s".to_string()]);
}

#[test]
fn after_its_end_the_event_is_over_and_the_greeting_says_the_next_thing() {
    let events = [ev("s", "Stand-up", "2026-12-25T10:00:00", "2026-12-25T10:30:00"), ev("r", "Review", "2026-12-25T11:00:00", "2026-12-25T11:45:00")];
    let g = greeting(&events, "2026-12-25", 640.0);
    assert_eq!(g.says, "Review is in 20 minutes.");
    assert_eq!((g.over, g.on), (vec!["s".to_string()], vec![]));
    // Nothing follows: the river would say "Nothing more today." only if it had read everything; the greeting has read
    // the calendar alone, so it says nothing of its own.
    let g = greeting(&events[..1], "2026-12-25", 640.0);
    assert_eq!(g.says, "");
    assert_eq!(g.over, vec!["s".to_string()]);
}

#[test]
fn an_event_not_yet_begun_is_not_over_and_one_that_began_an_hour_ago_is_on() {
    let plants = ev("p", "Water the plants", "2026-12-25T08:00:00", "2026-12-25T10:00:00");
    let g = greeting(&[plants], "2026-12-25", 545.0);
    assert_eq!(g.says, "Water the plants is on until 10:00.", "at 09:05 it said \"water the plants is at 8.\"");
    let later = ev("l", "Lunch", "2026-12-25T12:00:00", "2026-12-25T13:00:00");
    let g = greeting(&[later], "2026-12-25", 545.0);
    assert!(g.over.is_empty());
    assert_eq!(g.says, "Lunch is in 2 hours 55 minutes.");
}

#[test]
fn an_event_that_cannot_be_read_is_never_over_and_never_dropped_into_nothing() {
    let broken = ev("b", "Odd", "not a time", "x");
    let g = greeting(&[broken], "2026-12-25", 600.0);
    assert!(g.over.is_empty());
    assert_eq!(g.says, "Part of your day could not be read.");
}
