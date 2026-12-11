//! What `describe` carries beyond the shape `parity.rs` pins: the day the machine is living in, the
//! names behind the ids, and who the caller was taken to be. These were pinned against the old
//! `main.rs` text, because the closure needed a live window; they are read off the running app now.

use serde_json::json;
use yantrik_app::control::AgentTokenScope;
use yantrik_testing::Call;

use super::{a_week, open, open_at};
use crate::backend::fake::FakeCalendar;
use crate::views::NAMING_CAP;

/// "What is on my calendar today" is the question a calendar exists to answer, and the mind that
/// asked it used to run `date` through the shell to learn which day today even is (#207).
#[test]
fn the_describe_says_which_day_today_is() {
    assert_eq!(open(a_week()).state()["today"], json!("2026-09-23 Wednesday"));
    let f = open_at(FakeCalendar::default(), "2026-01-04 08:00:00");
    assert_eq!(f.state()["today"], json!("2026-01-04 Sunday"));
    f.act("show_month", json!({ "direction": "next" })).unwrap();
    assert_eq!(f.state()["today"], json!("2026-01-04 Sunday"), "today, not the month on screen");
}

/// The id→name index (#54): every event in hand named as a person would say it, never more than
/// the cap, the newest kept, and nothing from outside the range the window read.
#[test]
fn the_describe_publishes_what_its_ids_stand_for() {
    let store = FakeCalendar::default().holding("ev-december", "Far off", "2026-12-01T09:00:00", "2026-12-01T10:00:00");
    for i in 0..NAMING_CAP + 5 {
        let (day, minute) = (1 + i / 60, i % 60);
        let start = format!("2026-09-{day:02}T08:{minute:02}:00");
        let end = format!("2026-09-{day:02}T08:{minute:02}:30");
        store.put(&format!("ev-{i:03}"), &format!("Item {i}"), &start, &end, None);
    }
    let f = open(store);
    let naming = f.state()["naming"].as_object().cloned().unwrap();
    assert_eq!(naming.len(), NAMING_CAP);
    assert_eq!(naming["ev-204"], json!("Item 204, Fri 4 Sep 08:24"));
    assert!(!naming.contains_key("ev-000") && !naming.contains_key("ev-004"), "the oldest are dropped");
    assert!(naming.contains_key("ev-005"));
    assert!(!naming.contains_key("ev-december"), "only the range in hand is named");
}

/// The 31 days held for "Ahead" are not the month on screen: with 150 of 250 events in that tail,
/// the cap must not drop the selected day's events or what `overlaps` points at.
#[test]
fn the_describe_names_the_range_on_screen_not_the_ahead_tail() {
    let store = FakeCalendar::default()
        .holding("ev-a", "Early", "2026-09-23T09:00:00", "2026-09-23T10:00:00")
        .holding("ev-b", "Clash", "2026-09-23T09:30:00", "2026-09-23T10:30:00");
    for i in 0..98 {
        let (day, minute) = (1 + i / 60, i % 60);
        store.put(&format!("in-{i:03}"), "In month", &format!("2026-09-{day:02}T07:{minute:02}:00"), &format!("2026-09-{day:02}T07:{minute:02}:30"), None);
    }
    for i in 0..150 {
        let (day, minute) = (1 + i / 60, i % 60);
        store.put(&format!("tail-{i:03}"), "Next month", &format!("2026-10-{day:02}T08:{minute:02}:00"), &format!("2026-10-{day:02}T08:{minute:02}:30"), None);
    }
    let f = open(store);
    let state = f.state();
    let naming = state["naming"].as_object().cloned().unwrap();
    assert!(naming.keys().all(|k| !k.starts_with("tail-")), "the tail is not named");
    assert_eq!(naming.len(), 100);
    for e in state["events_on_selected_day"].as_array().unwrap() {
        assert!(naming.contains_key(e["id"].as_str().unwrap()), "{e}");
    }
    let overlaps = state["overlaps"].as_array().unwrap();
    assert_eq!(overlaps.len(), 1);
    for o in overlaps {
        assert!(naming.contains_key(o["a"].as_str().unwrap()) && naming.contains_key(o["b"].as_str().unwrap()));
    }
}

