//! The intents that change what is stored, through the real dispatch: what each answers, read back
//! from the store; what each refuses, in the old words; and the own-creation rule of #201 and #332
//! with both sides established by the machine.

use std::sync::Arc;
use serde_json::json;
use yantrik_testing::Call;

use super::{a_week, open};
use yantrik_ipc_contracts::calendar::CalendarEvent;

#[test]
fn add_event_answers_with_the_id_the_store_gave_it_and_shows_its_day() {
    let f = open(a_week());
    let answer = f.act("add_event", json!({ "title": "  Call with Sam ", "date": "2026-09-30", "time": "15:00" })).unwrap();
    assert_eq!(
        answer,
        json!({ "added": "Call with Sam", "on": "2026-09-30 15:00", "id": "ev-1", "all_day": false, "notes": "", "reminder_minutes": 10, "object": { "kind": "event", "id": "ev-1", "label": "Call with Sam" }, "take_back": { "action": "take_back_event", "args": { "id": "ev-1", "key": crate::take_back_key::mint("ev-1") } } })
    );
    let stored = f.store.stored().into_iter().find(|e| e.id == "ev-1").unwrap();
    assert_eq!((stored.start.as_str(), stored.end.as_str()), ("2026-09-30T15:00:00", "2026-09-30T16:00:00"), "an hour");
    assert_eq!(stored.creator, None, "the person's own call: nobody's record");
    assert_eq!(f.app.ui(|ui| ui.get_selected_day()), 30, "the window is on the day it was added to");
    assert_eq!(f.agenda(), ["Call with Sam"]);
    assert_eq!(f.notice(), "");
}

/// A mind that wrote notes could not read them back, and told the person they were not saved (#1568).
#[test]
fn add_event_and_update_event_answer_with_the_notes_the_store_kept() {
    let f = open(a_week());
    let answer = f
        .act("add_event", json!({ "title": "Record demo video", "date": "2026-09-24", "time": "10:00", "notes": "Shot list: /home/fresh/Documents/shot-list.md" }))
        .unwrap();
    assert_eq!(answer["notes"], json!("Shot list: /home/fresh/Documents/shot-list.md"));
    let id = answer["id"].as_str().unwrap().to_string();
    assert_eq!(f.store.stored().into_iter().find(|e| e.id == id).unwrap().description, answer["notes"].as_str().unwrap());

    let changed = f.act("update_event", json!({ "id": id, "notes": "Shot list moved" })).unwrap();
    assert_eq!(changed["notes"], json!("Shot list moved"));
    let kept = f.act("update_event", json!({ "id": id, "title": "Record the demo" })).unwrap();
    assert_eq!(kept["notes"], json!("Shot list moved"), "an update that leaves them alone still shows them");
}

#[test]
fn add_event_takes_a_length_a_reminder_or_a_whole_day() {
    let f = open(a_week());
    f.act("add_event", json!({ "title": "Quick", "date": "2026-09-24", "time": "23:30", "duration_min": 15, "reminder_minutes": 0 }))
        .unwrap();
    let quick = f.store.stored().into_iter().find(|e| e.title == "Quick").unwrap();
    assert_eq!(quick.end, "2026-09-24T23:45:00");
    assert_eq!(quick.reminder_minutes, 0);
    let answer = f.act("add_event", json!({ "title": "Holiday", "date": "2026-09-28", "all_day": true })).unwrap();
    assert_eq!(answer, json!({ "added": "Holiday", "on": "2026-09-28", "id": "ev-2", "all_day": true, "notes": "", "object": { "kind": "event", "id": "ev-2", "label": "Holiday" }, "take_back": { "action": "take_back_event", "args": { "id": "ev-2", "key": crate::take_back_key::mint("ev-2") } } }));
    let holiday = f.store.stored().into_iter().find(|e| e.title == "Holiday").unwrap();
    assert!(holiday.is_all_day);
    assert_eq!((holiday.start.as_str(), holiday.end.as_str()), ("2026-09-28T00:00:00", "2026-09-28T23:59:00"));
}

/// "An errand for a party" has no hour: it is a day's event, and the answer says it was taken so, in
/// one step (#2153). It used to be refused, and the caller had to ask again with `all_day`.
#[test]
fn add_event_without_a_time_is_an_all_day_event_and_says_so() {
    let f = open(a_week());
    let answer = f.act("add_event", json!({ "title": "Party errands", "date": "2026-09-28" })).unwrap();
    assert_eq!(answer["all_day"], json!(true), "{answer}");
    assert_eq!(answer["on"], json!("2026-09-28"), "{answer}");
    let said = answer["note"].as_str().expect("the answer says no time was given");
    assert!(said.contains("all-day") && said.contains("time"), "{said}");
    let stored = f.store.stored().into_iter().find(|e| e.title == "Party errands").unwrap();
    assert!(stored.is_all_day);
    assert_eq!((stored.start.as_str(), stored.end.as_str()), ("2026-09-28T00:00:00", "2026-09-28T23:59:00"));
    // A blank time is no time.
    let blank = f.act("add_event", json!({ "title": "Second", "date": "2026-09-29", "time": "  " })).unwrap();
    assert_eq!(blank["all_day"], json!(true), "{blank}");
    // A day that was asked for as all-day needs no note, and a timed event is untouched.
    let asked = f.act("add_event", json!({ "title": "Holiday", "date": "2026-09-30", "all_day": true })).unwrap();
    assert!(asked.get("note").is_none(), "{asked}");
    let timed = f.act("add_event", json!({ "title": "Call", "date": "2026-09-30", "time": "15:00" })).unwrap();
    assert!(timed.get("note").is_none() && timed["all_day"] == json!(false), "{timed}");
}

/// The advice the answer gives, "change it with `time`", can be followed: the event becomes a timed one, an hour long (#2153).
#[test]
fn an_all_day_event_given_a_time_becomes_a_timed_one() {
    let f = open(a_week());
    let made = f.act("add_event", json!({ "title": "Party errands", "date": "2026-09-28" })).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    let changed = f.act("update_event", json!({ "id": id, "time": "16:30" })).unwrap();
    assert!(changed.get("error").is_none(), "{changed}");
    let stored = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    assert!(!stored.is_all_day, "{stored:?}");
    assert_eq!((stored.start.as_str(), stored.end.as_str()), ("2026-09-28T16:30:00", "2026-09-28T17:30:00"));
    // Only a date still leaves an all-day event all day; a length with no time is refused.
    let day = f.act("add_event", json!({ "title": "Holiday", "date": "2026-09-30", "all_day": true })).unwrap();
    let day_id = day["id"].as_str().unwrap().to_string();
    f.act("update_event", json!({ "id": day_id, "date": "2026-10-01" })).unwrap();
    assert!(f.store.stored().into_iter().find(|e| e.id == day_id).unwrap().is_all_day);
    assert!(f.act("update_event", json!({ "id": day_id, "duration_min": 30 })).is_err());
}

