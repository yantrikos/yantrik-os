//! The places of a trip, in order, from the events inside its span.

use crate::names::{fold_text, same_place, tidy, word_char};
use crate::{Day, Event, Place};

const COUNTRIES: &[&str] = &[
    "india", "usa", "u.s.a.", "us", "u.s.", "united states", "united states of america", "uk", "u.k.", "united kingdom", "england", "scotland", "wales", "ireland", "france", "germany", "spain", "italy", "portugal", "netherlands", "belgium", "switzerland", "austria", "greece", "turkey", "japan", "china", "thailand", "vietnam", "indonesia", "singapore", "malaysia", "nepal", "bhutan", "sri lanka", "bangladesh", "pakistan", "uae", "united arab emirates", "australia", "new zealand", "canada", "mexico", "brazil", "argentina", "peru", "chile", "south africa", "kenya", "egypt", "morocco", "norway", "sweden", "denmark", "finland", "iceland", "poland", "czechia", "czech republic", "hungary", "croatia", "russia", "south korea", "maldives", "philippines", "cambodia",
];

/// Words in a title that make it no place.
const NOT_PLACES: &[&str] = &[
    "online", "birthday", "holiday", "holidays", "trip", "trips", "vacation", "flight", "flights", "meeting", "leave", "office", "home", "travel", "weekend", "hotel", "stay", "train", "bus", "drive", "dinner", "lunch", "breakfast", "party", "wedding", "anniversary", "conference", "reminder", "busy", "off", "out", "work", "day", "days", "appointment", "visit", "call", "review", "class", "festival", "diwali", "christmas", "easter", "eid", "holi",
];

const TRAVEL: &[&str] = &["flight", "flights", "fly", "flying", "train", "trains", "bus", "buses", "drive", "driving"];

/// Words that make a location with no comma no place anybody travels to: where a call is held, or a room.
const NOT_ADDRESSES: &[&str] = &["zoom", "meet", "teams", "webex", "phone", "call", "online", "office", "home", "room", "tbd", "skype", "hangout", "hangouts", "virtual", "remote", "video"];

/// What a part of a location may be and still be no place: where a call is held. (Not "office", "home" or "room": those are in a town.)
const NOT_THERE: &[&str] = &["zoom", "meet", "teams", "webex", "phone", "call", "online", "tbd", "skype", "hangout", "hangouts", "virtual", "remote", "video"];

/// States and provinces of India, the United States (without New York, which is a city too), Canada, Australia, the United
/// Kingdom and Germany: the part of an address that comes after the town and says nothing of where to go.
const STATES: &[&str] = &[
    "andhra pradesh", "arunachal pradesh", "assam", "bihar", "chhattisgarh", "gujarat", "haryana", "himachal pradesh", "jharkhand", "karnataka", "kerala", "madhya pradesh", "maharashtra", "manipur", "meghalaya", "mizoram", "nagaland", "odisha", "orissa", "punjab", "rajasthan", "sikkim", "tamil nadu", "telangana", "tripura", "uttar pradesh", "uttarakhand", "west bengal", "ladakh", "jammu and kashmir",
    "alabama", "alaska", "arizona", "arkansas", "california", "colorado", "connecticut", "delaware", "florida", "hawaii", "idaho", "illinois", "indiana", "iowa", "kansas", "kentucky", "louisiana", "maine", "maryland", "massachusetts", "michigan", "minnesota", "mississippi", "missouri", "montana", "nebraska", "nevada", "new hampshire", "new jersey", "new mexico", "north carolina", "north dakota", "ohio", "oklahoma", "oregon", "pennsylvania", "rhode island", "south carolina", "south dakota", "tennessee", "texas", "utah", "vermont", "virginia", "washington", "west virginia", "wisconsin", "wyoming",
    "alberta", "british columbia", "manitoba", "new brunswick", "newfoundland and labrador", "nova scotia", "ontario", "prince edward island", "quebec", "saskatchewan",
    "new south wales", "queensland", "south australia", "tasmania", "victoria", "western australia", "northern territory",
    "baden-wurttemberg", "bavaria", "bayern", "brandenburg", "hesse", "hessen", "lower saxony", "mecklenburg-vorpommern", "north rhine-westphalia", "rhineland-palatinate", "saarland", "saxony", "saxony-anhalt", "schleswig-holstein", "thuringia", "northern ireland",
];

fn is_link(location: &str) -> bool {
    // A link has a dot or a slash in it: most locations have neither, and are not looked at twice.
    if !location.contains(['/', '.', ':']) {
        return false;
    }
    let low = location.trim().to_lowercase();
    low.contains("://") || low.starts_with("www.") || (low.contains('/') && !low.contains(char::is_whitespace)) || low.contains(".zoom.") || low.contains("meet.google") || low.contains("teams.microsoft")
}

