//! The notes and files that name a trip, and the moment each has on the way.

use crate::dates::named_days;
use crate::names::{fold_text, has_trip_word, needles_for, same_place, tidy, Needle, Text};
use crate::{Day, Event, File, Kind, Note, Of, Place, Thing, MOST_AT_A_PLACE, MOST_THINGS};

/// A note or file that names the trip: how strongly, and its name as it is shown.
pub struct Hit {
    pub of: Of,
    pub kind: Kind,
    pub score: u8,
    pub changed: i64,
    pub name: String,
    pub title: String,
    pub text: String,
    /// The text, prepared once: every look at it after the first costs only the look.
    pub body: Text,
}

/// What a file is called without its extension and its underscores.
fn file_title(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((s, ext)) if !s.is_empty() && ext.chars().count() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => s,
        _ => name,
    };
    tidy(&stem.replace('_', " "))
}

fn names_in(ns: &[Needle], text: &Text, travel: bool) -> usize {
    ns.iter().filter(|n| !n.ambiguous() || travel).map(|n| n.count_in(text)).sum()
}

/// The notes and files that name the trip or one of its places: a note whose title does so, or whose text does so at
/// least twice; a file whose name does. In the order they were handed in.
pub fn hits(trip: &str, places: &[&str], notes: &[Note], files: &[File]) -> Vec<Hit> {
    let mut all = vec![trip];
    all.extend(places.iter().copied().filter(|p| !same_place(p, trip)));
    let ns: Vec<Needle> = all.iter().flat_map(|p| needles_for(p, true)).collect();
    let mut out = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let travel = ns.iter().any(|x| x.ambiguous()) && (has_trip_word(&n.title) || has_trip_word(&n.text));
        let body = Text::new(&n.text);
        let title = names_in(&ns, &Text::new(&n.title), travel);
        let score = if title > 0 { 2 } else if names_in(&ns, &body, travel) >= 2 { 1 } else { 0 };
        if score > 0 {
            out.push(Hit { of: Of::Note(i), kind: Kind::Note, score, changed: 0, name: tidy(&n.title), title: n.title.clone(), text: n.text.clone(), body });
        }
    }
    for (i, f) in files.iter().enumerate() {
        let title = file_title(&f.name);
        if names_in(&ns, &Text::new(&f.name), has_trip_word(&f.name)) > 0 {
            out.push(Hit { of: Of::File(i), kind: Kind::File, score: 2, changed: f.changed, name: title.clone(), title, text: String::new(), body: Text::new("") });
        }
    }
    out
}

/// Whether a hit names `place`: its title does, or its text does. The hit is found already (its text names the trip and its places twice in
/// all), so one mention of this place is enough for it to count here. A place that is also a word
/// (Nice) is named only in a piece about travel.
pub fn names_place(h: &Hit, place: &str) -> bool {
    // By every spelling the place has: "New York City" is "New York food", "Bangalore" is "Bengaluru guide".
    let travel = has_trip_word(&h.title) || has_trip_word(&h.text);
    let mut seen = 0;
    for n in needles_for(place, true) {
        if n.ambiguous() && !travel {
            continue;
        }
        if n.count(&h.title) > 0 {
            return true;
        }
        seen += n.count_in(&h.body);
    }
    seen >= 1
}

/// Where a hit hangs, in the picture: the stop of `places` and the day. The event or date it names; else the place it names
/// (not the trip's own name); else the place that has the trip's name, when there is one; else the first place.
fn hang(h: &Hit, trip: &str, key: &str, titles: &Titles, places: &[Place], from: Day, to: Day) -> (usize, Day) {
    let text = format!("{}\n{}", h.title, h.text);
    // The stop that has a day: the one the event it names came from, else the first that is no Home.
    let stop_on = |day: Day, event: Option<usize>| -> usize {
        let covers = |p: &Place| p.from <= day && day <= p.to;
        event
            .and_then(|e| places.iter().position(|p| !p.home && p.event == Some(e) && covers(p)))
            .or_else(|| places.iter().position(|p| !p.home && covers(p)))
            .or_else(|| places.iter().position(|p| !p.home))
            .unwrap_or(0)
    };
    if let Some((i, start)) = titles.named_in(h) {
        let day = start.clamp(from, to);
        return (stop_on(day, Some(i)), day);
    }
    if let Some(day) = named_days(&text, from, to).into_iter().min() {
        return (stop_on(day, None), day);
    }
    let same = |p: &Place, name: &str| same_place(&p.name, name);
    for (k, p) in places.iter().enumerate().filter(|(_, p)| !p.home && !same(p, trip) && !same(p, key)) {
        if names_place(h, &p.name) {
            return (k, p.from);
        }
    }
    if let Some((k, p)) = places.iter().enumerate().find(|(_, p)| !p.home && (same(p, trip) || same(p, key))) {
        return (k, p.from);
    }
    (stop_on(from, None), from)
}