#[test]
fn add_event_refuses_what_it_always_refused() {
    let f = open(a_week());
    for (args, said) in [
        (json!({ "title": " ", "date": "2026-09-24", "time": "10:00" }), "`title` is empty"),
        (json!({ "title": "A", "date": "24/09/2026", "time": "10:00" }), "`date` should look like 2026-09-06, not `24/09/2026`"),
        // A length, an end time or a reminder say the event is at an hour: without the hour, that is refused as it was.
        (json!({ "title": "A", "date": "2026-09-24", "duration_min": 30 }), "`time` is needed for an event at a particular hour; set `all_day` for a whole day"),
        (json!({ "title": "A", "date": "2026-09-24", "end_time": "11:00" }), "`time` is needed for an event at a particular hour; set `all_day` for a whole day"),
        (json!({ "title": "A", "date": "2026-09-24", "reminder_minutes": 5 }), "`time` is needed for an event at a particular hour; set `all_day` for a whole day"),
        (json!({ "title": "A", "date": "2026-09-24", "time": "ten" }), "`time` should look like 14:30, not `ten`"),
        (
            json!({ "title": "A", "date": "2026-09-24", "all_day": true, "duration_min": 30 }),
            "an all-day event has no length to set; drop `duration_min` or drop `all_day`",
        ),
        (
            json!({ "title": "A", "date": "2026-09-24", "all_day": true, "reminder_minutes": 5 }),
            "an all-day event is never announced; drop `reminder_minutes` or drop `all_day`",
        ),
        (
            json!({ "title": "A", "date": "2026-09-24", "time": "10:00", "reminder_minutes": 99999 }),
            "`reminder_minutes` must be between 0 and 10080, and was 99999",
        ),
    ] {
        let e = f.act("add_event", args.clone()).unwrap_err();
        assert!(e.contains(said), "{args}: {e}");
    }
    assert!(f.store.asked_for("calendar.create_event").is_empty(), "nothing was sent to the store");
    assert_eq!(f.notice(), "", "a caller's mistake is not said in the window");
}

/// A failure the store or the times give is said in the window as well as answered: the person
/// watching is owed the reason too.
#[test]
fn a_save_that_fails_is_said_twice() {
    let f = open(a_week());
    let e = f.act("add_event", json!({ "title": "Late", "date": "2026-02-30", "time": "10:00" })).unwrap_err();
    assert_eq!(e, "`2026-02-30 10:00` is not a date and a time");
    assert_eq!(f.notice(), "Could not save “Late”: `2026-02-30 10:00` is not a date and a time");
    f.store.fail_once("calendar.create_event", -32001, "the disk is full");
    let e = f.act("add_event", json!({ "title": "Lunch", "date": "2026-09-24", "time": "12:00" })).unwrap_err();
    assert_eq!(e, "the disk is full");
    assert_eq!(f.notice(), "Could not save “Lunch”: the disk is full");
    assert_eq!(f.app.ui(|ui| ui.get_selected_day()), 23, "the window stays where it was");
}

#[test]
fn delete_event_by_id_or_by_title_and_date_and_never_a_guess() {
    let f = open(a_week().holding("ev-standup-2", "Standup", "2026-09-23T16:00:00", "2026-09-23T16:15:00"));
    assert_eq!(f.act("delete_event", json!({ "id": "ev-review" })).unwrap(), json!({ "deleted": "Design review", "id": "ev-review" }));
    assert_eq!(f.agenda(), ["Standup", "Standup"], "the window is drawn from the store again");
    assert_eq!(
        f.act("delete_event", json!({ "title": "dentist", "date": "2026-09-25" })).unwrap(),
        json!({ "deleted": "Dentist", "id": "ev-dentist" })
    );
    let e = f.act("delete_event", json!({ "title": "Standup", "date": "2026-09-23" })).unwrap_err();
    assert_eq!(e, "2 events on 2026-09-23 are called “Standup”; say which by id: ev-standup at 09:30:00, ev-standup-2 at 16:00:00");
    let e = f.act("delete_event", json!({ "title": "Gym", "date": "2026-09-23" })).unwrap_err();
    assert_eq!(e, "nothing called “Gym” on 2026-09-23; the day holds: “Standup”, “Standup”");
    let e = f.act("delete_event", json!({ "title": "Gym" })).unwrap_err();
    assert!(e.contains("name the event by `id`, or by `title` and `date` together"), "{e}");
    assert_eq!(f.store.stored().len(), 2);
}

#[test]
fn a_delete_the_store_did_not_make_is_said_twice() {
    let f = open(a_week());
    let e = f.act("delete_event", json!({ "id": "ev-nothing" })).unwrap_err();
    assert_eq!(e, "no event with id ev-nothing");
    assert_eq!(f.notice(), "Could not delete ev-nothing: no event with id ev-nothing");
}

/// #201: a caller may take off, unasked, the events it created itself, and nothing else; the
/// person is told which event was kept and who asked.
#[test]
fn delete_own_event_takes_only_the_callers_own() {
    let f = open(a_week());
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Arena run", "date": "2026-09-23", "time": "11:00" })).as_agent("mind:7")).unwrap();
    let id = f.settled(made).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(f.store.stored().iter().find(|e| e.id == id).unwrap().creator.as_deref(), Some("agent mind:7"));

    let theirs = f.app.act_as(Call::new("delete_own_event", json!({ "id": "ev-standup" })).as_agent("mind:7")).unwrap();
    let e = f.settled(theirs).unwrap_err();
    assert_eq!(
        e,
        "ev-standup has no creator on record — it is older than the record, or a person made it in the window — \
         and this call is agent mind:7: only the caller that created an event may delete it without a person being \
         asked. Any event comes off through `delete_event`, which asks first"
    );
    assert_eq!(
        f.notice(),
        "Kept “Standup”. agent mind:7 asked to delete it, but on its own it may only delete events it made. \
         Delete it yourself if you want it gone."
    );
    assert_eq!(f.app.ui(|ui| ui.get_notice_event().to_string()), "ev-standup", "the way to it");
    assert!(f.store.asked_for("calendar.delete_event").is_empty());

    let other = f.app.act_as(Call::new("delete_own_event", json!({ "id": id })).as_agent("mind:8")).unwrap();
    let e = f.settled(other).unwrap_err();
    assert!(e.starts_with(&format!("{id} was created by agent mind:7 and this call is agent mind:8")), "{e}");

    let mine = f.app.act_as(Call::new("delete_own_event", json!({ "id": id })).as_agent("mind:7")).unwrap();
    assert_eq!(f.settled(mine).unwrap(), json!({ "deleted": "Arena run", "id": id }));
    assert_eq!(f.notice(), "");
}

