//! The line itself: one JSON object, no newline in it.

use serde::{Deserialize, Serialize};
use yantrik_river::Kind;

#[derive(Serialize, Deserialize, Default)]
pub(crate) struct Line {
    pub v: u32,
    pub say: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knots: Option<Vec<KnotLine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Reduce motion, as the shell has it: the app reads no file of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calm: Option<bool>,
    // A trip, or what was found instead of one (#1985). Only the person's names, numbers and short words: no path, no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<crate::trip::PlaceLine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub things: Option<Vec<crate::trip::ThingLine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_places: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_things: Option<usize>,
    /// What was found instead of a trip, said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// What the person typed (app to shell).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The number of a look: the app numbers each look it asks for and the shell says it again with everything it answers,
    /// so that an answer for a look the person has left is never taken for the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<u64>,
}

impl Line {
    /// A line that says only what it is: nothing of a day, a trip or a word rides on it.
    pub(crate) fn is_bare(&self) -> bool {
        self.look.is_none() && self.is_bare_but_look()
    }

    /// A line that says only what it is and, maybe, the number of the look it is about.
    pub(crate) fn is_bare_but_look(&self) -> bool {
        self.is_bare_but_look_and_text() && self.text.is_none()
    }

    /// A line that says only what it is and, maybe, the number of a look and words.
    pub(crate) fn is_bare_but_look_and_text(&self) -> bool {
        self.calm.is_none()
            && self.seq.is_none()
            && self.now.is_none()
            && self.flow.is_none()
            && self.knots.is_none()
            && self.unreadable.is_none()
            && self.summary.is_none()
            && self.name.is_none()
            && self.sentence.is_none()
            && self.places.is_none()
            && self.things.is_none()
            && self.more_places.is_none()
            && self.more_things.is_none()
            && self.line.is_none()
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct KnotLine {
    pub at: f32,
    pub kind: String,
    pub waits: bool,
    pub line: String,
    pub open: u32,
    /// Its short name, for the picture ("Demo for the team").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// When it ends, for an event with hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f32>,
    /// It began before today: on until `end`, said as "<name>, until 14:00."
    #[serde(default, skip_serializing_if = "is_no")]
    pub carried: bool,
    /// Said only when it is chosen: each of several, by name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub more: String,
    /// The shell can open the real thing behind it. Said only when it cannot.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub openable: bool,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_no(b: &bool) -> bool {
    !*b
}

pub(crate) fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Meeting => "meeting",
        Kind::Promise => "promise",
        Kind::Mail => "mail",
        Kind::Made => "made",
    }
}

pub(crate) fn kind_of(word: &str) -> Option<Kind> {
    Some(match word {
        "meeting" => Kind::Meeting,
        "promise" => Kind::Promise,
        "mail" => Kind::Mail,
        "made" => Kind::Made,
        _ => return None,
    })
}
