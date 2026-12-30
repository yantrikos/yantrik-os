//! What the calendar says of an event id, for the move question (#2166). Only the calendar service is asked, just before the card is
//! made; nothing from the request but the id goes into the call, and a service that is slow, does not know the id or answers with
//! another event gives `None`, so the card is the old one.
use crate::plain_move::Was;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use std::sync::mpsc;
use std::time::Duration;

/// The moment the calendar stores, as the local one: its own `T` form, an offset form, or a bare date (all day).
#[cfg_attr(test, allow(dead_code))]
pub(super) fn start_of(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f"))
        .ok()
        .or_else(|| DateTime::parse_from_rfc3339(text).ok().map(|at| at.with_timezone(&Local).naive_local()))
        .or_else(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().and_then(|day| day.and_hms_opt(0, 0, 0)))
}

/// The event as the calendar service says it, or `None` when it is slow, does not know the id, or says what cannot be read.
/// Blocks on a local socket: `known` calls it on a thread of its own and waits for it no longer than `WAIT`.
pub(super) fn fetch(id: &str) -> Option<Was> {
    use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
    let event = ServiceCalendar.get(id).ok().filter(|event| is_the_one(id, &event.id))?;
    let (start, end) = (start_of(&event.start)?, start_of(&event.end)?);
    (!event.title.trim().is_empty()).then_some(Was { title: event.title, start, end, all_day: event.is_all_day, repeats: event.recurrence.is_some() })
}

/// Whether the event that came back is the one that was asked for.
fn is_the_one(asked: &str, got: &str) -> bool {
    !asked.is_empty() && asked == got
}

/// How long a request waits for the calendar before the card is the old one.
const WAIT: Duration = Duration::from_millis(1500);

/// What the calendar says of the event, asked when a card is certain and does not exist yet: the card is born with it, or with
/// nothing. Never more than `WAIT`, and never an answer that is late, slow to read or wrong.
pub(super) fn known(id: &str) -> Option<Was> {
    within(id, WAIT, fetch)
}

fn within(id: &str, limit: Duration, ask: impl FnOnce(&str) -> Option<Was> + Send + 'static) -> Option<Was> {
    let (tx, rx) = mpsc::channel();
    let id = id.to_string();
    std::thread::Builder::new().name("yos-approval-event".into()).spawn(move || drop(tx.send(ask(&id)))).ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_stored_moments_read_as_the_local_ones() {
        let at = |d: u32, h: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, 0, 0);
        assert_eq!(start_of("2026-12-30T12:00:00"), at(30, 12));
        assert_eq!(start_of("2026-12-30T12:00:00.250").map(|t| t.date()), at(30, 12).map(|t| t.date()));
        assert_eq!(start_of("2026-12-30"), at(30, 0));
        assert_eq!(start_of("soon"), None);
        assert!(start_of("2026-12-30T12:00:00+00:00").is_some());
    }

    fn lunch() -> Was {
        let start = NaiveDate::from_ymd_opt(2030, 12, 30).unwrap().and_hms_opt(12, 0, 0).unwrap();
        Was { title: "Lunch".into(), start, end: start + chrono::Duration::hours(1), all_day: false, repeats: false }
    }

    #[test]
    fn a_calendar_that_answers_at_once_is_taken() {
        assert_eq!(within("e1", Duration::from_millis(1500), |_| Some(lunch())), Some(lunch()));
    }

    #[test]
    fn a_calendar_that_answers_after_a_second_is_still_taken() {
        let slow = |_: &str| {
            std::thread::sleep(Duration::from_millis(300));
            Some(lunch())
        };
        assert_eq!(within("e1", Duration::from_millis(1500), slow), Some(lunch()));
    }

    #[test]
    fn a_calendar_that_never_answers_is_waited_for_no_longer_than_the_limit() {
        let begun = Instant::now();
        let never = |_: &str| {
            std::thread::sleep(Duration::from_secs(5));
            Some(lunch())
        };
        assert_eq!(within("e1", Duration::from_millis(200), never), None);
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_calendar_that_answers_wrongly_gives_nothing() {
        assert_eq!(within("e1", Duration::from_millis(1500), |_| None), None, "an id it does not know, or an answer that cannot be read");
        assert_eq!(within("e1", Duration::from_millis(1500), |_| -> Option<Was> { panic!("garbled") }), None);
    }

    #[test]
    fn another_event_than_the_one_asked_for_is_not_taken() {
        assert!(is_the_one("e1", "e1"));
        for other in ["e2", "", "E1", "e1 "] {
            assert!(!is_the_one("e1", other), "{other:?}");
        }
        assert!(!is_the_one("", ""));
    }

    #[test]
    fn only_the_id_goes_to_the_calendar() {
        assert_eq!(within("e1", Duration::from_millis(1500), |id| (id == "e1").then(lunch)), Some(lunch()));
    }
}
