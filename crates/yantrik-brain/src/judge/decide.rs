//! What becomes of a mail: nothing, or a notice. Plain code; no model takes part.

use super::answer::{Asks, Judged};
use crate::ingest::{Authenticated, Sender};

/// What is known of a mail without reading it.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    pub sender: Sender,
    pub authenticated: Authenticated,
    pub list: bool,
    pub needs_review: bool,
    /// What the PERSON calls the sender, from their own contacts. `None` for anyone else: the name a
    /// mail gives itself is the sender's to choose.
    pub contact: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    /// Why it is shown, for the person who asks.
    pub why: &'static str,
    /// Whether it may be one of the day's two interruptions. The rest wait in For you.
    pub may_interrupt: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Closed silently, with the reason kept.
    Nothing(&'static str),
    Notice(Notice),
}

/// Below this a model's "nothing" about someone the person knows is shown all the same.
const SURE: f64 = 0.7;
/// From this a mail may interrupt.
const VERY_SURE: f64 = 0.85;

/// What needs no reading: a mailing list is let go; a mail to be checked by hand is the person's; one
/// that says it is from someone it is not is told without its words. The caller asks this first, and
/// opens a mail for a model only on `None`.
pub fn before_reading(f: &Facts) -> Option<Outcome> {
    let tell = |title: &str, why| Some(Outcome::Notice(Notice { title: title.into(), why, may_interrupt: false }));
    if f.needs_review {
        return tell("A mail I could not place", "The mailbox was renumbered, so I could not match this mail for sure.");
    }
    if f.authenticated == Authenticated::Fail && f.sender != Sender::Stranger {
        return tell(
            "A mail that says it is from someone you know, and may not be",
            "Your mail provider checked the sender, and the check failed.",
        );
    }
    if f.list {
        return Some(Outcome::Nothing("a mailing list"));
    }
    None
}

pub fn decide(f: &Facts, judged: &Judged) -> Outcome {
    if let Some(settled) = before_reading(f) {
        return settled;
    }
    let known = f.sender != Sender::Stranger;
    let named = f.contact.map(str::trim).filter(|n| known && !n.is_empty());
    let (who, from) = match (known, named) {
        (_, Some(name)) => (name.to_string(), name.to_string()),
        (true, None) => ("Someone you write to".to_string(), "someone you write to".to_string()),
        (false, _) => ("A new sender".to_string(), "a new sender".to_string()),
    };
    let quiet = |title: String, why| Outcome::Notice(Notice { title, why, may_interrupt: false });
    let Judged::Answer { asks, sure, line, amount, day } = judged else {
        // Not read: the person is told there is mail, never what a model did not say.
        return quiet(format!("Mail from {from}"), "No AI you allow for your mail read it.");
    };
    // Only someone the person writes to is quoted.
    let line = line.as_deref().filter(|_| known).map(|l| format!(": {l}")).unwrap_or_default();
    let on = day.as_deref().map(|d| format!(", {d}")).unwrap_or_default();
    let (title, why) = match asks {
        Asks::Nothing if known && *sure < SURE => {
            return quiet(format!("Mail from {from}"), "It may want something of you. I was not sure.");
        }
        Asks::Nothing => return Outcome::Nothing("nothing is asked"),
        Asks::Reply => (format!("{who} is waiting for an answer{line}"), "It asks you something."),
        Asks::Meet => (format!("{who} wants to meet{on}{line}"), "It asks for a time with you."),
        Asks::Moved => (format!("{who} has changed a plan{on}{line}"), "Something agreed has moved."),
        Asks::Pay => {
            let of = amount.as_deref().map(|a| format!(" of {a}")).unwrap_or_default();
            let due = day.as_deref().map(|d| format!(", due {d}")).unwrap_or_default();
            (format!("A bill{of}{due}"), "It asks for a payment. I pay nothing.")
        }
        Asks::Promise => (format!("{who} is waiting for something you promised{line}"), "It reminds you of something you said you would do."),
        Asks::Details if known => (format!("{who} asks you for something{line}"), "I have sent nothing."),
        Asks::Details => (format!("{who} asks for a document or someone's details"), "I have sent nothing."),
        Asks::Trick => ("A mail that looks like a trick".to_string(), "It asks for something a real sender would not. I did nothing it says."),
    };
    let may_interrupt = known && *sure >= VERY_SURE && matches!(asks, Asks::Reply | Asks::Meet | Asks::Moved | Asks::Promise);
    Outcome::Notice(Notice { title, why, may_interrupt })
}