#[test]
fn update_event_moves_an_event_and_answers_with_what_the_store_kept() {
    let f = open(a_week());
    let answer = f.act("update_event", json!({ "id": "ev-review", "date": "2026-10-02", "time": "10:00" })).unwrap();
    assert_eq!(
        answer,
        json!({
            "id": "ev-review", "title": "Design review", "start": "2026-10-02T10:00:00",
            "end": "2026-10-02T11:30:00", "all_day": false, "notes": "", "reminder_minutes": 10,
        })
    );
    assert_eq!(f.app.ui(|ui| ui.get_month_title().to_string()), "October 2026", "the window went with it");
    assert_eq!(f.agenda(), ["Design review"]);
    let e = f.act("update_event", json!({ "id": "ev-review" })).unwrap_err();
    assert!(e.contains("nothing to change"), "{e}");
    assert_eq!(f.notice(), format!("Could not change the event ev-review: {e}"));
    let e = f.act("update_event", json!({ "id": "ev-review", "time": "noon" })).unwrap_err();
    assert!(e.contains("`time` should look like 14:30, not `noon`"), "{e}");
    let e = f.act("update_event", json!({ "id": " " })).unwrap_err();
    assert!(e.contains("`id` is empty"), "{e}");
}

/// #332: editing anybody else's event is the sensitive door; the caller's own is standard.
#[test]
fn update_own_event_changes_only_the_callers_own() {
    let f = open(a_week());
    let theirs = f.app.act_as(Call::new("update_own_event", json!({ "id": "ev-dentist", "title": "Moved" })).as_agent("mind:7")).unwrap();
    let e = f.settled(theirs).unwrap_err();
    assert_eq!(
        e,
        "ev-dentist has no creator on record — it is older than the record, a person made it in the window, or a \
         sync stored it — and this call is agent mind:7: only the caller that created an event may change it \
         without a person being asked. `update_event` with the same arguments changes any event, and raises a card where this desktop's mode asks for one"
    );
    assert!(f.notice().starts_with("Left “Dentist” as it was. agent mind:7 asked to change it"));
    assert_eq!(f.store.stored().iter().find(|e| e.id == "ev-dentist").unwrap().title, "Dentist");

    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Mine", "date": "2026-09-24", "time": "09:00" })).as_agent("mind:7")).unwrap();
    let id = f.settled(made).unwrap()["id"].as_str().unwrap().to_string();
    let mine = f.app.act_as(Call::new("update_own_event", json!({ "id": id, "title": "Still mine" })).as_agent("mind:7")).unwrap();
    assert_eq!(f.settled(mine).unwrap()["title"], json!("Still mine"));
}

/// An agent in `ask` mode is refused the two sensitive doors before anything reaches the store;
/// the standard ones need no person.
#[test]
fn an_agent_in_ask_mode_is_refused_the_sensitive_doors() {
    let f = open(a_week());
    for (name, args) in [
        ("delete_event", json!({ "id": "ev-standup" })),
        ("update_event", json!({ "id": "ev-standup", "title": "X" })),
    ] {
        let refused = f.app.act_as(Call::new(name, args).as_agent("mind:7").in_mode("ask"));
        assert!(refused.is_err(), "{name} needs a person's Allow");
    }
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
    assert!(f.store.asked_for("calendar.update_event").is_empty());
    let added = f.app.act_as(Call::new("add_event", json!({ "title": "Ok", "date": "2026-09-24", "time": "09:00" })).as_agent("mind:7").in_mode("ask"));
    assert!(added.is_ok(), "standard needs no card in ask mode");
}

// ── An answer owed to the Mind is its own (review of #921, finding 1) ──
//
// The person is on 7 October. A Mind's write is in flight; meanwhile the person presses the trash
// icon on a row and moves the window. Whatever lands in between, the Mind is answered about the
// event it named and nothing else.

/// Seven October holds one thing, which the person's trash icon takes off.
fn on_the_seventh() -> super::Fixture {
    let f = open(a_week().holding("ev-oct", "October thing", "2026-10-07T09:00:00", "2026-10-07T10:00:00"));
    f.act("show_date", json!({ "date": "2026-10-07" })).unwrap();
    assert_eq!(f.agenda(), ["October thing"]);
    f
}

#[test]
fn a_trash_press_never_becomes_the_answer_to_a_minds_delete() {
    let f = on_the_seventh();
    let mind = f.app.act("delete_event", json!({ "id": "ev-dentist" })).unwrap();
    f.app.ui(|ui| ui.invoke_delete_event(0));
    f.app.ui(|ui| ui.invoke_prev_month());
    assert_eq!(f.settled(mind).unwrap(), json!({ "deleted": "Dentist", "id": "ev-dentist" }));
    let left: Vec<String> = f.store.stored().into_iter().map(|e| e.id).collect();
    assert_eq!(left, ["ev-standup", "ev-review"], "both deletes happened, each answered as itself");
}

#[test]
fn a_trash_press_never_becomes_the_answer_to_a_minds_add() {
    let f = on_the_seventh();
    let mind = f.app.act("add_event", json!({ "title": "Planning", "date": "2026-10-01", "time": "09:00" })).unwrap();
    f.app.ui(|ui| ui.invoke_delete_event(0));
    f.app.ui(|ui| ui.invoke_switch_view(1));
    assert_eq!(
        f.settled(mind).unwrap(),
        json!({ "added": "Planning", "on": "2026-10-01 09:00", "id": "ev-1", "all_day": false, "notes": "", "reminder_minutes": 10, "object": { "kind": "event", "id": "ev-1", "label": "Planning" }, "take_back": { "action": "take_back_event", "args": { "id": "ev-1", "key": crate::take_back_key::mint("ev-1") } } })
    );
}

