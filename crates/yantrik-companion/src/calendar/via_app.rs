//! The companion makes an event through Calendar's own `add_event`, not around it (#1557).
//!
//! `calendar_create_event` used to write to `calendar-service` directly, so the Calendar app never
//! saw the act: no take-back key, no receipt, no Take back. Now the app is asked, as any helper
//! asks it, and its answer (the id) is read back from the service for the event the tool reports.
//! This file is pure: [`add_event_args`] turns the service's parameters into the app's arguments, and
//! [`make`] runs the two calls it is handed.

use serde_json::{json, Value};
use yantrik_ipc_contracts::calendar::{CalendarEvent, CreateEventParams};

use super::stamps;

/// What the app says of the act: one sentence for a card, if one goes up.
pub const PURPOSE: &str = "Put an event on the calendar";

/// `add_event`'s arguments for `p`: the title, the day, the clock, how long, and the optional rest.
/// The whole span goes through: an end on a later day is `end_date`, a timed event's end is `end_time`.
pub fn add_event_args(p: &CreateEventParams) -> Result<Value, String> {
    let date = stamps::date_of(&p.start);
    let last = stamps::date_of(&p.end);
    let mut args = json!({ "title": p.title, "date": date });
    if last != date {
        args["end_date"] = json!(last);
    }
    if p.is_all_day {
        args["all_day"] = json!(true);
    } else {
        let (start, end) = (parse(&p.start)?, parse(&p.end)?);
        args["time"] = json!(start.format("%H:%M").to_string());
        args["end_time"] = json!(end.format("%H:%M").to_string());
        if let Some(minutes) = p.reminder_minutes {
            args["reminder_minutes"] = json!(minutes);
        }
    }
    if !p.description.is_empty() {
        args["notes"] = json!(p.description);
    }
    if let Some(place) = p.location.as_deref().filter(|l| !l.is_empty()) {
        args["location"] = json!(place);
    }
    let people: Vec<&str> = p.attendees.iter().map(|a| a.email.as_str()).filter(|e| !e.is_empty()).collect();
    if !people.is_empty() {
        args["attendees"] = json!(people.join(", "));
    }
    Ok(args)
}

fn parse(stamp: &str) -> Result<chrono::NaiveDateTime, String> {
    chrono::NaiveDateTime::parse_from_str(stamp.trim(), "%Y-%m-%dT%H:%M:%S").map_err(|_| format!("`{stamp}` is not a stored time"))
}

/// The id the app's answer names for the event it stored (`add_event` answers `{added, id, ...}`, bare or under `result`).
pub fn id_of(reply: &Value) -> Option<String> {
    let answer = reply.get("result").filter(|r| r.get("id").is_some()).unwrap_or(reply);
    answer["id"].as_str().filter(|i| !i.is_empty()).map(str::to_string)
}

/// Make the event: `act` is the app's `add_event`, `get` reads an event back from the service.
pub fn make(act: &dyn Fn(&Value) -> Result<Value, String>, get: &dyn Fn(&str) -> Result<CalendarEvent, String>, p: &CreateEventParams) -> Result<CalendarEvent, String> {
    let reply = act(&add_event_args(p)?)?;
    let id = id_of(&reply).ok_or_else(|| "Calendar answered, but did not say which event it stored".to_string())?;
    get(&id).map_err(|e| made_but_unread(&id, &e))
}

/// What the tool says when Calendar made the event but it could not be read back: it exists, it has a receipt,
/// and making it again would put a second one beside it.
pub const MADE: &str = "The event was made";

pub fn made_but_unread(id: &str, why: &str) -> String {
    format!("{MADE} (ID: {id}), but could not be read back ({why}). It is on the calendar: do not make it again; calendar_list_events shows it.")
}

/// A failed make, as the tool says it: an event that was made is never reported as not made.
pub fn say_failure(why: &str) -> String {
    if why.starts_with(MADE) { why.to_string() } else { format!("The event was NOT created: {why}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ipc_contracts::calendar::{Attendee, AttendeeStatus};

    fn params() -> CreateEventParams {
        CreateEventParams {
            title: "Review".into(),
            start: "2026-03-10T14:00:00".into(),
            end: "2026-03-10T15:30:00".into(),
            description: "agenda".into(),
            location: Some("Room 4".into()),
            color: String::new(),
            is_all_day: false,
            attendees: vec![Attendee { name: String::new(), email: "a@example.com".into(), status: AttendeeStatus::Pending }, Attendee { name: String::new(), email: "b@example.com".into(), status: AttendeeStatus::Pending }],
            creator: None,
            reminder_minutes: Some(30),
        }
    }

    #[test]
    fn the_event_is_asked_for_in_the_apps_own_words() {
        let args = add_event_args(&params()).unwrap();
        assert_eq!(args, json!({ "title": "Review", "date": "2026-03-10", "time": "14:00", "end_time": "15:30", "reminder_minutes": 30, "notes": "agenda", "location": "Room 4", "attendees": "a@example.com, b@example.com" }));
    }

    #[test]
    fn a_whole_day_has_no_clock_and_no_reminder() {
        let mut p = params();
        (p.is_all_day, p.start, p.end) = (true, "2026-03-10T00:00:00".into(), "2026-03-10T23:59:59".into());
        let args = add_event_args(&p).unwrap();
        assert_eq!((args["all_day"].as_bool(), args.get("time"), args.get("end_time"), args.get("reminder_minutes")), (Some(true), None, None, None));
        assert!(args.get("end_date").is_none(), "one day");
        p.end = "2026-03-12T23:59:59".into();
        assert_eq!(add_event_args(&p).unwrap()["end_date"], "2026-03-12", "three days, not one");
    }

    #[test]
    fn a_timed_event_past_midnight_keeps_its_end() {
        let mut p = params();
        (p.start, p.end) = ("2026-03-10T22:00:00".into(), "2026-03-11T06:30:00".into());
        let args = add_event_args(&p).unwrap();
        assert_eq!((args["end_date"].as_str(), args["end_time"].as_str()), (Some("2026-03-11"), Some("06:30")));
    }

    #[test]
    fn the_id_the_app_gives_is_what_is_read_back_and_a_refusal_makes_nothing() {
        let stored = std::cell::RefCell::new(Vec::new());
        let act = |args: &Value| -> Result<Value, String> { stored.borrow_mut().push(args.clone()); Ok(json!({ "result": { "added": "Review", "id": "ev-9" } })) };
        let get = |id: &str| -> Result<CalendarEvent, String> { Err(format!("read {id}")) };
        let said = make(&act, &get, &params()).unwrap_err();
        assert!(said.starts_with(MADE) && said.contains("ev-9") && said.contains("do not make it again"), "{said}");
        assert_eq!(say_failure(&said), said, "never reported as not made");
        assert_eq!(say_failure("no"), "The event was NOT created: no");
        assert_eq!(stored.borrow().len(), 1);
        let refused = |_: &Value| -> Result<Value, String> { Err("The person said no".into()) };
        assert_eq!(make(&refused, &get, &params()).unwrap_err(), "The person said no");
        assert!(make(&|_| Ok(json!({ "added": "x" })), &get, &params()).is_err(), "an answer with no id is not an event");
    }
}
