//! A trip made of the person's own records (#1985, part 2). `find(said, records, now)` is a pure function: the records are
//! handed in and nothing is read, timed or logged here.
//!
//! What is not found is said, never filled in: no dates is `NoDates`, and a place nobody wrote is not drawn. A note or a file
//! never makes a place or a date; it only hangs on one.

mod dates;
mod names;
mod places;
mod phrase;
mod said;
mod span;
mod things;
mod words;

pub use dates::{civil, date, event_from, parse_day, say_range};
pub use names::fold_text;
pub use phrase::phrase_name;
pub use said::name_of;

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
    /// It lasts 24 hours or more. A night flight that ends the next morning does not: it touches two days and is not a span.
    pub long: bool,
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
/// At most this many things hang at one place; the rest are said with it.
pub const MOST_AT_A_PLACE: usize = 4;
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
    /// Notes and files that name this place and are not drawn (at most [`MOST_AT_A_PLACE`] are), to be said with it.
    pub more: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub name: String,
    pub kind: Kind,
    pub of: Of,
    /// Its day.
    pub day: Day,
    /// The place of the picture it hangs at (an index into `Trip::places`), and how far through that place's days it is, 0 to 1.
    /// Where that is on the way is the picture's to say (`Trip::along`): the days of a place and the days of the calendar are
    /// not the same count (Home and the first place share a day).
    pub place: usize,
    pub within: f32,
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
    /// What the picture is made of: the days of each place, in order, and for each thing its place, how far through it, and
    /// whether it is a note. The moment on the way is the picture's (`yantrik_river::trip::moment_at`).
    pub fn for_picture(&self) -> (Vec<f32>, Vec<(usize, f32, bool)>) {
        (self.places.iter().map(|p| p.days as f32).collect(), self.things.iter().map(|t| (t.place, t.within, t.kind == Kind::Note)).collect())
    }
}

#[cfg(test)]
mod tests;
