//! What was typed: the name of a trip, as written, or nothing.

use crate::names::{is_ambiguous, tidy, word_char};

const KEYWORDS: &[&str] = &["trip", "holiday", "vacation", "trips", "holidays"];

/// Words that come before the name and are not part of it.
const FILLER: &[&str] = &[
    "i", "i'm", "im", "i’m", "am", "planning", "plan", "plans", "planned", "show", "me", "my", "our", "the", "a", "an", "about", "see", "open", "find", "look", "looking", "at", "for", "and", "what", "whats", "what's", "is", "are", "with", "your", "this", "that", "next", "last", "upcoming", "lovely", "great", "long", "short", "big", "little", "whole", "family", "work", "business", "weekend", "summer", "winter", "first", "to", "in",
];

/// Words after "trip to X" that end the name.
const STOP: &[&str] = &["please", "now", "again", "thanks", "thank", "and", "with", "next", "this", "last", "in", "on", "for", "today"];

/// Words before the keyword that make it no trip: "bank holiday", "public holiday".
const NOT_TRIPS: &[&str] = &["bank", "public", "national", "school", "religious", "federal", "statutory"];

/// Words that say it is not going to happen, or is not wanted.
const NOT: &[&str] = &["not", "no", "never", "don't", "dont", "don’t", "doesn't", "doesnt", "didn't", "didnt", "won't", "wont", "can't", "cant", "cannot", "without", "cancel", "cancelled", "canceled", "isn't", "isnt", "aren't", "arent", "wasn't", "wasnt"];

/// Words that begin a name and are not part of it: "trip to the Maldives".
const ARTICLES: &[&str] = &["the", "a", "an", "my", "our", "your", "their"];

const MOST_WORDS: usize = 4;

fn clean(token: &str) -> &str {
    token.trim_matches(|c: char| !word_char(c) && c != '\'' && c != '’').trim_matches(|c: char| c == '\'' || c == '’')
}

fn is_word(token: &str, list: &[&str]) -> bool {
    let low = token.to_lowercase();
    list.contains(&low.as_str())
}

/// The tokens of `said`, where the keyword is, and which of them are the name (`from..to`).
fn parts(said: &str) -> Option<(Vec<&str>, std::ops::Range<usize>)> {
    let tokens: Vec<&str> = said.split_whitespace().take(40).map(clean).filter(|t| !t.is_empty()).collect();
    let k = tokens.iter().position(|t| is_word(t, KEYWORDS))?;
    // A trip that is not going to happen is no trip; "don't trip" is a verb.
    if tokens.iter().any(|t| is_word(t, NOT)) {
        return None;
    }
    let range = if tokens.get(k + 1).is_some_and(|t| is_word(t, &["to"])) {
        let from = k + 2 + tokens[k + 2..].iter().take_while(|t| is_word(t, ARTICLES)).count();
        from..from + tokens[from..].iter().take_while(|t| !is_word(t, STOP)).take(MOST_WORDS).count()
    } else {
        let len = tokens[..k].iter().rev().take_while(|t| !is_word(t, FILLER)).take(MOST_WORDS).count();
        k - len..k
    };
    Some((tokens, range))
}

/// The name of the trip in `said`: "the Bangalore trip", "trip to New Delhi", "our Goa holiday". `None` when it names no trip.
pub fn name_of(said: &str) -> Option<String> {
    let (tokens, range) = parts(said)?;
    let name = &tokens[range];
    if name.first().is_some_and(|t| is_word(t, NOT_TRIPS)) && name.len() == 1 {
        return None;
    }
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

/// The most words of a sentence that is only a trip said ("I'm planning the Bangalore trip": five).
const MOST_PHRASE: usize = 9;

/// The name of the trip when `said` is **only** that: the name, the keyword and the words that come before a name
/// (`FILLER`), on one line. Anything else said with it ("send the Bangalore trip to Ravi", "remind me about the trip
/// tomorrow") is a message to someone, and not this.
pub fn phrase_name(said: &str) -> Option<String> {
    if said.contains(['\n', '\r']) {
        return None;
    }
    let (tokens, range) = parts(said)?;
    let only = tokens.len() <= MOST_PHRASE && tokens.iter().enumerate().all(|(i, t)| range.contains(&i) || is_word(t, FILLER) || is_word(t, KEYWORDS));
    if !only {
        return None;
    }
    name_of(said)
}
