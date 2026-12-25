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
