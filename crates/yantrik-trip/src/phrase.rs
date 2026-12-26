//! A sentence that is **only** a trip named or asked to be seen (#1985). Only the safe forms are named here; anything else, whatever
//! it asks, does or says about a trip, is not a phrase and goes to the mind whole.
//!
//! The forms, with or without "please" at either end: the name and the keyword ("the Bangalore trip", "Bangalore trip"), the
//! keyword and a place ("my trip to Goa"), after "show me", "open", "see", "go to", "take me to", and the sentence of the scene,
//! "I'm planning the Bangalore trip". The name is a place: a festival is not one.

use crate::said::{clean, is_word, name_of, ARTICLES, FILLER, KEYWORDS, STOP};

/// Words that begin a request to see, or the scene's own sentence. Longest first.
const LEADS: &[&[&str]] = &[
    &["take", "me", "to"],
    &["i", "am", "planning"],
    &["i'm", "planning"],
    &["i’m", "planning"],
    &["im", "planning"],
    &["show", "me"],
    &["go", "to"],
    &["open"],
    &["show"],
    &["see"],
];

/// Words that name a day of the year, not a place.
const NOT_PLACES: &[&str] = &["christmas", "xmas", "diwali", "easter", "eid", "holi", "thanksgiving", "hanukkah", "navratri", "onam", "pongal", "ramadan", "new", "year", "years", "summer", "winter", "spring", "autumn", "fall"];

const MOST_NAME: usize = 4;

fn is(t: &str, words: &[&str]) -> bool {
    words.iter().any(|w| t.eq_ignore_ascii_case(w) || t.to_lowercase() == *w)
}

/// The words of a name: a word that is a place, and not a word of the sentence's own.
fn place_word(t: &str) -> bool {
    t.chars().next().is_some_and(char::is_alphabetic) && !is_word(t, FILLER) && !is_word(t, KEYWORDS) && !is_word(t, STOP) && !is(t, &["please", "thanks", "is", "was", "will", "be"])
}

/// The name of the trip when `said` is only that, else `None`.
pub fn phrase_name(said: &str) -> Option<String> {
    // A question asks; a line of more than one is not one thing said.
    if said.contains(['\n', '\r', '?']) {
        return None;
    }
    let mut t: Vec<&str> = said.split_whitespace().take(20).map(clean).filter(|t| !t.is_empty()).collect();
    while t.first().is_some_and(|w| is(w, &["please"])) {
        t.remove(0);
    }
    while t.last().is_some_and(|w| is(w, &["please"])) {
        t.pop();
    }
    if let Some(lead) = LEADS.iter().find(|l| t.len() > l.len() && l.iter().zip(&t).all(|(a, b)| is(b, &[a]))) {
        t.drain(..lead.len());
    }
    if t.first().is_some_and(|w| is_word(w, ARTICLES)) {
        t.remove(0);
    }
    let keyword = |i: usize| t.get(i).is_some_and(|w| is_word(w, KEYWORDS));
    let named = match t.iter().position(|w| is_word(w, KEYWORDS))? {
        // "the Bangalore trip": the name, then the keyword, and nothing after it.
        k if k >= 1 && k <= MOST_NAME && k + 1 == t.len() && t[..k].iter().all(|w| place_word(w)) => &t[..k],
        // "trip to the Maldives": the keyword, "to", and the name, and nothing after it.
        0 if keyword(0) && t.get(1).is_some_and(|w| is(w, &["to"])) => {
            let from = if t.get(2).is_some_and(|w| is_word(w, ARTICLES)) { 3 } else { 2 };
            let name = &t[from.min(t.len())..];
            if name.is_empty() || name.len() > MOST_NAME || !name.iter().all(|w| place_word(w)) {
                return None;
            }
            name
        }
        _ => return None,
    };
    if named.iter().all(|w| is(w, NOT_PLACES)) {
        return None;
    }
    name_of(said)
}
