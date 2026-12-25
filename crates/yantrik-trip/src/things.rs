//! The notes and files that name a trip, and the moment each has on the way.

use crate::dates::named_days;
use crate::names::{has_trip_word, tidy, Needle, Text};
use crate::{Day, Event, File, Kind, Note, Of, Place, Thing, MOST_THINGS};

/// A note or file that names the trip: how strongly, and its name as it is shown.
pub struct Hit {
    pub of: Of,
    pub kind: Kind,
    pub score: u8,
    pub changed: i64,
    pub name: String,
    pub title: String,
    pub text: String,
}

/// What a file is called without its extension and its underscores.
fn file_title(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((s, ext)) if !s.is_empty() && ext.chars().count() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => s,
        _ => name,
    };
    tidy(&stem.replace('_', " "))
}

/// A needle for each of `names`, with a word for the ones that are also words.
fn needles(names: &[&str]) -> Vec<Needle> {
    names.iter().map(|n| Needle::new(n)).collect()
}

fn names_in(ns: &[Needle], text: &Text, travel: bool) -> usize {
    ns.iter().filter(|n| !n.ambiguous() || travel).map(|n| n.count_in(text)).sum()
}

/// The notes and files that name the trip or one of its places: a note whose title does so, or whose text does so at
/// least twice; a file whose name does. In the order they were handed in.
pub fn hits(trip: &str, places: &[&str], notes: &[Note], files: &[File]) -> Vec<Hit> {
    let mut all = vec![trip];
    all.extend(places.iter().copied().filter(|p| *p != trip));
    let ns = needles(&all);
    let mut out = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let travel = ns.iter().any(|x| x.ambiguous()) && (has_trip_word(&n.title) || has_trip_word(&n.text));
        let title = names_in(&ns, &Text::new(&n.title), travel);
        let score = if title > 0 { 2 } else if names_in(&ns, &Text::new(&n.text), travel) >= 2 { 1 } else { 0 };
        if score > 0 {
            out.push(Hit { of: Of::Note(i), kind: Kind::Note, score, changed: 0, name: tidy(&n.title), title: n.title.clone(), text: n.text.clone() });
        }
    }
    for (i, f) in files.iter().enumerate() {
        let title = file_title(&f.name);
        if names_in(&ns, &Text::new(&f.name), has_trip_word(&f.name)) > 0 {
            out.push(Hit { of: Of::File(i), kind: Kind::File, score: 2, changed: f.changed, name: title.clone(), title, text: String::new() });
        }
    }
    out
}

/// The day a hit hangs on: the event or date it names, else the place it names (not the trip's own name), else the first day.
fn day_of(h: &Hit, trip: &str, events: &[Event], inside: &[usize], places: &[Place], from: Day, to: Day) -> Day {
    let trip_needle = Needle::new(trip);
    let text = format!("{}\n{}", h.title, h.text);
    for &i in inside {
        let e = &events[i];
        let (Some(start), true) = (e.start, e.title.chars().count() >= 4) else { continue };
        if trip_needle.count(&e.title) == 0 && Needle::new(&e.title).count(&text) > 0 {
            return start.clamp(from, to);
        }
    }
    if let Some(day) = named_days(&text, from, to).into_iter().min() {
        return day;
    }
    for p in places.iter().filter(|p| !p.home && p.name != trip) {
        if Needle::new(&p.name).count(&h.title) > 0 || Needle::new(&p.name).count(&text) > 0 {
            return p.from;
        }
    }
    from
}

/// The things to draw (at most [`MOST_THINGS`], the strongest first, the newer files before the older), and how many more
/// there were; in the order of their moments.
pub fn place_them(
    trip: &str,
    found: Vec<Hit>,
    events: &[Event],
    inside: &[usize],
    places: &[Place],
    from: Day,
    to: Day,
) -> (Vec<Thing>, usize, Vec<Day>) {
    let span = (to - from).max(1) as f32;
    let mut ranked: Vec<(Hit, Day)> = found.into_iter().map(|h| h.clone_day(|h| day_of(h, trip, events, inside, places, from, to))).collect();
    let all_days: Vec<Day> = ranked.iter().map(|(_, d)| *d).collect();
    ranked.sort_by(|a, b| b.0.score.cmp(&a.0.score).then(b.0.changed.cmp(&a.0.changed)).then(a.0.kind_order().cmp(&b.0.kind_order())).then(a.0.index().cmp(&b.0.index())));
    let more = ranked.len().saturating_sub(MOST_THINGS);
    ranked.truncate(MOST_THINGS);
    ranked.sort_by_key(|(h, d)| (*d, h.kind_order(), h.index()));
    let things = ranked.into_iter().map(|(h, day)| Thing { name: h.name, kind: h.kind, of: h.of, day, moment: ((day - from) as f32 / span).clamp(0.0, 1.0) }).collect();
    (things, more, all_days)
}

impl Hit {
    fn clone_day(self, f: impl Fn(&Hit) -> Day) -> (Hit, Day) {
        let day = f(&self);
        (self, day)
    }
    fn kind_order(&self) -> u8 {
        u8::from(self.kind == Kind::File)
    }
    fn index(&self) -> usize {
        match self.of {
            Of::Note(i) | Of::File(i) => i,
        }
    }
}
