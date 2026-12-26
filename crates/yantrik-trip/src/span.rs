//! Which trip it is, from the events that name it, and everything it is made of.

use std::collections::HashMap;

use crate::names::{fold_text, has_trip_word, needles_for, place_key, same_place, tidy, Needle, Text};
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
        // A span is a whole-day event or one of 24 hours or more: a night flight touches two days and is not the trip.
        if events[i].all_day || events[i].long { spans.push((s, e)) } else { singles.push((s, e)) }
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

/// What is looked for in records for a name: "New York City" is found as "New York".
pub fn key_of(shown: &str) -> String {
    let words: Vec<&str> = shown.split_whitespace().collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() && fold_text(last) == "city" && crate::names::SHORT_WITHOUT_CITY.contains(&fold_text(&rest.join(" ")).as_str()) => rest.join(" "),
        _ => shown.to_string(),
    }
}

/// The number of different names in `names`, as people tell places apart: whole, any case, accents folded.
fn distinct<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    let mut seen: Vec<String> = Vec::new();
    for n in names {
        let f = place_key(n);
        if !seen.contains(&f) {
            seen.push(f);
        }
    }
    seen.len()
}

/// The events that name the trip, by every spelling of its name: the full name first ("Oklahoma City"), and the short one ("Oklahoma")
/// only when the full has no trip still to come (a dinner last month in "New York City" does not hide January's "New York trip").
/// "Call with Oklahoma office" is not a trip: an event found by the short name alone needs a travel word, a whole day or a location.
/// With nothing at either, the short name is what is looked for in notes and files, as it always was. Gives the name looked for, the
/// events that have it and the ones with no readable time.
fn search(shown: &str, r: &Records, now: Day) -> (String, Vec<usize>, usize) {
    let short = key_of(shown);
    let mut tries = vec![(shown.to_string(), false)];
    if short != shown {
        tries.push((short.clone(), true));
    }
    let mut past: Option<(String, Vec<usize>, usize)> = None;
    // Events with no readable time that name it: said, but they cannot say which trip is coming, so they hide none.
    let mut unread_before = 0;
    for (key, by_short) in &tries {
        let needles = needles_for(key, false);
        let has = |e: &Event| needles.iter().any(|n| names(e, n));
        let strong = |e: &Event| !by_short || e.all_day || e.long || needles.iter().any(|n| n.count(&e.location) > 0) || has_trip_word(&e.title) || places::is_travel(&e.title);
        let named: Vec<usize> = (0..r.events.len()).filter(|i| r.events[*i].start.is_some() && has(&r.events[*i]) && strong(&r.events[*i])).collect();
        let unread = r.events.iter().filter(|e| e.start.is_none() && has(e) && strong(e)).count();
        if named.is_empty() && unread == 0 {
            continue;
        }
        let coming = chosen(&groups(r.events, &named), now).is_some_and(|(_, to)| to >= now);
        if coming {
            return (key.clone(), named, unread + unread_before);
        }
        if named.is_empty() {
            unread_before += unread;
        }
        // A trip that is over is kept only until a spelling has one that is coming; one that could not be read gives way to a past one.
        if past.as_ref().map_or(true, |p| p.1.is_empty() && !named.is_empty()) {
            past = Some((key.clone(), named, unread));
        }
    }
    match past {
        Some((key, named, unread)) => (key, named, unread.max(unread_before)),
        None => (short, Vec::new(), 0),
    }
}

/// The name as the first of the events that name it writes it, in its title or its location.
fn written(key: &str, events: &[Event], named: &[usize]) -> Option<String> {
    let needles = needles_for(key, false);
    let mut order: Vec<usize> = named.to_vec();
    order.sort_by_key(|i| events[*i].start);
    order.iter().find_map(|i| needles.iter().find_map(|n| n.written(&events[*i].title).or_else(|| n.written(&events[*i].location))))
}

