//! What the desktop's plain-command lane (`yantrik-say`, #1971) sends to Calendar, through Calendar's real dispatch.
//!
//! The lane's tests alone only held its idea of its own arguments: round 1 sent `start` and `end`, which belong to
//! the calendar service, and `add_event` wants `date` and `time`, so Add failed every time. Here the steps the lane
//! itself builds for a reminder, an event, an all-day entry and one past midnight are made by `add_event`, read back
//! from the store, and undone the way the shell does it: the id the app answered with, the event read back from the
//! service, `check_undo`, and the service's own delete.

use serde_json::{json, Value};
use yantrik_say::confirm::{self, UndoCheck};
use yantrik_say::{Answer, Event, NaiveDate, NaiveDateTime, World};

use super::{a_week, open};
use crate::backend::CalendarApi;

/// Wednesday 23 September 2026, ten in the morning: the fixture's clock.
struct Machine;

impl World for Machine {
    fn now(&self) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 9, 23).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(vec![("calendar".into(), "Calendar".into())])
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

/// The one step a sentence comes to.
fn step_of(said: &str) -> yantrik_say::Step {
    match yantrik_say::answer(said, &Machine) {
        Answer::Confirm { mut steps, .. } => {
            assert_eq!(steps.len(), 1, "{said}");
            steps.remove(0)
        }
        other => panic!("{said}: {other:?}"),
    }
}

/// Make it as Add does, check what the store holds, then undo it as the shell does.
fn added_and_undone(said: &str, title: &str, start: &str, end: &str, all_day: bool, reminder: u32) {
    let f = open(a_week());
    let step = step_of(said);
    assert_eq!((step.app, step.action), ("calendar", "add_event"), "{said}");
    let reply = f.act(step.action, step.args.clone()).unwrap_or_else(|why| panic!("{said}: Calendar refused the lane's own steps: {why} ({})", step.args));
    let made = confirm::made_event(&step, &reply).unwrap_or_else(|| panic!("{said}: no id in {reply}"));
    let id = made["id"].as_str().unwrap().to_string();
    let stored = f.store.stored().into_iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{said}: nothing stored under {id}"));
    assert_eq!((stored.title.as_str(), stored.start.as_str(), stored.end.as_str(), stored.is_all_day, stored.reminder_minutes), (title, start, end, all_day, reminder), "{said}");
    // Undo: the event read back from the service, kept, compared and deleted by id.
    let read = serde_json::to_value(&stored).unwrap();
    let kept = confirm::read_back(&made, &read).unwrap();
    assert_eq!(confirm::check_undo(&kept, Some(&read)), UndoCheck::Delete(id.clone()), "{said}");
    f.store.call("calendar.delete_event", json!({ "id": id })).unwrap();
    assert!(f.store.stored().iter().all(|e| e.id != id), "{said}: undone");
    // Pressed again, the service says it is gone, and the lane says so in its own words.
    let again = f.store.call("calendar.delete_event", json!({ "id": id })).unwrap_err();
    assert!(confirm::is_gone(&again.message), "{again:?}");
}

#[test]
fn a_reminder_the_lane_builds_is_made_by_the_calendar_app_and_undone() {
    added_and_undone("remind me to call mum tomorrow at 9 am", "Call mum", "2026-09-24T09:00:00", "2026-09-24T09:00:00", false, 0);
}

#[test]
fn an_event_the_lane_builds_is_made_by_the_calendar_app_and_undone() {
    added_and_undone("add dentist to my calendar tomorrow at 3 pm for 30 minutes", "Dentist", "2026-09-24T15:00:00", "2026-09-24T15:30:00", false, 10);
}

#[test]
fn an_event_past_midnight_keeps_its_end_on_the_next_day() {
    added_and_undone("add party to my calendar today at 11 pm for 2 hours", "Party", "2026-09-23T23:00:00", "2026-09-24T01:00:00", false, 10);
}

#[test]
fn an_all_day_entry_the_lane_builds_is_made_by_the_calendar_app_and_undone() {
    let f = open(a_week());
    let step = step_of("add dentist to my calendar on friday");
    assert_eq!(step.args.get("reminder_minutes"), None, "an all-day event is never announced");
    let reply: Value = f.act(step.action, step.args.clone()).unwrap_or_else(|why| panic!("Calendar refused the lane's own steps: {why} ({})", step.args));
    let made = confirm::made_event(&step, &reply).unwrap();
    let stored = f.store.stored().into_iter().find(|e| e.id == made["id"]).unwrap();
    assert!(stored.is_all_day);
    assert_eq!(stored.start.get(..10), Some("2026-09-25"));
    let read = serde_json::to_value(&stored).unwrap();
    let kept = confirm::read_back(&made, &read).unwrap();
    assert_eq!(confirm::check_undo(&kept, Some(&read)), UndoCheck::Delete(stored.id.clone()));
}

/// Calendar is not opened by Add: the shell asks for its windowless service (`app_start::ensure`), as the
/// companion does; nothing here is a window. (The shell's own source is held to that in `say_lane.rs`.)
#[test]
fn the_lanes_steps_name_calendar_and_its_add_and_nothing_else_of_it() {
    for said in ["remind me to call mum tomorrow at 9 am", "add dentist to my calendar on friday"] {
        let Answer::Confirm { steps, undo, .. } = yantrik_say::answer(said, &Machine) else { panic!("{said}") };
        assert!(steps.iter().all(|s| (s.app, s.action) == ("calendar", "add_event")), "{said}");
        assert!(undo.iter().all(|s| (s.app, s.action) == ("calendar", "delete_made_event")), "{said}");
    }
}
