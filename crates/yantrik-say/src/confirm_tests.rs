use super::*;
use crate::lane::{Offer, Plan};
use serde_json::json;

fn offer() -> Offer {
    Offer {
        shown: "Send the invoice \u{b7} Tomorrow, Fri 25 December, 09:00 \u{b7} Reminder".into(),
        detail: "Nothing is written until you press Add.".into(),
        plan: Plan { steps: vec![Step { app: "calendar", action: "add_event", args: json!({ "title": "Send the invoice" }) }], done: "Added.".into(), undo: vec![] },
    }
}

fn now() -> Instant {
    Instant::now()
}

#[test]
fn only_the_persons_own_press_adds_and_a_line_is_added_once() {
    let mut p = Pending::default();
    let t = now();
    p.open(4, "remind me tomorrow at 9 to send the invoice", offer(), t);
    // A program, a mind, a tapped card, a queued message: refused, and the line stays open.
    assert_eq!(p.add(Press::Outside, 5, t), Err(Refused::NotThePerson));
    assert_eq!(p.ask_the_mind(Press::Outside, 5, t), Err(Refused::NotThePerson));
    assert!(p.is_open(), "an outside press does not even put it away");
    // The person's button, on the last line.
    let got = p.add(Press::Button, 5, t).unwrap();
    assert_eq!(got.plan.steps[0].action, "add_event");
    assert!(!p.is_open(), "once");
    assert_eq!(p.add(Press::Button, 5, t), Err(Refused::NothingOpen));
}

#[test]
fn enter_adds_only_while_the_composer_is_empty() {
    let mut p = Pending::default();
    let t = now();
    p.open(4, "x", offer(), t);
    assert_eq!(p.add(Press::Enter { composer_empty: false }, 5, t), Err(Refused::ComposerNotEmpty));
    assert!(p.is_open());
    p.enter_released(t);
    assert!(p.add(Press::Enter { composer_empty: true }, 5, t + ENTER_AFTER).is_ok());
    // Enter never asks the mind.
    p.open(4, "x", offer(), t);
    assert_eq!(p.ask_the_mind(Press::Enter { composer_empty: true }, 5, t), Err(Refused::NotThePerson));
    assert_eq!(p.ask_the_mind(Press::Button, 5, t).as_deref(), Ok("x"));
    assert!(!p.is_open());
}

#[test]
fn a_line_is_gone_when_anything_comes_after_it_or_five_minutes_pass() {
    let mut p = Pending::default();
    let t = now();
    p.open(4, "x", offer(), t);
    assert_eq!(p.add(Press::Button, 6, t), Err(Refused::NotLast), "a row was put after it");
    assert!(!p.is_open(), "and it is put away");
    p.open(4, "x", offer(), t);
    assert!(!p.expire(t + LIFETIME - Duration::from_secs(1)));
    assert!(p.expire(t + LIFETIME));
    assert!(!p.is_open());
    p.open(4, "x", offer(), t);
    assert_eq!(p.add(Press::Button, 5, t + LIFETIME + Duration::from_secs(1)), Err(Refused::Expired));
    assert!(!p.is_open());
}

#[test]
fn only_one_line_is_open_and_a_new_message_a_lock_or_private_mode_put_it_away() {
    let mut p = Pending::default();
    let t = now();
    p.open(4, "first", offer(), t);
    p.open(7, "second", offer(), t);
    assert_eq!(p.row(), Some(7));
    assert_eq!(p.add(Press::Button, 5, t), Err(Refused::NotLast), "the first is gone");
    p.open(7, "second", offer(), t);
    p.close();
    assert!(!p.is_open());
    assert_eq!(p.add(Press::Button, 8, t), Err(Refused::NothingOpen));
}

fn add_step() -> Step {
    Step { app: "calendar", action: "add_event", args: json!({ "title": "Dentist", "start": "2026-12-25T15:00:00" }) }
}

fn event(title: &str, start: &str) -> Value {
    json!({ "id": "ev-1", "title": title, "description": "", "start": start, "end": "2026-12-25T16:00:00", "is_all_day": false, "location": null, "attendees": [], "recurrence": null, "reminder_minutes": 10 })
}

#[test]
fn undo_deletes_only_the_event_that_was_made_and_only_if_it_is_unchanged() {
    let made = read_back(&json!({ "id": "ev-1" }), &event("Dentist", "2026-12-25T15:00:00")).unwrap();
    assert_eq!(made["id"], "ev-1");
    assert_eq!(check_undo(&made, Some(&event("Dentist", "2026-12-25T15:00:00"))), UndoCheck::Delete("ev-1".into()));
    // Renamed, moved, given a place, a guest or a repeat: changed.
    assert_eq!(check_undo(&made, Some(&event("Dentist 2", "2026-12-25T15:00:00"))), UndoCheck::Changed);
    assert_eq!(check_undo(&made, Some(&event("Dentist", "2026-12-25T16:00:00"))), UndoCheck::Changed);
    for (key, value) in [("location", json!("Main street")), ("attendees", json!([{ "email": "a@b.c" }])), ("recurrence", json!("FREQ=WEEKLY")), ("description", json!("bring forms")), ("reminder_minutes", json!(30))] {
        let mut e = event("Dentist", "2026-12-25T15:00:00");
        e[key] = value;
        assert_eq!(check_undo(&made, Some(&e)), UndoCheck::Changed, "{key}");
    }
    // Another event under the same words is not this one.
    let mut other = event("Dentist", "2026-12-25T15:00:00");
    other["id"] = json!("ev-2");
    assert_eq!(check_undo(&made, Some(&other)), UndoCheck::Changed);
    assert_eq!(check_undo(&made, None), UndoCheck::Gone);
}

