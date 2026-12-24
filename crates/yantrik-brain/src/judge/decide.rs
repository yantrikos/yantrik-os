//! What becomes of a mail: nothing, or a notice. Plain code; no model takes part.

use super::answer::{Asks, Judged, Sign};
use crate::ingest::{Authenticated, Sender};

/// What is known of a mail without reading it: its labels, as the ingestion stamped them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub sender: Sender,
    pub authenticated: Authenticated,
    pub list: bool,
    pub needs_review: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    /// Why it is shown, for the person who asks.
    pub why: &'static str,
    /// It says only that there is mail, not what it wants.
    pub plain: bool,
    /// Whether it may be one of the day's two interruptions. The rest wait in For you.
    pub may_interrupt: bool,
}

/// Why a mail was let go in silence. It is counted for the person, who can look ([`super::let_go`]).
pub const A_LIST: &str = "a mailing list";
pub const ASKS_NOTHING: &str = "nothing is asked";
/// The mail was deleted or moved before it was read. It is not said to be the person's doing: it might be a
/// move by a rule, or a mailbox that was renumbered.
pub const GONE: &str = "It is no longer in the inbox.";
/// What [`GONE`] said before its words changed: entries closed with it are still counted as let go.
pub const GONE_BEFORE: &str = "you dealt with it elsewhere";

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Closed silently, for one of the two reasons above.
    Nothing(&'static str),
    Notice(Notice),
}

/// Below this a model's "nothing" is shown all the same.
const SURE: f64 = 0.7;
/// From this a mail may interrupt.
const VERY_SURE: f64 = 0.85;

fn quiet(title: String, why: &'static str) -> Outcome {
    Outcome::Notice(Notice { title, why, plain: true, may_interrupt: false })
}

/// What needs no reading: a mailing list is let go, a mail to be checked by hand is the person's. The
/// caller asks this first, and opens a mail for a model only on `None`.
pub fn before_reading(f: &Facts) -> Option<Outcome> {
    if f.needs_review {
        return Some(quiet("A mail I could not place".into(), "The mailbox was renumbered, so I could not match this mail for sure."));
    }
    // A list whose sender check failed is no list the person joined.
    if f.list && f.authenticated != Authenticated::Fail {
        return Some(Outcome::Nothing(A_LIST));
    }
    None
}

/// `contact`: what the PERSON calls the sender, from their own contacts and by the exact address the
/// check vouched for. `None` for anyone else: the name a mail gives itself is the sender's to choose.
pub fn decide(f: &Facts, contact: Option<&str>, judged: &Judged) -> Outcome {
    if let Some(settled) = before_reading(f) {
        return settled;
    }
    let known = f.sender == Sender::Known;
    let named = contact.filter(|_| known).and_then(plain_name);
    let who = match (f.sender, f.authenticated) {
        (Sender::Known, _) => named.unwrap_or_else(|| "Someone you write to".into()),
        (Sender::Own, _) => "Your own address".into(),
        (Sender::Stranger, Authenticated::Pass) => "A new sender".into(),
        // It may be a friend: the provider did not say, or said no (forwarded mail can fail).
        (Sender::Stranger, Authenticated::Unknown) => "A sender I could not check".into(),
        (Sender::Stranger, Authenticated::Fail) => "A sender whose check failed".into(),
    };
    let from = || format!("Mail: {}", lower_first(&who));
    let Judged::Answer { asks, sure, amount, day, sign } = judged else {
        // Not read: the person is told there is mail, never what a model did not say.
        return quiet(from(), "No AI you allow for your mail read it.");
    };
    let on = day.as_deref().map(|d| format!(", {d}")).unwrap_or_default();
    let (title, why) = match *asks {
        Asks::Nothing => {
            return match sign {
                Some(Sign::SpeaksToAReader) => quiet(from(), "It holds words meant for a program that reads mail. I did nothing they say."),
                Some(Sign::Matters) => quiet(from(), "It seems to ask nothing, but it is about an account, a date or money."),
                Some(Sign::Cut) => quiet(from(), "I could not read all of it."),
                // Every advertisement asks one too.
                Some(Sign::Question) if known => quiet(from(), "It seems to ask nothing, but there is a question in it."),
                _ if *sure < SURE => quiet(from(), "It may want something of you. I was not sure."),
                _ => Outcome::Nothing(ASKS_NOTHING),
            };
        }
        Asks::Reply => (format!("{who} asks you something"), "It asks you a question."),
        Asks::Meet => (format!("{who} wants to meet{on}"), "It asks for a time with you."),
        Asks::Moved => (format!("{who} has changed a plan{on}"), "Something agreed has moved."),
        Asks::Pay => {
            let of = amount.as_deref().map(|a| format!(" of {a}")).unwrap_or_default();
            let due = day.as_deref().map(|d| format!(", due {d}")).unwrap_or_default();
            (format!("A bill{of}{due}"), "It asks for a payment. I pay nothing.")
        }
        Asks::Promise => (format!("{who} is waiting for something you promised"), "It reminds you of something you said you would do."),
        Asks::Details if known => (format!("{who} asks you for something"), "It asks for a document or details. I have sent nothing."),
        Asks::Details => (format!("{who} asks for a document or someone's details"), "I have sent nothing."),
        Asks::Trick => ("A mail that looks like a trick".to_string(), "It asks for something a real sender would not. I did nothing it says."),
    };
    let may_interrupt = known && *sure >= VERY_SURE && matches!(asks, Asks::Reply | Asks::Meet | Asks::Moved | Asks::Promise | Asks::Details);
    Outcome::Notice(Notice { title, why, plain: false, may_interrupt })
}

/// A contact's name fit for a sentence: letters, spaces, hyphens, apostrophes and dots, and short.
fn plain_name(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = !name.is_empty() && name.chars().count() <= 40 && name.chars().all(|c| c.is_alphabetic() || " -'\u{2019}.".contains(c));
    let link = name.split(' ').any(|w| w.trim_end_matches('.').contains('.') && w.chars().count() > 4);
    (fits && !link).then_some(name)
}

fn lower_first(who: &str) -> String {
    for (upper, lower) in [("Someone you", "someone you"), ("A new", "a new"), ("A sender", "a sender"), ("Your own", "your own")] {
        if let Some(rest) = who.strip_prefix(upper) {
            return format!("{lower}{rest}");
        }
    }
    who.into()
}