/// Each event says whether this caller may take it off unasked, against the identity the machine
/// established for the caller, which `you` reports.
#[test]
fn the_describe_marks_the_callers_own_events() {
    let f = open(a_week());
    let made = f
        .app
        .act_as(Call::new("add_event", json!({ "title": "Mine", "date": "2026-09-23", "time": "11:00" })).as_agent("mind:7"))
        .unwrap();
    f.settled(made).unwrap();
    let state = f.app.model(|m| {
        let _agent = AgentTokenScope::enter(Some("mind:7".into()));
        crate::describe::view(m).state
    });
    assert_eq!(state["you"], json!("agent mind:7"));
    let marks: Vec<(String, bool)> = state["events_on_selected_day"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["title"].as_str().unwrap().to_string(), e["may_delete_unasked"].as_bool().unwrap()))
        .collect();
    assert_eq!(marks, [("Standup".into(), false), ("Mine".into(), true), ("Design review".into(), false)]);
    assert_eq!(f.state()["you"], json!("could not be identified"), "a describe with no caller");
}

/// What a mind wrote into an event's notes is there to read back, long ones cut short; an event
/// with none carries no `notes` key (#1568).
#[test]
fn the_describe_lists_an_events_notes_cut_short() {
    let f = open(a_week());
    f.act("add_event", json!({ "title": "Short", "date": "2026-09-23", "time": "11:00", "notes": "bring the cable" })).unwrap();
    let long = "x".repeat(500);
    f.act("add_event", json!({ "title": "Long", "date": "2026-09-23", "time": "12:00", "notes": long })).unwrap();
    let state = f.state();
    let day = state["events_on_selected_day"].as_array().unwrap();
    let notes = |title: &str| day.iter().find(|e| e["title"] == title).unwrap().get("notes").cloned();
    assert_eq!(notes("Short"), Some(json!("bring the cable")));
    assert_eq!(notes("Standup"), None, "no notes, no key");
    let cut = notes("Long").unwrap();
    let cut = cut.as_str().unwrap();
    assert_eq!(cut.chars().count(), crate::events::NOTES_SHOWN + 1);
    assert!(cut.ends_with('…'));
}

#[test]
fn notes_are_cut_on_a_character_not_a_byte() {
    let text = "é".repeat(300);
    let cut = crate::events::notes_shown(&text);
    assert_eq!(cut.chars().count(), crate::events::NOTES_SHOWN + 1);
    assert_eq!(crate::events::notes_shown("  short  "), "short");
}

/// An event that runs into the shown range from before it is named, with whatever overlaps on the
/// selected day: both ids `overlaps` points at resolve in `naming`.
#[test]
fn the_describe_names_what_runs_into_the_day_from_the_day_before() {
    let store = FakeCalendar::default()
        .holding("ev-x", "Night shift", "2026-08-31T23:00:00", "2026-09-01T02:00:00")
        .holding("ev-y", "Call", "2026-09-01T01:00:00", "2026-09-01T02:00:00");
    let f = open_at(store, "2026-09-01 12:00:00");
    let state = f.state();
    let naming = state["naming"].as_object().cloned().unwrap();
    let overlaps = state["overlaps"].as_array().unwrap();
    assert_eq!(overlaps.len(), 1);
    for id in [&overlaps[0]["a"], &overlaps[0]["b"]] {
        assert!(naming.contains_key(id.as_str().unwrap()), "{id} is not named: {naming:?}");
    }
    assert!(naming.contains_key("ev-x") && naming.contains_key("ev-y"));
}

/// The rail, `describe` and the answers list what the ledger lists: not an event whose start does
/// not read.
#[test]
fn an_event_whose_start_does_not_read_is_listed_by_no_one() {
    let store = FakeCalendar::default()
        .holding("ev-ok", "Fine", "2026-09-23T09:00:00", "2026-09-23T10:00:00")
        .holding("ev-odd", "Odd", "2026-09-23T09:00:00-05:00", "2026-09-23T10:00:00-05:00");
    let f = open(store);
    let on_day = f.state()["events_on_selected_day"].as_array().unwrap().len();
    assert_eq!((on_day, f.agenda()), (1, vec!["Fine".to_string()]));
    let ids = crate::views::ids_on(&f.app.model(|m| m.events.clone()), chrono::NaiveDate::from_ymd_opt(2026, 9, 23).unwrap());
    assert_eq!(ids, ["ev-ok"]);
}