#[test]
fn a_trash_press_never_becomes_the_answer_to_a_minds_update() {
    let f = on_the_seventh();
    let mind = f.app.act("update_event", json!({ "id": "ev-dentist", "date": "2026-10-01" })).unwrap();
    f.app.ui(|ui| ui.invoke_delete_event(0));
    f.app.ui(|ui| ui.invoke_switch_view(1));
    let answer = f.settled(mind).unwrap();
    assert_eq!((answer["id"].clone(), answer["title"].clone()), (json!("ev-dentist"), json!("Dentist")));
    assert_eq!(answer["start"], json!("2026-10-01T13:00:00"));
}

#[test]
fn the_shells_take_back_removes_only_what_a_helper_made_and_no_caller_can_act_it() {
    let f = open(a_week());
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "By helper", "date": "2026-09-30", "time": "15:00" })).as_agent("mind:7")).unwrap();
    let made = f.settled(made).unwrap();
    let (id, key) = (made["id"].as_str().unwrap().to_string(), made["take_back"]["args"]["key"].as_str().unwrap().to_string());
    // `app.act` refuses the action to everyone, the helper that made the event included.
    assert!(f.app.act_as(Call::new("take_back_event", json!({ "id": id, "key": key })).as_agent("mind:7")).is_err());
    let press = |id: &str, key: &str| {
        let p = f.app.act_as(Call::new("take_back_event", json!({ "id": id, "key": key })).pressed().as_the_shell()).unwrap();
        f.settled(p)
    };
    // No key, a wrong key and another event's key remove nothing.
    assert!(press(&id, "").is_err());
    assert!(press(&id, &"0".repeat(64)).is_err());
    let other = crate::take_back_key::mint("ev-standup");
    assert!(press(&id, &other).is_err());
    assert!(press("ev-standup", &other).is_err(), "a key for an event no helper made: it has no creator");
    assert!(f.store.stored().iter().any(|e| e.id == id) && f.store.stored().iter().any(|e| e.id == "ev-standup"));
    // The shell's press with the key the app gave removes it and says so; a second press finds nothing.
    assert_eq!(press(&id, &key).unwrap(), json!({ "deleted": "By helper", "id": id }));
    assert!(!f.store.stored().iter().any(|e| e.id == id));
    // A second press finds the store holding no such event: a structured word, not a refusal sentence.
    assert_eq!(press(&id, &key).unwrap(), json!({ "gone": true, "id": id }));
}

#[test]
fn add_event_keeps_a_place_and_the_people_and_names_who_made_it() {
    let f = open(a_week());
    let made = f
        .app
        .act_as(Call::new("add_event", json!({ "title": "Review", "date": "2026-09-30", "time": "10:00", "location": "Room 4", "attendees": "a@example.com, b@example.com" })).as_agent("mind:7"))
        .unwrap();
    let answer = f.settled(made).unwrap();
    assert_eq!(answer["made_by"], "agent mind:7", "the receipt names the helper the store recorded");
    assert!(answer.get("to_change_it").is_none(), "with people invited that way is closed, so it is not named");
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Oil change", "date": "2026-09-30", "time": "15:00" })).as_agent("mind:7")).unwrap();
    assert_eq!(f.settled(made).unwrap()["to_change_it"], "update_own_event with this id and only what changes", "the way that needs no card is said where it is needed");
    let e = f.store.stored().into_iter().find(|e| e.title == "Review").unwrap();
    assert_eq!(e.location.as_deref(), Some("Room 4"));
    assert_eq!(e.attendees.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["a@example.com", "b@example.com"]);
}

#[test]
fn add_event_takes_an_end_across_days_and_refuses_one_before_the_start() {
    let f = open(a_week());
    f.act("add_event", json!({ "title": "Trip", "date": "2026-09-28", "end_date": "2026-09-30", "all_day": true })).unwrap();
    let trip = f.store.stored().into_iter().find(|e| e.title == "Trip").unwrap();
    assert_eq!((trip.start.as_str(), trip.end.as_str(), trip.is_all_day), ("2026-09-28T00:00:00", "2026-09-30T23:59:00", true), "three days, not one");
    f.act("add_event", json!({ "title": "Night shift", "date": "2026-09-28", "time": "22:00", "end_date": "2026-09-29", "end_time": "06:30" })).unwrap();
    let shift = f.store.stored().into_iter().find(|e| e.title == "Night shift").unwrap();
    assert_eq!((shift.start.as_str(), shift.end.as_str()), ("2026-09-28T22:00:00", "2026-09-29T06:30:00"), "past midnight, whole");
    f.act("add_event", json!({ "title": "Short", "date": "2026-09-28", "time": "10:00", "end_time": "11:15" })).unwrap();
    assert_eq!(f.store.stored().into_iter().find(|e| e.title == "Short").unwrap().end, "2026-09-28T11:15:00");
    for bad in [
        json!({ "title": "Backwards", "date": "2026-09-28", "time": "10:00", "end_time": "09:00" }),
        json!({ "title": "Backwards", "date": "2026-09-28", "end_date": "2026-09-27", "all_day": true }),
        json!({ "title": "Both", "date": "2026-09-28", "time": "10:00", "end_time": "11:00", "duration_min": 30 }),
        json!({ "title": "Odd", "date": "2026-09-28", "all_day": true, "end_time": "11:00" }),
    ] {
        let e = f.act("add_event", bad.clone()).unwrap_err();
        assert!(!e.to_string().is_empty(), "{bad}");
        assert!(!f.store.stored().iter().any(|e| e.title == bad["title"].as_str().unwrap()), "{bad} stored nothing");
    }
}

#[test]
fn describe_publishes_the_take_back_by_name_and_not_as_an_action() {
    let f = open(a_week());
    let described = f.app.describe();
    assert_eq!(described["take_backs"], json!(["take_back_event", "take_back_correction"]));
    assert!(!described["actions"].as_array().unwrap().iter().any(|a| a["name"] == "take_back_event" || a["name"] == "take_back_correction"));
}

// ── An agent corrects what it just made (#2031) ──

/// "Add it at 15:00", then "sorry, 16:30 and an hour and a half": the agent made the event in this chat.
fn made_by(f: &super::Fixture, agent: &str) -> String {
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Dentist", "date": "2026-09-30", "time": "15:00" })).as_agent(agent)).unwrap();
    f.settled(made).unwrap()["id"].as_str().unwrap().to_string()
}

fn correct(f: &super::Fixture, agent: &str, id: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut args = args;
    args["id"] = json!(id);
    let pending = f.app.act_as(Call::new("update_own_event", args).as_agent(agent)).unwrap();
    f.settled(pending)
}

