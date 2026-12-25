//! A trip made of the person's own records (#1985, part 2). `find(said, records, now)` is a pure function: the records are
//! handed in and nothing is read, timed or logged here.
//!
//! What is not found is said, never filled in: no dates is `NoDates`, and a place nobody wrote is not drawn. A note or a file
//! never makes a place or a date; it only hangs on one.

mod dates;
mod names;
mod places;
mod said;
mod span;
mod things;
mod words;

pub use dates::{civil, date, event_from, parse_day, say_range};
pub use names::fold_text;

/// Days are whole days since 1970-01-01, on the person's own calendar.
pub type Day = i64;

/// A calendar event. `start` and `end` are the first and last day it touches; `start` is `None` for an entry whose time
/// cannot be read (it is counted and said, never dropped in silence).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub title: String,
    pub location: String,
    pub start: Option<Day>,
    pub end: Option<Day>,
    pub all_day: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub name: String,
    /// When it changed (any steady unit): the newer is kept first when there are too many to draw.
    pub changed: i64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Records<'a> {
    pub events: &'a [Event],
    pub notes: &'a [Note],
    pub files: &'a [File],
}

/// At most this many places are drawn (Home at both ends included); more are counted.
pub const MOST_PLACES: usize = 7;
/// At most this many things are drawn; more are counted.
pub const MOST_THINGS: usize = 12;
/// The nearest past trip is taken only if it ended no longer ago than this.
pub const PAST_DAYS: Day = 60;
/// Events that name it and are no more than this many days apart are one trip.
pub const GAP_DAYS: Day = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Note,
    File,
}

/// Which of the handed-in records a thing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Note(usize),
    File(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub days: u32,
    pub from: Day,
    pub to: Day,
    /// The end of the trip at home, drawn only when there is travel.
    pub home: bool,
    /// The event it came from, to open the Calendar.
    pub event: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub name: String,
    pub kind: Kind,
    pub of: Of,
    /// Its day, and its moment on the way: 0 to 1.
    pub day: Day,
    pub moment: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trip {
    pub name: String,
    pub from: Day,
    pub to: Day,
    pub places: Vec<Place>,
    /// Places found beyond the ones drawn.
    pub more_places: usize,
    pub things: Vec<Thing>,
    /// Things found beyond the ones drawn.
    pub more_things: usize,
    pub unread: usize,
    pub sentence: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Without {
    pub name: String,
    pub notes: Vec<Thing>,
    pub files: Vec<Thing>,
    pub unread: usize,
    /// "I found no dates for Bangalore. Two notes name it."
    pub line: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// What was said names no trip.
    NotATrip,
    /// A trip with no event naming it in time: what was found with it.
    NoDates(Without),
    Trip(Trip),
}

/// Whether what was said names a trip at all: asked first, so that nothing is read for a sentence that names none.
pub fn names_a_trip(said: &str) -> bool {
    said::name_of(said).is_some()
}

pub fn find(said: &str, records: &Records, now: Day) -> Found {
    let Some(name) = said::name_of(said) else { return Found::NotATrip };
    span::find(&name, records, now)
}

impl Trip {
    /// What the picture is made of: days for each place, in order, and for each thing its moment and whether it is a note.
    pub fn for_picture(&self) -> (Vec<f32>, Vec<(f32, bool)>) {
        (self.places.iter().map(|p| p.days as f32).collect(), self.things.iter().map(|t| (t.moment, t.kind == Kind::Note)).collect())
    }
}

#[cfg(test)]
mod tests;
