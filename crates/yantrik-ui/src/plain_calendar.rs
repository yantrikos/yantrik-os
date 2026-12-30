//! What the calendar says of an event id, for the move question (#2166). Only the calendar service is asked;
//! nothing from the card's own arguments but the id goes into the call, and a service that is slow or does
//! not know the id gives `None`, so the card stays as it was.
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

#[cfg(test)]
thread_local! {
    static KNOWN: std::cell::RefCell<Vec<(String, Was)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A test's calendar: the id is known with this event, on this thread only.
#[cfg(test)]
pub(super) fn know(id: &str, was: Was) {
    KNOWN.with(|known| known.borrow_mut().push((id.to_string(), was)));
}

#[cfg(test)]
pub(super) fn was(id: &str) -> Option<Was> {
    KNOWN.with(|known| known.borrow().iter().rev().find(|(known, _)| known == id).map(|(_, was)| was.clone()))
}

#[cfg(not(test))]
pub(super) fn was(id: &str) -> Option<Was> {
    use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
    static CACHE: std::sync::Mutex<Vec<(String, std::time::Instant, Option<Was>)>> = std::sync::Mutex::new(Vec::new());
    const KEEP: std::time::Duration = std::time::Duration::from_secs(5);
    const WAIT: std::time::Duration = std::time::Duration::from_millis(1500);
    let now = std::time::Instant::now();
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|(_, at, _)| now.duration_since(*at) < KEEP);
        if let Some((_, _, found)) = cache.iter().find(|(known, ..)| known == id) {
            return found.clone();
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = id.to_string();
    std::thread::Builder::new()
        .name("yos-approval-event".into())
        .spawn(move || {
            let _ = tx.send(ServiceCalendar.get(&asked));
        })
        .ok()?;
    let found = match rx.recv_timeout(WAIT) {
        Ok(Ok(event)) => start_of(&event.start)
            .filter(|_| !event.title.trim().is_empty())
            .map(|start| Was { title: event.title, start, all_day: event.is_all_day }),
        Ok(Err(_)) => None,
        // Slow: not cached, so the next draw asks again.
        Err(_) => return None,
    };
    if let Ok(mut cache) = CACHE.lock() {
        cache.push((id.to_string(), now, found.clone()));
    }
    found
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