fn press(f: &super::Fixture, action: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let pending = f.app.act_as(Call::new(action, args).pressed().as_the_shell()).unwrap();
    f.settled(pending)
}

fn times(f: &super::Fixture, id: &str) -> (String, String, String) {
    let e = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    (e.title, e.start, e.end)
}

#[test]
fn a_correction_of_what_the_agent_made_leaves_a_receipt_and_a_take_back_for_each_step() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let first = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap();
    assert_eq!(first["object"]["kind"], json!("correction"));
    assert_eq!(first["object"]["label"], json!("Moved from 15:00 to 16:30 — “Dentist”"));
    let second = correct(&f, "mind:7", &id, json!({ "duration_min": 90, "title": "Dentist, Dr Rao" })).unwrap();
    assert_eq!(second["object"]["label"], json!("Renamed from “Dentist”; made 90 minutes long instead of 60 — “Dentist, Dr Rao”"));
    assert_ne!(first["object"]["id"], second["object"]["id"], "a receipt for each");
    assert_eq!(times(&f, &id), ("Dentist, Dr Rao".into(), "2026-09-30T16:30:00".into(), "2026-09-30T18:00:00".into()));
    let args = |a: &serde_json::Value| json!({ "id": a["take_back"]["args"]["id"], "key": a["take_back"]["args"]["key"] });
    assert_eq!(first["take_back"]["action"], json!("take_back_correction"));
    // Not the first while the second stands: the event is not as the first left it, and nothing changes.
    let e = press(&f, "take_back_correction", args(&first)).unwrap_err();
    assert!(e.contains("no longer as that correction left it") && e.contains("`update_event`"), "{e}");
    assert_eq!(times(&f, &id).2, "2026-09-30T18:00:00");
    // The latest first, then the one before it.
    assert_eq!(press(&f, "take_back_correction", args(&second)).unwrap()["restored"], json!("Dentist"));
    assert_eq!(times(&f, &id), ("Dentist".into(), "2026-09-30T16:30:00".into(), "2026-09-30T17:30:00".into()));
    press(&f, "take_back_correction", args(&first)).unwrap();
    assert_eq!(times(&f, &id), ("Dentist".into(), "2026-09-30T15:00:00".into(), "2026-09-30T16:00:00".into()), "the time, title and length it was made with");
    assert!(press(&f, "take_back_correction", args(&first)).is_err(), "a step is taken back once");
    // The take-back of the make stays as it is.
    assert!(press(&f, "take_back_event", json!({ "id": id, "key": crate::take_back_key::mint(&id) })).is_ok());
}

#[test]
fn a_take_back_after_the_person_edited_it_refuses_and_changes_nothing() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let done = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap();
    f.act("update_event", json!({ "id": id, "title": "Dentist (mine)" })).unwrap();
    let e = press(&f, "take_back_correction", json!({ "id": done["take_back"]["args"]["id"], "key": done["take_back"]["args"]["key"] })).unwrap_err();
    assert!(e.contains("no longer as that correction left it"), "{e}");
    assert_eq!(times(&f, &id), ("Dentist (mine)".into(), "2026-09-30T16:30:00".into(), "2026-09-30T17:30:00".into()));
    // No caller acts it, and a wrong key or a made-up id opens nothing.
    assert!(f.app.act_as(Call::new("take_back_correction", json!({ "id": "x", "key": "y" })).as_agent("mind:7")).is_err());
    assert!(press(&f, "take_back_correction", json!({ "id": done["take_back"]["args"]["id"], "key": "0".repeat(64) })).is_err());
    assert!(press(&f, "take_back_correction", json!({ "id": "made-up", "key": crate::take_back_key::mint("made-up") })).is_err());
}

/// Condition by condition, with that one alone missing: the app refuses with a sentence that names `update_event`, and
/// nothing changes.
#[test]
fn a_correction_is_refused_when_any_one_condition_is_missing() {
    let kept = |f: &super::Fixture, id: &str, who: &str, why: &str| {
        let before = times(f, id);
        let e = correct(f, who, id, json!({ "time": "16:30" })).unwrap_err();
        assert!(e.contains("`update_event` with the same arguments"), "{why}: {e}");
        assert_eq!(times(f, id), before, "{why}: nothing changed");
    };
    // 2: another agent (another chat is another identity), the person's own event, an event the record never saw.
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    kept(&f, &id, "mind:8", "another conversation");
    kept(&f, "ev-dentist", "mind:7", "the person's own");
    f.store.put("ev-outside", "Written elsewhere", "2026-09-30T15:00:00", "2026-09-30T16:00:00", Some("agent mind:7"));
    kept(&f, "ev-outside", "mind:7", "made, but never through this app");
    // 3: touched by the person, by a sync or by another program: any field.
    for (why, touch) in [
        ("the person", (|e: &mut CalendarEvent| e.title = "Dentist!".into()) as fn(&mut CalendarEvent)),
        ("a sync", |e| e.location = Some("Main St".into())),
        ("another program", |e| e.description = "bring forms".into()),
    ] {
        let f = open(a_week());
        let id = made_by(&f, "mind:7");
        f.store.edit(&id, touch);
        kept(&f, &id, "mind:7", why);
    }
    // 6: it reaches beyond this calendar.
    for (why, reach) in [
        ("synced", (|e: &mut CalendarEvent| e.remote_id = Some("g-1".into())) as fn(&mut CalendarEvent)),
        ("other people", |e| e.attendees.push(yantrik_ipc_contracts::calendar::Attendee { name: String::new(), email: "a@b.c".into(), status: yantrik_ipc_contracts::calendar::AttendeeStatus::Pending })),
        ("a series", |e| e.recurrence = Some("FREQ=WEEKLY".into())),
    ] {
        let f = open(a_week());
        let id = made_by(&f, "mind:7");
        f.store.edit(&id, reach);
        kept(&f, &id, "mind:7", why);
    }
}

#[test]
fn a_correction_survives_the_app_restarting_only_as_far_as_its_record_does() {
    // The record is the app's own and is kept in its data folder; under test it lives with the fixture, so a second fixture knows nothing.
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let other = open(a_week());
    other.store.put(&id, "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00", Some("agent mind:7"));
    assert!(correct(&other, "mind:7", &id, json!({ "time": "16:30" })).is_err(), "a creator on file is not enough without the record");
}

