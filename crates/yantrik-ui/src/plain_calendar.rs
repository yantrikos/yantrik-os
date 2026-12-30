//! What the calendar says of an event id, for the move question (#2166). Only the calendar service is asked, off the thread that
//! draws; nothing from the card's own arguments but the id goes into the call, and a service that is slow or does not know the id
//! gives `None`, so the card stays as it was.
use crate::plain_move::Was;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};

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
/// Blocks on a local socket: never called from the thread that draws.
pub(super) fn fetch(id: &str) -> Option<Was> {
    use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
    let event = ServiceCalendar.get(id).ok()?;
    let (start, end) = (start_of(&event.start)?, start_of(&event.end)?);
    (!event.title.trim().is_empty()).then_some(Was { title: event.title, start, end, all_day: event.is_all_day, repeats: event.recurrence.is_some() })
}

/// A move of this event is asked: the calendar is asked about it once, on a thread of its own, and the answer is kept with the card.
pub(super) fn ask(card: &str, event: &str) {
    #[cfg(test)]
    crate::plain_event::expect(card, event);
    #[cfg(not(test))]
    spawn(card, event);
}

#[cfg(not(test))]
fn spawn(card: &str, event: &str) {
    crate::plain_event::expect(card, event);
    let (card, event) = (card.to_string(), event.to_string());
    let _ = std::thread::Builder::new().name("yos-approval-event".into()).spawn(move || crate::plain_event::settle(&card, fetch(&event)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_moments_read_as_the_local_ones() {
        let at = |d: u32, h: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, 0, 0);
        assert_eq!(start_of("2026-12-30T12:00:00"), at(30, 12));
        assert_eq!(start_of("2026-12-30T12:00:00.250").map(|t| t.date()), at(30, 12).map(|t| t.date()));
        assert_eq!(start_of("2026-12-30"), at(30, 0));
        assert_eq!(start_of("soon"), None);
        assert!(start_of("2026-12-30T12:00:00+00:00").is_some());
    }
}