#[test]
fn nothing_is_made_that_the_calendar_did_not_answer_with_an_id_for() {
    for reply in [json!({ "accepted": true }), json!({ "result": { "added": "Dentist" } }), json!({ "result": { "id": "", "added": "Dentist" } }), json!("ok"), json!(null)] {
        assert_eq!(made_event(&add_step(), &reply), None, "{reply}");
    }
    // Not an add_event.
    let other = Step { app: "calendar", action: "update_event", args: json!({}) };
    assert_eq!(made_event(&other, &app_answer("Dentist")), None);
}

#[test]
fn what_is_said_when_it_was_changed() {
    assert_eq!(CHANGED_SINCE, "That event was changed since, so I left it.");
}

// ── Round 2 (#1971) ─────────────────────────────────────────────────

/// What Calendar's `add_event` answers, as the app writes it (`apps/calendar/src/tests/writing.rs`): `added`, `on`,
/// `id`; no title, no start.
fn app_answer(title: &str) -> Value {
    json!({ "added": title, "on": "2026-12-25 15:00", "id": "ev-1", "all_day": false, "notes": "", "reminder_minutes": 10 })
}

fn add_step_in_apps_words() -> Step {
    Step { app: "calendar", action: "add_event", args: json!({ "title": "Dentist", "date": "2026-12-25", "time": "15:00", "end_time": "16:00", "reminder_minutes": 10 }) }
}

#[test]
fn the_id_is_taken_from_what_the_app_answered_and_the_event_is_read_back_from_the_service_for_undo() {
    for reply in [app_answer("Dentist"), json!({ "accepted": true, "settled": true, "result": app_answer("Dentist") })] {
        let made = made_event(&add_step_in_apps_words(), &reply).unwrap();
        assert_eq!(made, json!({ "id": "ev-1" }), "the app answers no title and no start: only the id is kept");
        // Not yet an undo: nothing is compared until the event has been read back.
        assert_eq!(check_undo(&made, Some(&event("Dentist", "2026-12-25T15:00:00"))), UndoCheck::Changed);
        let kept = read_back(&made, &event("Dentist", "2026-12-25T15:00:00")).unwrap();
        assert_eq!(kept["id"], "ev-1");
        assert_eq!(check_undo(&kept, Some(&event("Dentist", "2026-12-25T15:00:00"))), UndoCheck::Delete("ev-1".into()));
        assert_eq!(check_undo(&kept, Some(&event("Dentist", "2026-12-25T16:00:00"))), UndoCheck::Changed);
    }
    // A read-back of another event is not this one.
    let mut other = event("Dentist", "2026-12-25T15:00:00");
    other["id"] = json!("ev-2");
    assert_eq!(read_back(&json!({ "id": "ev-1" }), &other), None);
    // An answer for another title is not the event that was asked for.
    assert_eq!(made_event(&add_step_in_apps_words(), &app_answer("Lunch")), None);
}

#[test]
fn enter_adds_only_after_it_was_let_go_and_800_ms_have_passed_and_the_button_at_once() {
    let mut p = Pending::default();
    let t = now();
    let enter = Press::Enter { composer_empty: true };
    p.open(4, "x", offer(), t);
    // Held since before the line appeared (the Enter that sent the message): not let go yet.
    assert_eq!(p.add(enter, 5, t + Duration::from_secs(5)), Err(Refused::EnterTooSoon));
    assert!(p.is_open(), "an Enter that does not count leaves the line");
    // Let go, but a doubled Enter inside 800 ms.
    p.enter_released(t + Duration::from_millis(100));
    assert_eq!(p.add(enter, 5, t + Duration::from_millis(799)), Err(Refused::EnterTooSoon));
    assert!(p.is_open());
    assert!(p.add(enter, 5, t + Duration::from_millis(800)).is_ok());
    // The button needs neither.
    p.open(4, "x", offer(), t);
    assert!(p.add(Press::Button, 5, t).is_ok());
    // A release before the line was open does not count for it.
    p.enter_released(t);
    p.open(4, "x", offer(), t + Duration::from_secs(1));
    assert_eq!(p.add(enter, 5, t + Duration::from_secs(9)), Err(Refused::EnterTooSoon));
}

#[test]
fn an_event_already_gone_is_said_so() {
    assert_eq!(ALREADY_GONE, "It was already gone.");
    for why in ["No event here with id ev-1", "no event with id ev-1", "event not found"] {
        assert!(is_gone(why), "{why}");
    }
    for why in ["the store is locked", "No such file", ""] {
        assert!(!is_gone(why), "{why}");
    }
}

/// A line that only answered a question (#1987) is open for "Ask the Mind instead" alone: Add and Enter do nothing there,
/// and do not use it up.
#[test]
fn a_line_that_answered_a_question_has_nothing_to_add() {
    let mut p = Pending::default();
    let t = now();
    let answer = Offer { shown: "Tomorrow:\n09:00 Dentist".into(), detail: String::new(), plan: Plan { steps: vec![], done: String::new(), undo: vec![] } };
    p.open(4, "what's on tomorrow", answer, t);
    assert_eq!(p.add(Press::Button, 5, t), Err(Refused::NothingToAdd));
    p.enter_released(t + Duration::from_secs(1));
    assert_eq!(p.add(Press::Enter { composer_empty: true }, 5, t + Duration::from_secs(5)), Err(Refused::NothingToAdd));
    assert!(p.is_open(), "still there, for the one button it has");
    assert_eq!(p.ask_the_mind(Press::Outside, 5, t), Err(Refused::NotThePerson));
    assert_eq!(p.ask_the_mind(Press::Button, 5, t).unwrap(), "what's on tomorrow");
    assert!(!p.is_open());
}