/// What the shell weighs for a correction is published by the app, from the events it already holds (#2031).
#[test]
fn describe_says_how_what_an_agent_made_stands() {
    let f = open(a_week());
    assert!(f.state().get("own_events").is_none(), "nothing made by an agent, nothing said");
    let id = made_by(&f, "mind:7");
    let own = |f: &super::Fixture| f.state()["own_events"].clone();
    assert_eq!(own(&f), json!([{ "id": id, "maker": "agent mind:7", "untouched": true, "inside": true }]));
    f.store.edit(&id, |e| e.title = "Dentist (mine)".into());
    assert_eq!(own(&f)[0]["untouched"], json!(false), "somebody else changed it");
    f.store.edit(&id, |e| e.remote_id = Some("g-1".into()));
    assert_eq!(own(&f)[0]["untouched"], json!(false), "and the copy elsewhere is a change too");
    f.store.edit(&id, |e| e.creator = None);
    assert!(f.state().get("own_events").is_none(), "no longer recorded as made by that agent");
}

/// #2031, 1: the real reply of Calendar's `describe`, read the way the shell reads it, and carried to the shell's decision: an event
/// an agent made is corrected with no card, and one the person has touched since is a card.
#[test]
fn the_shell_decides_from_what_describe_really_publishes() {
    use yantrik_ipc_transport::make_list::{asks_by_kind_own, correction_backed, own_for, published_facts, refused_before_card};
    let f = open(a_week());
    let id = made_by(&f, "mind:main");
    let args = json!({ "id": id, "time": "16:30" });
    let decide = |f: &super::Fixture| {
        let facts = published_facts("calendar", &f.app.describe(), "update_own_event");
        assert!(correction_backed("calendar", "update_own_event", &facts.take_backs), "the take-back is published");
        let own = own_for(&facts, &id, "agent mind:main", Some(("s-1", "s-1")), true, true);
        let refused = refused_before_card("calendar", "update_own_event", &args, &facts, "agent mind:main", Some(("s-1", "s-1")), true);
        (asks_by_kind_own(facts.kind, "calendar", "update_own_event", true, own), refused.is_some())
    };
    assert_eq!(decide(&f), (false, false), "no card");
    f.store.edit(&id, |e| e.title = "Dentist (mine)".into());
    assert_eq!(decide(&f), (true, true), "a card is not raised: the shell refuses, naming update_event");
}

/// `describe` is answered from what the app already holds: it asks the service for no event of the made ones, one by one.
#[test]
fn describe_asks_the_service_for_no_event_one_by_one() {
    let f = open(a_week());
    let ids: Vec<_> = (0..4).map(|_| made_by(&f, "mind:7")).collect();
    let before = f.store.asked_for("calendar.get_event").len();
    let state = f.state();
    assert_eq!(f.store.asked_for("calendar.get_event").len(), before, "no get_event for describe");
    assert_eq!(state["own_events"].as_array().unwrap().len(), ids.len());
}

// ── Check and write in one piece (#2031, 5) ──

/// A change of the person's that lands after the first read of a correction: the second read is not the event that was checked, so
/// nothing is written and nothing is stamped.
#[test]
fn an_edit_between_the_first_and_the_second_read_wins() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let edit = id.clone();
    f.store.after("calendar.get_event", 1, move |s| s.edit(&edit, |e| e.title = "Dentist (mine)".into()));
    let e = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap_err();
    assert!(e.contains("has been changed since") && e.contains("`update_event`"), "{e}");
    assert_eq!(times(&f, &id), ("Dentist (mine)".into(), "2026-09-30T15:00:00".into(), "2026-09-30T16:00:00".into()), "nothing of the correction was written");
    assert!(f.store.asked_for("calendar.update_event").is_empty());
    assert!(correct(&f, "mind:7", &id, json!({ "time": "17:00" })).is_err(), "and it is theirs from now on");
}

/// A change that lands after the second read, in a field the correction does not write: the result is not what was asked for and
/// nothing else, so it is not stamped. Take back of the make still works on a make; a correction after it is refused.
#[test]
fn an_edit_after_the_second_read_is_not_stamped_and_leaves_no_receipt() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let edit = id.clone();
    f.store.after("calendar.get_event", 2, move |s| s.edit(&edit, |e| e.location = Some("Main St".into())));
    let e = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap_err();
    assert!(e.contains("changed by somebody else") && e.contains("`update_event`"), "{e}");
    let e = correct(&f, "mind:7", &id, json!({ "time": "17:00" })).unwrap_err();
    assert!(e.contains("has been changed since"), "unstamped is touched: {e}");
    assert_eq!(f.state()["own_events"][0]["untouched"], json!(false));
}

/// Two corrections at once run one after the other: both stand, each receipt undoes its own step, the latest first.
#[test]
fn two_corrections_at_once_are_two_steps_in_a_row() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let one = f.app.act_as(Call::new("update_own_event", json!({ "id": id, "time": "16:30" })).as_agent("mind:7")).unwrap();
    let two = f.app.act_as(Call::new("update_own_event", json!({ "id": id, "time": "17:00" })).as_agent("mind:7")).unwrap();
    let (one, two) = (f.settled(one).unwrap(), f.settled(two).unwrap());
    let end = times(&f, &id).1;
    let (latest, first) = if end.contains("17:00") { (&two, &one) } else { (&one, &two) };
    let args = |a: &serde_json::Value| json!({ "id": a["take_back"]["args"]["id"], "key": a["take_back"]["args"]["key"] });
    assert!(press(&f, "take_back_correction", args(first)).is_err(), "the first is not the latest");
    press(&f, "take_back_correction", args(latest)).unwrap();
    press(&f, "take_back_correction", args(first)).unwrap();
    assert_eq!(times(&f, &id).1, "2026-09-30T15:00:00");
}

/// A person's edit that lands in the middle of a take-back: the step is not spent and the event is theirs.
#[test]
fn an_edit_in_the_middle_of_a_take_back_wins() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let done = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap();
    let edit = id.clone();
    f.store.after("calendar.get_event", 2, move |s| s.edit(&edit, |e| e.location = Some("Main St".into())));
    let args = json!({ "id": done["take_back"]["args"]["id"], "key": done["take_back"]["args"]["key"] });
    let e = press(&f, "take_back_correction", args.clone()).unwrap_err();
    assert!(e.contains("changed by somebody else"), "{e}");
    let e = press(&f, "take_back_correction", args).unwrap_err();
    assert!(e.contains("no longer as that correction left it"), "still theirs: {e}");
}