/// The titles of the events of the span that a paper may name, prepared once, so that a paper is looked at in the time its own
/// length takes and not once for each event.
pub struct Titles {
    /// The event, its first day, its title, and the words of the title folded: a paper without all of them does not name it.
    list: Vec<(usize, Day, Needle, Vec<u64>)>,
}

/// A paper is compared with at most this many events whose first word it has but whose title it does not have whole.
const MOST_TRIED: usize = 3;

impl Titles {
    pub fn new(key: &str, events: &[Event], inside: &[usize]) -> Titles {
        let trip_needle = Needle::new(key);
        let list = inside
            .iter()
            .filter_map(|&i| {
                let e = &events[i];
                let start = e.start?;
                let words: Vec<u64> = fold_text(&e.title).split(|c: char| !crate::names::word_char(c)).filter(|w| !w.is_empty()).map(crate::names::word_number).collect();
                (!words.is_empty() && e.title.chars().count() >= 4 && trip_needle.count(&e.title) == 0).then(|| (i, start, Needle::new(&e.title), words))
            })
            .collect();
        Titles { list }
    }

    /// The first event, in the order of the span, whose title the text has whole.
    fn named_in(&self, h: &Hit) -> Option<(usize, Day)> {
        let title = Text::new(&h.title);
        let words = h.body.words().with(&title.words());
        let mut tried = 0;
        for (i, start, needle, parts) in &self.list {
            if !parts.iter().all(|w| words.may_have(*w)) {
                continue;
            }
            if needle.count_in(&h.body) > 0 || needle.count_in(&title) > 0 {
                return Some((*i, *start));
            }
            tried += 1;
            if tried >= MOST_TRIED {
                break;
            }
        }
        None
    }
}

/// How far through its days a place a day is, 0 to 1 (the middle of a place of one day).
fn within(p: &Place, day: Day) -> f32 {
    if p.to > p.from { ((day - p.from) as f32 / (p.to - p.from) as f32).clamp(0.0, 1.0) } else { 0.5 }
}

/// The things to draw: the strongest first, the newer files before the older, at most [`MOST_THINGS`] in all and
/// [`MOST_AT_A_PLACE`] at one place; in the order they hang. How many more were found is said, in all and with each place.
pub fn place_them(trip: &str, key: &str, found: Vec<Hit>, events: &[Event], inside: &[usize], places: &mut [Place], from: Day, to: Day) -> (Vec<Thing>, usize) {
    let titles = Titles::new(key, events, inside);
    let mut ranked: Vec<(Hit, usize, Day)> = found
        .into_iter()
        .map(|h| {
            let (stop, day) = hang(&h, trip, key, &titles, places, from, to);
            (h, stop, day)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.score.cmp(&a.0.score).then(b.0.changed.cmp(&a.0.changed)).then(a.0.kind_order().cmp(&b.0.kind_order())).then(a.0.index().cmp(&b.0.index())));
    let mut at_place = vec![0usize; places.len()];
    let mut drawn: Vec<(Hit, usize, Day)> = Vec::new();
    let mut more = 0;
    for (h, stop, day) in ranked {
        if drawn.len() < MOST_THINGS && at_place[stop] < MOST_AT_A_PLACE {
            at_place[stop] += 1;
            drawn.push((h, stop, day));
        } else {
            places[stop].more += 1;
            more += 1;
        }
    }
    drawn.sort_by_key(|(h, stop, day)| (*stop, *day, h.kind_order(), h.index()));
    let things = drawn.into_iter().map(|(h, stop, day)| Thing { name: h.name, kind: h.kind, of: h.of, day, place: stop, within: within(&places[stop], day) }).collect();
    (things, more)
}

impl Hit {
    fn kind_order(&self) -> u8 {
        u8::from(self.kind == Kind::File)
    }
    fn index(&self) -> usize {
        match self.of {
            Of::Note(i) | Of::File(i) => i,
        }
    }
}
