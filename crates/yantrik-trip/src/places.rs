//! The places of a trip, in order, from the events inside its span.

use crate::names::{fold_text, tidy, word_char};
use crate::{Day, Event, Place};

const COUNTRIES: &[&str] = &[
    "india", "usa", "u.s.a.", "us", "u.s.", "united states", "united states of america", "uk", "u.k.", "united kingdom", "england", "scotland", "wales", "ireland", "france", "germany", "spain", "italy", "portugal", "netherlands", "belgium", "switzerland", "austria", "greece", "turkey", "japan", "china", "thailand", "vietnam", "indonesia", "singapore", "malaysia", "nepal", "bhutan", "sri lanka", "bangladesh", "pakistan", "uae", "united arab emirates", "australia", "new zealand", "canada", "mexico", "brazil", "argentina", "peru", "chile", "south africa", "kenya", "egypt", "morocco", "norway", "sweden", "denmark", "finland", "iceland", "poland", "czechia", "czech republic", "hungary", "croatia", "russia", "south korea", "maldives", "philippines", "cambodia",
];

/// Words in a title that make it no place.
const NOT_PLACES: &[&str] = &[
    "birthday", "holiday", "holidays", "trip", "trips", "vacation", "flight", "flights", "meeting", "leave", "office", "home", "travel", "weekend", "hotel", "stay", "train", "bus", "drive", "dinner", "lunch", "breakfast", "party", "wedding", "anniversary", "conference", "reminder", "busy", "off", "out", "work", "day", "days", "appointment", "visit", "call", "review", "class", "festival", "diwali", "christmas", "easter", "eid", "holi",
];

const TRAVEL: &[&str] = &["flight", "flights", "fly", "flying", "train", "trains", "bus", "buses", "drive", "driving"];

/// The town of a location: the last part that is no country, no postcode and no number ("Lalitha Mahal, Mysore" is Mysore).
pub fn town(location: &str) -> Option<String> {
    location
        .split([',', ';', '\n'])
        .map(|part| {
            // A postcode or a number beside the name is not the name: "Bangalore 560001".
            let words: Vec<&str> = part.split_whitespace().collect();
            let has_digit = |w: &&str| w.chars().any(|c| c.is_ascii_digit());
            let start = words.iter().position(|w| !has_digit(w)).unwrap_or(words.len());
            let end = words.iter().rposition(|w| !has_digit(w)).map_or(start, |e| e + 1);
            tidy(&words[start..end.max(start)].join(" "))
        })
        .rev()
        .find(|part| !part.is_empty() && !COUNTRIES.contains(&fold_text(part).as_str()))
}

/// A whole-day title that is a place: "Coorg", "Coorg (3 days)".
fn title_place(title: &str) -> Option<String> {
    let bare = title.split('(').next().unwrap_or("").trim();
    let words: Vec<&str> = bare.split_whitespace().collect();
    if words.is_empty() || words.len() > 3 {
        return None;
    }
    for w in &words {
        let first = w.chars().next()?;
        let letters = w.chars().all(|c| word_char(c) || c == '-' || c == '\'');
        if !letters || !first.is_alphabetic() || first.is_lowercase() || NOT_PLACES.contains(&fold_text(w).trim_matches(|c: char| !word_char(c)).trim_end_matches("'s")) {
            return None;
        }
    }
    Some(tidy(bare))
}

/// A title that has the trip's name and more ("बेंगलुरु यात्रा") is the trip's own event, not a place.
fn is_trip_title(title: &str, name: &str) -> bool {
    let n = crate::names::Needle::new(name);
    n.count(title) > 0 && fold_text(title.split('(').next().unwrap_or("").trim()) != fold_text(name)
}

pub fn is_travel(title: &str) -> bool {
    fold_text(title).split(|c: char| !word_char(c)).any(|w| TRAVEL.contains(&w))
}

/// How many days an event touches, clipped to the span.
fn covers(e: &Event, day: Day) -> bool {
    match (e.start, e.end) {
        (Some(s), Some(t)) => s <= day && day <= t,
        _ => false,
    }
}

/// The places of the span, in order, as many as there are (the caller draws the first few). `inside` are the events that
/// touch the span; `name` is the trip's own, which stands for days nothing better is known for.
pub fn build(name: &str, events: &[Event], inside: &[usize], from: Day, to: Day) -> Vec<Place> {
    let mut order: Vec<usize> = inside.to_vec();
    order.sort_by_key(|i| (events[*i].start, *i));
    let mut places: Vec<Place> = Vec::new();
    for day in from..=to.min(from + 400) {
        let mut today: Vec<(String, Option<usize>)> = Vec::new();
        for &i in &order {
            let e = &events[i];
            if !covers(e, day) {
                continue;
            }
            let whole = e.all_day || e.end > e.start;
            // A location is the place; a title is only when there is none, and it is no title of the trip itself.
            let found = town(&e.location).or_else(|| if whole { title_place(&e.title).filter(|t| !is_trip_title(t, name)) } else { None });
            if let Some(found) = found {
                if !today.iter().any(|(n, _)| fold_text(n) == fold_text(&found)) {
                    today.push((found, Some(i)));
                }
            }
        }
        if today.is_empty() {
            today.push((tidy(name), None));
        }
        for (place, event) in today {
            match places.last_mut() {
                Some(last) if fold_text(&last.name) == fold_text(&place) && !last.home && day <= last.to + 1 => {
                    if day > last.to {
                        last.days += 1;
                        last.to = day;
                    }
                }
                _ => places.push(Place { name: place, days: 1, from: day, to: day, home: false, event }),
            }
        }
    }
    places
}

/// Whether there is travel on both the first and the last day.
pub fn travels(events: &[Event], inside: &[usize], from: Day, to: Day) -> bool {
    let on = |day: Day| inside.iter().any(|i| covers(&events[*i], day) && is_travel(&events[*i].title));
    on(from) && on(to)
}

pub fn home(day: Day) -> Place {
    Place { name: "Home".into(), days: 1, from: day, to: day, home: true, event: None }
}