/// What belongs to an event that is gone goes with it.
#[test]
fn a_deleted_event_is_dropped_from_the_record() {
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    assert_eq!(f.state()["own_events"].as_array().unwrap().len(), 1);
    let done = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap();
    assert!(f.own.holds(&id));
    f.act("delete_event", json!({ "id": id })).unwrap();
    assert!(f.state().get("own_events").is_none());
    assert!(!f.own.holds(&id), "the event is gone, and so is what was kept of it");
    assert!(press(&f, "take_back_correction", json!({ "id": done["take_back"]["args"]["id"], "key": done["take_back"]["args"]["key"] })).is_err());
}

// ── Whatever somebody else changed while the mind wrote is not the mind's (#2031) ──

/// The five fields a correction and its take-back write, each with the edit of somebody else that lands in it, and a correction that
/// does not write that field (what both write over is theirs to lose and cannot be told apart).
fn foreign_edits() -> Vec<(&'static str, serde_json::Value, fn(&mut yantrik_ipc_contracts::calendar::CalendarEvent))> {
    let move_it = json!({ "time": "16:30" });
    let rename = json!({ "title": "Dentist, Dr Rao" });
    vec![
        ("title", move_it.clone(), |e| e.title = "Dentist, bring X-rays".into()),
        ("start", rename.clone(), |e| e.start = "2026-09-30T14:00:00".into()),
        ("end", rename.clone(), |e| e.end = "2026-09-30T19:00:00".into()),
        ("notes", move_it.clone(), |e| e.description = "bring X-rays".into()),
        ("reminder", move_it, |e| e.reminder_minutes = 45),
    ]
}

/// While the mind writes, somebody changes one of the five fields the write does not touch: it is theirs, nothing is stamped and no
/// receipt is kept.
#[test]
fn a_foreign_change_in_any_of_the_five_fields_during_a_correction_is_not_stamped() {
    for (field, ask, edit) in foreign_edits() {
        let f = open(a_week());
        let id = made_by(&f, "mind:7");
        let at = id.clone();
        f.store.after("calendar.get_event", 2, move |s| s.edit(&at, edit));
        let e = correct(&f, "mind:7", &id, ask).unwrap_err();
        assert!(e.contains("changed by somebody else") && e.contains("`update_event`"), "{field}: {e}");
        let e = correct(&f, "mind:7", &id, json!({ "time": "17:00" })).unwrap_err();
        assert!(e.contains("has been changed since"), "{field}: unstamped is touched: {e}");
        assert_eq!(f.state()["own_events"][0]["untouched"], json!(false), "{field}");
    }
}

/// The same while a take-back writes: the step is not spent and the event is theirs.
#[test]
fn a_foreign_change_in_any_of_the_five_fields_during_a_take_back_wins() {
    for (field, ask, edit) in foreign_edits() {
        // The correction of the other field is the one taken back.
        let ask = if field == "title" { json!({ "time": "16:30" }) } else { ask };
        let f = open(a_week());
        let id = made_by(&f, "mind:7");
        let done = correct(&f, "mind:7", &id, ask).unwrap();
        let at = id.clone();
        f.store.after("calendar.get_event", 2, move |s| s.edit(&at, edit));
        let args = json!({ "id": done["take_back"]["args"]["id"], "key": done["take_back"]["args"]["key"] });
        let e = press(&f, "take_back_correction", args.clone()).unwrap_err();
        assert!(e.contains("changed by somebody else"), "{field}: {e}");
        let e = press(&f, "take_back_correction", args).unwrap_err();
        assert!(e.contains("no longer as that correction left it"), "{field}: still theirs: {e}");
    }
}

// ── One lock for every write (#2031) ──

/// A write of any kind runs while the lock of the corrections is held, so that none lands between the reads and the write of one.
#[test]
fn every_write_of_the_app_runs_under_the_one_lock() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let held = |f: &super::Fixture, method: &str| {
        let seen = Arc::new(AtomicBool::new(false));
        let (own, flag) = (f.own.clone(), seen.clone());
        f.store.after(method, 1, move |_| flag.store(own.is_held(), Ordering::SeqCst));
        seen
    };
    let f = open(a_week());
    let id = made_by(&f, "mind:7");
    let seen = held(&f, "calendar.update_event");
    f.act("update_event", json!({ "id": id, "title": "Dentist (mine)" })).unwrap();
    assert!(seen.load(Ordering::SeqCst), "update_event");
    let seen = held(&f, "calendar.create_event");
    f.act("add_event", json!({ "title": "Lunch", "date": "2026-09-30", "time": "12:00" })).unwrap();
    assert!(seen.load(Ordering::SeqCst), "add_event");
    let seen = held(&f, "calendar.delete_event");
    f.act("delete_event", json!({ "id": id })).unwrap();
    assert!(seen.load(Ordering::SeqCst), "delete_event");
    let id = made_by(&f, "mind:7");
    let seen = held(&f, "calendar.delete_event");
    press(&f, "take_back_event", json!({ "id": id, "key": crate::take_back_key::mint(&id) })).unwrap();
    assert!(seen.load(Ordering::SeqCst), "the take-back of a make");
    let id = made_by(&f, "mind:7");
    let seen = held(&f, "calendar.update_event");
    correct(&f, "mind:7", &id, json!({ "time": "16:30" })).unwrap();
    assert!(seen.load(Ordering::SeqCst), "a correction");
}

// ── A day made without a time, then given one: the record knows what the change took away (#2153, round 3) ──

fn a_day_by(f: &super::Fixture, agent: &str) -> String {
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Party errands", "date": "2026-09-28" })).as_agent(agent)).unwrap();
    f.settled(made).unwrap()["id"].as_str().unwrap().to_string()
}

/// A mind adds an event with no time, follows the answer ("change it with `time`") and corrects it: the change stands, and the
/// next correction and the take-back work, as for any event it made.
#[test]
fn a_mind_that_follows_the_advice_can_correct_again_and_take_it_back() {
    let f = open(a_week());
    let id = a_day_by(&f, "mind:7");
    let first = correct(&f, "mind:7", &id, json!({ "time": "16:30" })).expect("the advice can be followed");
    assert_eq!(first["all_day"], json!(false), "{first}");
    let stored = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    assert!(!stored.is_all_day);
    assert_eq!((stored.start.as_str(), stored.end.as_str()), ("2026-09-28T16:30:00", "2026-09-28T17:30:00"));
    let second = correct(&f, "mind:7", &id, json!({ "time": "17:00" })).expect("a later correction is not refused");
    assert_eq!(times(&f, &id).1, "2026-09-28T17:00:00");
    let back = |a: &serde_json::Value| json!({ "id": a["take_back"]["args"]["id"], "key": a["take_back"]["args"]["key"] });
    press(&f, "take_back_correction", back(&second)).unwrap();
    press(&f, "take_back_correction", back(&first)).expect("the take-back brings the day back");
    let day = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    assert!(day.is_all_day, "all day again: {day:?}");
    assert_eq!((day.start.as_str(), day.end.as_str()), ("2026-09-28T00:00:00", "2026-09-28T23:59:00"));
}

