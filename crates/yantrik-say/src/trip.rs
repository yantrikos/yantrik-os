//! A trip said from anywhere (#1985): "I'm planning the Bangalore trip" typed in the Ask field or the launcher, or said with
//! the held key, opens Resident at that trip, with no mind, no model and no network.
//!
//! **Silence before a wrong act.** It is this lane's only when all of these hold, and the mind's, whole, when any does not:
//! the words are the person's own typed words or a sure held-key utterance (the lane's origins decide, in `lane::read_for`:
//! a mind, a program, a card or the queue cannot open a trip); Resident is on and the day may be shown (`World::resident_on`:
//! switched on, not Private, not locked); the sentence is **only** a trip said ([`yantrik_trip::phrase_name`]: "send the
//! Bangalore trip to Ravi" is a message); and an event of the calendar names it (the same `yantrik_trip::find` the trip is
//! made with finds a trip in the events alone). Nothing is read for a sentence that is not about a trip.
//!
//! What is said back is the trip's name and nothing else: "Here is Bangalore." The words themselves go on the Resident's pipe
//! (never a command line, a file or a log).

use crate::World;

/// A trip named in the person's own words and in their calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    /// The name as the trip is called ("Bangalore").
    pub name: String,
    /// What the line in the panel says.
    pub line: String,
}

/// What the line says for a trip called `name`.
pub fn line_for(name: &str) -> String {
    format!("Here is {name}.")
}

/// The trip `said` names, or `None` when this is not the lane's (the mind has the sentence, as it always did).
pub fn read(said: &str, world: &dyn World) -> Option<Phrase> {
    // Quoted words are somebody's words, and a note's or a message's: not an order.
    if said.contains(['"', '\u{201c}', '\u{201d}']) {
        return None;
    }
    // Asked in this order so that nothing is read, and nothing is slow, for any other sentence.
    yantrik_trip::phrase_name(said)?;
    if !world.resident_on() {
        return None;
    }
    let events = world.trip_events()?;
    let now = world.now().date();
    let day = yantrik_trip::date(i64::from(chrono::Datelike::year(&now)), i64::from(chrono::Datelike::month(&now)), i64::from(chrono::Datelike::day(&now)));
    // An event names it: a trip found in the calendar alone. A note or a file never makes a trip.
    match yantrik_trip::find(said, &yantrik_trip::Records { events: &events, notes: &[], files: &[] }, day) {
        yantrik_trip::Found::Trip(t) => Some(Phrase { line: line_for(&t.name), name: t.name }),
        yantrik_trip::Found::NoDates(_) | yantrik_trip::Found::NotATrip => None,
    }
}