/// A part that ends a location and is not where it is: a country, a state or province, or a code of two or three capitals.
fn is_tail(part: &str) -> bool {
    let low = fold_text(part);
    let code = (2..=3).contains(&part.chars().count()) && part.chars().all(|c| c.is_alphabetic() && c.is_uppercase());
    code || low == "d.c." || COUNTRIES.contains(&low.as_str()) || STATES.contains(&low.as_str())
}

/// The town of a location: the part before a country, a state or province and a code, with no number in it ("Mysore Palace,
/// Mysore, Karnataka, India" is Mysore, "Sydney NSW" is Sydney). A link is no place, and neither is a location with no comma
/// that has a word of a call or a room in it (Zoom, Meet, Teams, Webex, Phone, Call, Online, Office, Home, Room, TBD).
pub fn town(location: &str) -> Option<String> {
    if is_link(location) {
        return None;
    }
    let commas = location.contains([',', ';', '\n']);
    if !commas && fold_text(location).split(|c: char| !word_char(c)).any(|w| NOT_ADDRESSES.contains(&w)) {
        return None;
    }
    let mut parts: Vec<String> = location
        .split([',', ';', '\n'])
        .map(|part| tidy(&part.split_whitespace().filter(|w| !w.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ")))
        .filter(|part| !part.is_empty())
        .collect();
    while parts.len() > 1 && parts.last().is_some_and(|p| is_tail(p)) {
        let tail = parts.pop().unwrap_or_default();
        // "Smithsonian, Washington, DC": what stands before DC is the city, though Washington is a state too.
        if matches!(fold_text(&tail).as_str(), "dc" | "d.c.") {
            break;
        }
    }
    let last = parts.pop()?;
    // "Sydney NSW": a code at the end of what is left.
    let words: Vec<&str> = last.split_whitespace().collect();
    let town = match words.split_last() {
        Some((code, rest)) if !rest.is_empty() && (2..=3).contains(&code.chars().count()) && code.chars().all(|c| c.is_alphabetic() && c.is_uppercase()) => rest.join(" "),
        _ => last.clone(),
    };
    Some(town).filter(|t| !t.is_empty() && !NOT_THERE.contains(&fold_text(t).as_str()))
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
pub fn is_trip_title(title: &str, name: &str) -> bool {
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

/// Whether a whole-day title is a place and not a day's name: a town of the list (`yantrik-towns`), or something else of the
/// person's names it too (`named_too`: a note, a file, a location, or the trip's own title). "Good Friday" and "Rent Due" are not.
fn is_place(title: &str, named_too: &mut dyn FnMut(&str) -> bool) -> bool {
    yantrik_towns::is_town(title) || named_too(title)
}

/// The places of the span, in order, as many as there are (the caller draws the first few). `inside` are the events that
/// touch the span; `name` is the trip's own, which stands for days nothing better is known for, and `key` what is looked for
/// in titles ("New York" for "New York City"). `named_too(place, event)` says whether something else names a whole-day title.
pub fn build(name: &str, key: &str, events: &[Event], inside: &[usize], from: Day, to: Day, named_too: &mut dyn FnMut(&str, usize) -> bool) -> Vec<Place> {
    let mut order: Vec<usize> = inside.to_vec();
    order.sort_by_key(|i| (events[*i].start, *i));
    let mut places: Vec<Place> = Vec::new();
    // What each event says of where it is, found once: not for each of its days.
    let towns: std::collections::HashMap<usize, Option<String>> = order.iter().map(|&i| (i, town(&events[i].location))).collect();
    for day in from..=to.min(from + 400) {
        let mut today: Vec<(String, Option<usize>)> = Vec::new();
        for &i in &order {
            let e = &events[i];
            if !covers(e, day) {
                continue;
            }
            let whole = e.all_day || e.long;
            // A location is the place; a title is only when there is none, it is no title of the trip itself, and it is a town
            // or something else of the person's names it.
            let found = towns[&i].clone().or_else(|| {
                if whole { title_place(&e.title).filter(|t| !is_trip_title(t, key) && is_place(t, &mut |p| named_too(p, i))) } else { None }
            });
            if let Some(found) = found {
                if !today.iter().any(|(n, _)| same_place(n, &found)) {
                    today.push((found, Some(i)));
                }
            }
        }
        if today.is_empty() {
            today.push((tidy(name), None));
        }
        for (place, event) in today {
            match places.last_mut() {
                Some(last) if same_place(&last.name, &place) && !last.home && day <= last.to + 1 => {
                    // The spelling is the person's own event's, not the name that stood for a day nothing named.
                    if last.event.is_none() && event.is_some() {
                        last.name = place;
                        last.event = event;
                    }
                    if day > last.to {
                        last.days += 1;
                        last.to = day;
                    }
                }
                _ => places.push(Place { name: place, days: 1, from: day, to: day, home: false, event, more: 0 }),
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
    Place { name: "Home".into(), days: 1, from: day, to: day, home: true, event: None, more: 0 }
}