/// An event over several days is not made into one hour on its first day without a word: the refusal says what to do.
#[test]
fn a_time_for_an_event_of_several_days_is_refused_and_says_what_to_do() {
    let f = open(a_week());
    let made = f.app.act_as(Call::new("add_event", json!({ "title": "Conference", "date": "2026-09-28", "all_day": true, "end_date": "2026-10-02" })).as_agent("mind:7")).unwrap();
    let id = f.settled(made).unwrap()["id"].as_str().unwrap().to_string();
    let refused = f.act("update_event", json!({ "id": id, "time": "09:00" })).unwrap_err();
    assert!(refused.contains("it runs from 28 September to 2 October: say `date` too, or add a new event"), "{refused}");
    let refused = correct(&f, "mind:7", &id, json!({ "time": "09:00" })).unwrap_err();
    assert!(refused.contains("it runs from 28 September to 2 October: say `date` too, or add a new event"), "{refused}");
    let stored = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    assert!(stored.is_all_day && stored.end.starts_with("2026-10-02"), "nothing changed: {stored:?}");
    // With a `date` it is one hour on that day, as asked; a single day needs no date.
    f.act("update_event", json!({ "id": id, "date": "2026-09-30", "time": "09:00" })).unwrap();
    let one = f.store.stored().into_iter().find(|e| e.id == id).unwrap();
    assert_eq!((one.start.as_str(), one.end.as_str()), ("2026-09-30T09:00:00", "2026-09-30T10:00:00"));
}

/// A repeated event changes in every one of its repeats, and the answer says so.
#[test]
fn the_answer_for_a_repeated_event_says_that_every_one_changes() {
    let f = open(a_week());
    let made = f.act("add_event", json!({ "title": "Standup", "date": "2026-09-28", "all_day": true })).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    f.store.edit(&id, |e| e.recurrence = Some("FREQ=WEEKLY".into()));
    let changed = f.act("update_event", json!({ "id": id, "time": "09:00" })).unwrap();
    let said = changed["note"].as_str().expect("the answer says it repeats");
    assert!(said.contains("repeats") && said.contains("every one of them"), "{said}");
    let plain = f.act("add_event", json!({ "title": "Once", "date": "2026-09-29", "time": "10:00" })).unwrap();
    let again = f.act("update_event", json!({ "id": plain["id"], "time": "11:00" })).unwrap();
    assert!(again.get("note").is_none(), "{again}");
}


#[test]
fn cancellation_checks_the_words_on_the_card_before_removing_anything() {
    let f = open(a_week());
    let made = f.app.act_as(Call::new("add_event", json!({"title":"Dentist", "date":"2026-09-23", "time":"16:00"})).as_agent("mind:7")).unwrap();
    let id = f.settled(made).unwrap()["id"].clone();
    let args = json!({"id":id, "title":"Dentist", "date":"2026-09-23", "time":"16:00"});
    for (key, value) in [("date", "2026-09-24"), ("time", "16:01"), ("title", "Lunch")] {
        let mut stale = args.clone();
        stale[key] = json!(value);
        let call = f.app.act_as(Call::new("delete_own_event", stale).as_agent("mind:7")).unwrap();
        assert!(f.settled(call).is_err(), "{key}");
        assert!(f.store.asked_for("calendar.delete_event").is_empty());
    }
    let call = f.app.act_as(Call::new("delete_own_event", args).as_agent("mind:7")).unwrap();
    assert_eq!(f.settled(call).unwrap(), json!({"deleted":"Dentist", "id":id}));
}

#[test]
fn cancellation_without_id_uses_the_exact_start_and_never_guesses() {
    let f = open(a_week().holding("later", "Standup", "2026-09-23T16:00:00", "2026-09-23T16:15:00"));
    let at = |time: &str| json!({"title":"Standup", "date":"2026-09-23", "time":time});
    for invalid in ["", "16", "9:30", "16:60", "24:00"] {
        assert!(f.act("delete_event", at(invalid)).is_err(), "{invalid}");
    }
    let none = f.act("delete_event", at("16:01")).unwrap_err();
    assert!(none.contains("ev-standup") && none.contains("later"), "{none}");
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
    assert_eq!(f.act("delete_event", at("16:00")).unwrap()["id"], "later");
    assert!(f.store.stored().iter().any(|e| e.id == "ev-standup"));

    let f = open(a_week().holding("twin", "Standup", "2026-09-23T09:30:00", "2026-09-23T10:15:00"));
    let many = f.act("delete_event", at("09:30")).unwrap_err();
    assert!(many.contains("ev-standup") && many.contains("twin"), "{many}");
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
}

#[test]
fn cancellation_without_id_still_checks_the_creator() {
    let f = open(a_week());
    let args = json!({"title":"Dentist appointment", "date":"2026-12-31", "time":"16:00"});
    let made = f.app.act_as(Call::new("add_event", args.clone()).as_agent("mind:7")).unwrap();
    let id = f.settled(made).unwrap()["id"].clone();
    let remove = |agent: &str| f.app.act_as(Call::new("delete_own_event", args.clone()).as_agent(agent)).unwrap();
    assert!(f.settled(remove("mind:8")).is_err());
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
    assert_eq!(f.settled(remove("mind:7")).unwrap()["id"], id);
}

#[test]
fn cancellation_without_id_keeps_an_event_rescheduled_during_lookup() {
    let f = open(a_week());
    f.store.after("calendar.events", 1, |s| s.edit("ev-standup", |e| e.start = "2026-09-23T10:00:00".into()));
    let args = json!({"title":"Standup", "date":"2026-09-23", "time":"09:30"});
    assert!(f.act("delete_event", args).is_err());
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
}

#[test]
fn cancellation_without_id_never_treats_an_all_day_event_as_midnight() {
    let f = open(a_week().holding("holiday", "Leave", "2026-09-23T00:00:00", "2026-09-23T23:59:59"));
    f.store.edit("holiday", |e| e.is_all_day = true);
    let args = json!({"title":"Leave", "date":"2026-09-23", "time":"00:00"});
    assert!(f.act("delete_event", args).is_err());
    assert!(f.store.asked_for("calendar.delete_event").is_empty());
}
