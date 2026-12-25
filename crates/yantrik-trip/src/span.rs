//! Which trip it is, from the events that name it, and everything it is made of.

use crate::names::{has_trip_word, tidy, Needle};
use crate::{places, things, words, Day, Event, Found, Kind, Records, Thing, Trip, Without, GAP_DAYS, MOST_PLACES, PAST_DAYS};

fn names(e: &Event, n: &Needle) -> bool {
    if n.ambiguous() {
        n.count(&e.location) > 0 || (has_trip_word(&e.title) && n.count(&e.title) > 0)
    } else {
        n.count(&e.title) > 0 || n.count(&e.location) > 0
    }
}

/// Spans of the events that name it: an event of several days is one by itself, single days within [`GAP_DAYS`] of each
/// other are one together. Earliest first.
fn groups(events: &[Event], named: &[usize]) -> Vec<(Day, Day)> {
    let mut spans: Vec<(Day, Day)> = Vec::new();
    let mut singles: Vec<(Day, Day)> = Vec::new();
    for &i in named {
        let (Some(s), Some(e)) = (events[i].start, events[i].end) else { continue };
        if e > s { spans.push((s, e)) } else { singles.push((s, e)) }
    }
    singles.sort();
    let mut joined: Vec<(Day, Day)> = Vec::new();
    for (s, e) in singles {
        match joined.last_mut() {
            Some(last) if s - last.1 <= GAP_DAYS => last.1 = last.1.max(e),
            _ => joined.push((s, e)),
        }
    }
    spans.extend(joined);
    spans.sort();
    // One inside another, or crossing, is one.
    let mut merged: Vec<(Day, Day)> = Vec::new();
    for (s, e) in spans {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    merged
}

/// The one taken: the first that has not ended, else the latest that ended within [`PAST_DAYS`].
fn chosen(spans: &[(Day, Day)], now: Day) -> Option<(Day, Day)> {
    spans.iter().copied().find(|(_, e)| *e >= now).or_else(|| spans.iter().copied().filter(|(_, e)| now - *e <= PAST_DAYS).max_by_key(|(_, e)| *e))
}

pub fn find(name: &str, r: &Records, now: Day) -> Found {
    let needle = Needle::new(name);
    let shown = tidy(name);
    let named: Vec<usize> = (0..r.events.len()).filter(|i| r.events[*i].start.is_some() && names(&r.events[*i], &needle)).collect();
    let unread = r.events.iter().filter(|e| e.start.is_none() && names(e, &needle)).count();
    let Some((from, to)) = chosen(&groups(r.events, &named), now) else { return no_dates(&shown, r, unread) };
    let inside: Vec<usize> = (0..r.events.len()).filter(|i| matches!((r.events[*i].start, r.events[*i].end), (Some(s), Some(e)) if s <= to && e >= from)).collect();
    // Every place, in order; the first few are drawn.
    let mut all = places::build(&shown, r.events, &inside, from, to);
    let home = places::travels(r.events, &inside, from, to);
    let cap = if home { MOST_PLACES - 2 } else { MOST_PLACES };
    let real = all.len();
    all.truncate(cap);
    let more_places = real - all.len();
    let place_names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    let refs: Vec<&str> = place_names.iter().map(String::as_str).collect();
    let found = things::hits(&shown, &refs, r.notes, r.files);
    let (found_notes, found_files) = (found.iter().filter(|h| h.kind == Kind::Note).count(), found.iter().filter(|h| h.kind == Kind::File).count());
    let (things, more_things, days) = things::place_them(&shown, found, r.events, &inside, &all, from, to);
    // Which places nothing hangs on, by name: the things found, drawn or not.
    let mut lacking: Vec<String> = Vec::new();
    for p in &all {
        let has = days.iter().any(|d| (p.from..=p.to).contains(d));
        let seen = lacking.iter().any(|n| n == &p.name);
        let held = all.iter().any(|q| q.name == p.name && days.iter().any(|d| (q.from..=q.to).contains(d)));
        if !has && !held && !seen {
            lacking.push(p.name.clone());
        }
    }
    let days_n = (to - from + 1) as usize;
    let mut sentence = if more_places > 0 { words::counted(days_n, all.len(), more_places) } else { words::counted(days_n, real, 0) };
    sentence.push(' ');
    if lacking.is_empty() {
        sentence.push_str(&words::things(found_notes, found_files));
    } else {
        sentence.push_str(&words::lacking(&lacking));
    }
    if unread > 0 {
        sentence.push(' ');
        sentence.push_str(&words::unread(unread));
    }
    let mut out = all;
    if home {
        out.insert(0, places::home(from));
        out.push(places::home(to));
    }
    Found::Trip(Trip { name: shown, from, to, places: out, more_places, things, more_things, unread, sentence })
}

fn no_dates(shown: &str, r: &Records, unread: usize) -> Found {
    let found = things::hits(shown, &[], r.notes, r.files);
    let make = |h: &things::Hit| Thing { name: h.name.clone(), kind: h.kind, of: h.of, day: 0, moment: 0.0 };
    let notes: Vec<Thing> = found.iter().filter(|h| h.kind == Kind::Note).map(make).collect();
    let files: Vec<Thing> = found.iter().filter(|h| h.kind == Kind::File).map(make).collect();
    let line = words::no_dates(shown, notes.len(), files.len(), unread);
    Found::NoDates(Without { name: shown.to_string(), notes, files, unread, line })
}
