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
    assert!(p.add(Press::Enter { composer_empty: true }, 5, t).is_ok());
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
    // `app.act` answers `{ accepted, settled, result: <event> }`; the event itself is read too.
    let made = made_event(&add_step(), &json!({ "accepted": true, "result": event("Dentist", "2026-12-25T15:00:00") })).unwrap();
    assert_eq!(made, made_event(&add_step(), &event("Dentist", "2026-12-25T15:00:00")).unwrap());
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
    for reply in [json!({ "accepted": true }), json!({ "result": { "title": "Dentist" } }), json!({ "result": { "id": "" } }), json!("ok"), json!(null)] {
        assert_eq!(made_event(&add_step(), &reply), None, "{reply}");
    }
    // Not an add_event.
    let other = Step { app: "calendar", action: "update_event", args: json!({}) };
    assert_eq!(made_event(&other, &event("Dentist", "2026-12-25T15:00:00")), None);
    // An event that is not the one asked for (another title) is not taken back.
    assert_eq!(made_event(&add_step(), &event("Lunch", "2026-12-25T15:00:00")), None);
}

#[test]
fn what_is_said_when_it_was_changed() {
    assert_eq!(CHANGED_SINCE, "That event was changed since, so I left it.");
}