pub fn find(name: &str, r: &Records, now: Day) -> Found {
    let shown = tidy(name);
    let (key, named, unread) = search(&shown, r, now);
    let Some((from, to)) = chosen(&groups(r.events, &named), now) else { return no_dates(&shown, &key, r, unread) };
    // The name is the calendar's own: "bangalore" typed small is "Bangalore" where the person's event writes it so.
    let shown = written(&key, r.events, &named).map_or(shown, |w| tidy(&w));
    let inside: Vec<usize> = (0..r.events.len()).filter(|i| matches!((r.events[*i].start, r.events[*i].end), (Some(s), Some(e)) if s <= to && e >= from)).collect();
    // Whether something else of the person's names a whole-day title: a note, a file, a location, the trip's own title.
    let mut asked: HashMap<(String, usize), bool> = HashMap::new();
    let mut named_too = |place: &str, event: usize| -> bool {
        *asked.entry((fold_text(place), event)).or_insert_with(|| {
            let ns = needles_for(place, true);
            let as_hit = |title: &str, text: &str| ns.iter().any(|n| n.count(title) > 0) || ns.iter().map(|n| n.count_in(&Text::new(text))).sum::<usize>() >= 2;
            r.notes.iter().any(|x| as_hit(&x.title, &x.text))
                || r.files.iter().any(|f| ns.iter().any(|n| n.count(&f.name) > 0))
                || inside.iter().any(|&i| i != event && (places::town(&r.events[i].location).is_some_and(|t| same_place(&t, place)) || (places::is_trip_title(&r.events[i].title, &key) && ns.iter().any(|n| n.count(&r.events[i].title) > 0))))
        })
    };
    // Every place, in order; the first few are drawn.
    let mut all = places::build(&shown, &key, r.events, &inside, from, to, &mut named_too);
    let home = places::travels(r.events, &inside, from, to);
    let cap = if home { MOST_PLACES - 2 } else { MOST_PLACES };
    let real_names = distinct(all.iter().map(|p| p.name.as_str()));
    all.truncate(cap);
    let drawn_names = distinct(all.iter().map(|p| p.name.as_str()));
    let more_places = real_names - drawn_names;
    let place_names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    let refs: Vec<&str> = place_names.iter().map(String::as_str).collect();
    let found = things::hits(&key, &refs, r.notes, r.files);
    let (found_notes, found_files) = (found.iter().filter(|h| h.kind == Kind::Note).count(), found.iter().filter(|h| h.kind == Kind::File).count());
    // Which places nothing names, by what a title or a name says: the things found, drawn or not.
    let mut lacking: Vec<String> = Vec::new();
    for p in &all {
        let by_name = |h: &things::Hit| things::names_place(h, &p.name) || (same_place(&p.name, &shown) && things::names_place(h, &key));
        if !found.iter().any(by_name) && !lacking.iter().any(|n| same_place(n, &p.name)) {
            lacking.push(p.name.clone());
        }
    }
    let mut out = all;
    if home {
        out.insert(0, places::home(from));
        out.push(places::home(to));
    }
    let (things, more_things) = things::place_them(&shown, &key, found, r.events, &inside, &mut out, from, to);
    let days_n = (to - from + 1) as usize;
    let mut sentence = words::counted(days_n, drawn_names, more_places);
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
    Found::Trip(Trip { name: shown, from, to, places: out, more_places, things, more_things, unread, sentence })
}

fn no_dates(shown: &str, key: &str, r: &Records, unread: usize) -> Found {
    let found = things::hits(key, &[], r.notes, r.files);
    let make = |h: &things::Hit| Thing { name: h.name.clone(), kind: h.kind, of: h.of, day: 0, place: 0, within: 0.0 };
    let notes: Vec<Thing> = found.iter().filter(|h| h.kind == Kind::Note).map(make).collect();
    let files: Vec<Thing> = found.iter().filter(|h| h.kind == Kind::File).map(make).collect();
    let line = words::no_dates(shown, notes.len(), files.len(), unread);
    Found::NoDates(Without { name: shown.to_string(), notes, files, unread, line })
}
