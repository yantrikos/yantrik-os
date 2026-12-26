//! A trip on the pipe (#1985): what the shell writes when the person typed what they are planning, and what the app holds.
//!
//! Numbers and short words only: a place is its name, its days and its dates in words; a thing is its name, its kind
//! (`note` or `file`), its moment on the way and a number the shell handed out. Never a path, never the text of a note.

use serde::{Deserialize, Serialize};
use yantrik_river::record::{tidy, MAX_LINE_CHARS};
use yantrik_trip::{say_range, Kind, Thing, Trip};

use crate::host::Opening;
use crate::wire::Line;
use crate::VERSION;

/// At most this many places and things travel in a line.
pub const MOST_PLACES: usize = yantrik_trip::MOST_PLACES;
pub const MOST_THINGS: usize = yantrik_trip::MOST_THINGS;
/// How many days a place may have.
pub const MOST_DAYS: u32 = 14;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaceLine {
    pub name: String,
    pub days: u32,
    /// "9 to 13 Jan".
    pub dates: String,
    #[serde(default, skip_serializing_if = "is_no")]
    pub home: bool,
    pub open: u32,
    /// Notes and files found for this place that are not drawn: said with it ("and 3 more").
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ThingLine {
    pub name: String,
    /// `note` or `file`.
    pub kind: String,
    pub moment: f32,
    pub open: u32,
}

fn is_no(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A trip as the app holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct TripShown {
    /// The look it answers.
    pub look: u64,
    pub seq: u64,
    pub name: String,
    pub sentence: String,
    pub places: Vec<PlaceLine>,
    pub things: Vec<ThingLine>,
    pub more_places: usize,
    pub more_things: usize,
}

/// What was found instead of a trip: a sentence and the notes and files that name it, to open.
#[derive(Clone, Debug, PartialEq)]
pub struct NothingShown {
    /// The look it answers.
    pub look: u64,
    pub seq: u64,
    pub line: String,
    pub things: Vec<ThingLine>,
}

impl TripShown {
    /// What the picture is made of: days for each place, and for each thing its moment and whether it is a note.
    pub fn for_picture(&self) -> (Vec<f32>, Vec<(f32, bool)>) {
        (self.places.iter().map(|p| p.days as f32).collect(), self.things.iter().map(|t| (t.moment, t.kind == "note")).collect())
    }
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Note => "note",
        Kind::File => "file",
    }
}

fn thing_line(t: &Thing, moment: f32, open: u32) -> ThingLine {
    ThingLine { name: tidy(&t.name, MAX_LINE_CHARS), kind: kind_word(t.kind).into(), moment: if moment.is_finite() { moment.clamp(0.0, 1.0) } else { 0.0 }, open }
}

fn opening_of(t: &Thing, path_of: &dyn Fn(yantrik_trip::Of) -> Option<std::path::PathBuf>) -> Option<Opening> {
    match t.of {
        yantrik_trip::Of::Note(_) => Some(Opening::Note),
        yantrik_trip::Of::File(_) => path_of(t.of).map(Opening::File),
    }
}

/// The line for a trip, and what each number in it opens. Numbers go first to the places (the Calendar), then to the things.
/// A thing's moment on the way is the picture's own (`yantrik_river::moment_at`): over the place it hangs at.
pub fn trip_line(look: u64, seq: u64, trip: &Trip, path_of: &dyn Fn(yantrik_trip::Of) -> Option<std::path::PathBuf>) -> (String, Vec<Opening>) {
    let days: Vec<f32> = trip.places.iter().take(MOST_PLACES).map(|p| p.days.clamp(1, MOST_DAYS) as f32).collect();
    let mut opens: Vec<Opening> = Vec::new();
    let places: Vec<PlaceLine> = trip
        .places
        .iter()
        .take(MOST_PLACES)
        .map(|p| {
            opens.push(Opening::Calendar);
            PlaceLine { name: tidy(&p.name, MAX_LINE_CHARS), days: p.days.clamp(1, MOST_DAYS), dates: say_range(p.from, p.to), home: p.home, open: opens.len() as u32 - 1, more: p.more.min(u32::MAX as usize) as u32 }
        })
        .collect();
    let mut things: Vec<ThingLine> = Vec::new();
    for t in trip.things.iter().take(MOST_THINGS) {
        // A file whose path cannot be given is not offered: nothing could open it.
        if let Some(o) = opening_of(t, path_of) {
            opens.push(o);
            things.push(thing_line(t, yantrik_river::moment_at(&days, t.place, t.within), opens.len() as u32 - 1));
        }
    }
    let line = Line {
        v: VERSION,
        say: "trip".into(),
        look: Some(look),
        seq: Some(seq),
        name: Some(tidy(&trip.name, MAX_LINE_CHARS)),
        sentence: Some(tidy(&trip.sentence, MAX_LINE_CHARS * 2)),
        places: Some(places),
        things: Some(things),
        more_places: Some(trip.more_places),
        more_things: Some(trip.more_things),
        ..Line::default()
    };
    (encode(&line), opens)
}

/// The line for what was found instead of a trip: a sentence, and the notes and files found to open.
pub fn nothing_line(look: u64, seq: u64, said: &str, found: &[Thing], path_of: &dyn Fn(yantrik_trip::Of) -> Option<std::path::PathBuf>) -> (String, Vec<Opening>) {
    let mut opens: Vec<Opening> = Vec::new();
    let mut things: Vec<ThingLine> = Vec::new();
    for t in found.iter().take(MOST_THINGS) {
        if let Some(o) = opening_of(t, path_of) {
            opens.push(o);
            things.push(thing_line(t, 0.0, opens.len() as u32 - 1));
        }
    }
    let line = Line { v: VERSION, say: "nothing".into(), look: Some(look), seq: Some(seq), line: Some(tidy(said, MAX_LINE_CHARS * 2)), things: Some(things), ..Line::default() };
    (encode(&line), opens)
}

fn encode(line: &Line) -> String {
    serde_json::to_string(line).expect("a line is plain data")
}

/// The app's side: a trip in shape, or why not.
pub(crate) fn read_trip(line: Line) -> Result<TripShown, crate::reader::Dropped> {
    use crate::reader::Dropped::{Shape, TooManyKnots};
    let (Some(look), Some(seq), Some(name), Some(sentence), Some(places), Some(things)) = (line.look, line.seq, line.name, line.sentence, line.places, line.things) else { return Err(Shape) };
    if places.len() > MOST_PLACES || things.len() > MOST_THINGS {
        return Err(TooManyKnots);
    }
    if places.is_empty() || name.trim().is_empty() || places.iter().any(|p| p.days == 0 || p.days > MOST_DAYS || p.name.trim().is_empty()) {
        return Err(Shape);
    }
    let things = clean_things(things)?;
    let places = places.into_iter().map(|p| PlaceLine { name: tidy(&p.name, MAX_LINE_CHARS), dates: tidy(&p.dates, MAX_LINE_CHARS), ..p }).collect();
    Ok(TripShown { look, seq, name: tidy(&name, MAX_LINE_CHARS), sentence: tidy(&sentence, MAX_LINE_CHARS * 2), places, things, more_places: line.more_places.unwrap_or(0), more_things: line.more_things.unwrap_or(0) })
}

pub(crate) fn read_nothing(line: Line) -> Result<NothingShown, crate::reader::Dropped> {
    use crate::reader::Dropped::{Shape, TooManyKnots};
    let (Some(look), Some(seq), Some(said)) = (line.look, line.seq, line.line) else { return Err(Shape) };
    let things = line.things.unwrap_or_default();
    if things.len() > MOST_THINGS {
        return Err(TooManyKnots);
    }
    if said.trim().is_empty() || line.name.is_some() || line.places.is_some() {
        return Err(Shape);
    }
    Ok(NothingShown { look, seq, line: tidy(&said, MAX_LINE_CHARS * 2), things: clean_things(things)? })
}

fn clean_things(things: Vec<ThingLine>) -> Result<Vec<ThingLine>, crate::reader::Dropped> {
    if things.iter().any(|t| !matches!(t.kind.as_str(), "note" | "file") || !t.moment.is_finite() || !(0.0..=1.0).contains(&t.moment)) {
        return Err(crate::reader::Dropped::Shape);
    }
    Ok(things.into_iter().map(|t| ThingLine { name: tidy(&t.name, MAX_LINE_CHARS), ..t }).collect())
}

/// What the shell could not read or look through for a look: said with what was found, never left out in silence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub calendar_unread: bool,
    pub notes_unread: bool,
    /// There were more files than are looked through.
    pub files_cut: bool,
    /// The walk over the folders was stopped after its time ([`crate::files::WALK_SECONDS`]).
    pub files_slow: bool,
}

/// `found`, with a sentence for each source that was not whole.
pub fn with_sources(found: yantrik_trip::Found, s: &Sources) -> yantrik_trip::Found {
    let mut said: Vec<&str> = Vec::new();
    if s.calendar_unread {
        said.push("The calendar could not be read.");
    }
    if s.notes_unread {
        said.push("Your notes could not all be read.");
    }
    if s.files_cut {
        said.push("Only the first 5,000 files were looked through.");
    }
    if s.files_slow {
        said.push("Looking through the files took too long, so only some of them were looked through.");
    }
    let add = |text: &mut String| {
        for w in &said {
            text.push(' ');
            text.push_str(w);
        }
    };
    match found {
        yantrik_trip::Found::Trip(mut t) => {
            add(&mut t.sentence);
            yantrik_trip::Found::Trip(t)
        }
        yantrik_trip::Found::NoDates(mut w) => {
            add(&mut w.line);
            yantrik_trip::Found::NoDates(w)
        }
        other => other,
    }
}
