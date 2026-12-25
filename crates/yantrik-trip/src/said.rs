//! What was typed: the name of a trip, as written, or nothing.

use crate::names::{is_ambiguous, tidy, word_char};

const KEYWORDS: &[&str] = &["trip", "holiday", "vacation", "trips", "holidays"];

/// Words that come before the name and are not part of it.
const FILLER: &[&str] = &[
    "i", "i'm", "im", "i’m", "am", "planning", "plan", "plans", "planned", "show", "me", "my", "our", "the", "a", "an", "about", "see", "open", "find", "look", "looking", "at", "for", "and", "what", "whats", "what's", "is", "are", "with", "your", "this", "that", "next", "last", "upcoming", "lovely", "great", "long", "short", "big", "little", "whole", "family", "work", "business", "weekend", "summer", "winter", "first", "to", "in",
];

/// Words after "trip to X" that end the name.
const STOP: &[&str] = &["please", "now", "again", "thanks", "thank", "and", "with", "next", "this", "last", "in", "on", "for", "today"];

const MOST_WORDS: usize = 4;

fn clean(token: &str) -> &str {
    token.trim_matches(|c: char| !word_char(c) && c != '\'' && c != '’').trim_matches(|c: char| c == '\'' || c == '’')
}

fn is_word(token: &str, list: &[&str]) -> bool {
    let low = token.to_lowercase();
    list.contains(&low.as_str())
}

/// The name of the trip in `said`: "the Bangalore trip", "trip to New Delhi", "our Goa holiday". `None` when it names no trip.
pub fn name_of(said: &str) -> Option<String> {
    let tokens: Vec<&str> = said.split_whitespace().take(40).map(clean).filter(|t| !t.is_empty()).collect();
    let k = tokens.iter().position(|t| is_word(t, KEYWORDS))?;
    let name: Vec<&str> = if tokens.get(k + 1).is_some_and(|t| is_word(t, &["to"])) {
        tokens[k + 2..].iter().copied().take_while(|t| !is_word(t, STOP)).take(MOST_WORDS).collect()
    } else {
        let mut back: Vec<&str> = tokens[..k].iter().rev().copied().take_while(|t| !is_word(t, FILLER)).take(MOST_WORDS).collect();
        back.reverse();
        back
    };
    let name = tidy(&name.join(" "));
    let first = name.chars().next()?;
    if !first.is_alphabetic() {
        return None;
    }
    // "a nice trip" is no trip to Nice.
    if is_ambiguous(&name) && !first.is_uppercase() {
        return None;
    }
    Some(name)
}
