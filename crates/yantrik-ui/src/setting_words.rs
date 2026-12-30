//! The words of "show me where" (#1765, #2153): the one vocabulary, with no window and no
//! screen in it, so it is tested without either. `setting_places` points; this finds the place.
use crate::config_store::setting_index::{numbered, Place, PAGES, PAIRS, PLACES};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    One(&'static Place),
    Pair(&'static Place, &'static Place, &'static str),
    None,
}

pub(crate) fn lookup(words: &str) -> Found {
    if let Some((_, a, b, line)) = PAIRS.iter().find(|(names, ..)| names.contains(&words)) {
        if let (Some(a), Some(b)) = (numbered(*a), numbered(*b)) {
            return Found::Pair(a, b, line);
        }
    }
    PLACES
        .iter()
        .find(|p| p.words.contains(&words))
        .map_or(Found::None, Found::One)
}

/// What speech puts in front of a question and nothing else: fillers and politeness. A word
/// that is not one of these (a name, "tell", "write", "ask") is the person speaking to somebody
/// else, and the sentence stays with the mind.
const STRAY: &[&str] = &[
    "in", "the", "please", "um", "uh", "hmm", "okay", "ok", "so", "hey", "hi", "now", "and", "well", "just", "can", "you", "could",
    "would", "i", "want", "like", "to", "then", "actually", "oh", "right", "yantrik", "computer",
];

/// The most stray words taken off the front.
const MOST_STRAY: usize = 4;

/// `text` without the stray words in front of the question, if the question is behind them.
/// Without a question after them the words are given back, and nothing changes for what was typed.
fn without_stray_words(text: &str) -> &str {
    const ASKS: &[&str] = &["where do i ", "where can i ", "show me where ", "how do i "];
    let mut rest = text;
    for _ in 0..=MOST_STRAY {
        if ASKS.iter().any(|a| rest.starts_with(a)) {
            return rest;
        }
        match rest.split_once(' ') {
            Some((word, after)) if STRAY.contains(&word.trim_matches(|c: char| !c.is_alphanumeric())) => rest = after.trim_start(),
            _ => break,
        }
    }
    text
}

pub(crate) fn subject(text: &str) -> Option<String> {
    if text.len() > 200 || text.chars().any(char::is_control) {
        return None;
    }
    let lower = text.trim().trim_end_matches(['?', '.', '!']).to_lowercase();
    let lower = without_stray_words(&lower);
    let mut rest = [
        "where do i ",
        "where can i ",
        "show me where to ",
        "show me where i can ",
        "show me where i ",
        "show me where ",
        "how do i ",
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix))?;
    match rest {
        "turn off dark mode" | "disable dark mode" => return Some("light mode".into()),
        "turn off light mode" | "disable light mode" => return Some("dark mode".into()),
        _ => {}
    }
    if let Some(noun) = rest.strip_prefix("make bigger ") {
        return Some(format!(
            "bigger {}",
            noun.strip_prefix("the ").unwrap_or(noun)
        ));
    }
    for group in [
        &[
            "change ",
            "set ",
            "find ",
            "choose ",
            "turn on ",
            "turn off ",
            "turn the ",
            "switch the ",
            "put the ",
            "disable ",
            "review ",
            "enable ",
            "switch to ",
            "pick ",
            "make ",
            "see ",
            "view ",
            "open ",
            "manage ",
        ][..],
        &["the "][..],
    ] {
        if !matches!(lookup(rest), Found::None) {
            break;
        }
        rest = group
            .iter()
            .find_map(|prefix| rest.strip_prefix(prefix))
            .unwrap_or(rest);
    }
    // "...where the dark mode is", "...turn the dark mode off": the last word of the sentence is not the place's.
    if matches!(lookup(rest), Found::None) {
        if let Some((head, last)) = rest.rsplit_once(' ') {
            if matches!(last, "is" | "are" | "on" | "off") {
                rest = head;
            }
        }
    }
    if matches!(lookup(rest), Found::None) {
        rest = rest.strip_prefix("my ").unwrap_or(rest);
    }
    Some(rest.to_string())
}

pub(crate) fn question(text: &str) -> Option<Found> {
    let words = subject(text)?;
    // A sidebar substring, another app's control, or a bare noun with
    // everyday meanings isn't enough to take a turn away from the mind.
    if matches!(
        words.as_str(),
        "light" | "dark" | "background" | "agent" | "name"
            | "lock" | "usage" | "subscriptions" | "username" | "history" | "storage" | "login"
    ) {
        return None;
    }
    match lookup(&words) {
        Found::None => None,
        found => Some(found),
    }
}

// Compare complete words. "ip" inside "recipe" is not the IP address.
fn mentions_settings(words: &str) -> bool {
    let padded = format!(" {} ", words.replace(|c: char| !c.is_alphanumeric(), " "));
    let mentions = |name: &str| {
        let name = name.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " ");
        padded.contains(&format!(" {name} "))
    };
    ["settings", "desktop", "computer"].into_iter().any(mentions)
        || PAGES.into_iter().any(mentions)
        || PLACES.iter().any(|p| {
            mentions(p.name) || p.words.iter().any(|&word| word != "about" && mentions(word))
        })
        || PAIRS.iter().any(|(words, ..)| words.iter().copied().any(mentions))
}

/// A note from the desktop for this turn alone, never part of the person's words.
pub fn directory(text: &str, typed: bool) -> Option<String> {
    if !typed || question(text).is_some() || !mentions_settings(&subject(text)?) {
        return None;
    }
    let mut note = String::from("From the Yantrik desktop for this turn only. Settings by page (availability varies by device). To find one control, call `shell.show_where` with words, e.g. {\"words\": \"dark mode\"}; it changes no setting.");
    for (i, page) in PAGES.iter().enumerate() {
        let names: Vec<_> = PLACES.iter().filter(|p| p.page == i as i32).map(|p| p.name).collect();
        note.push_str(&format!("\n{page} - {}", names.join(", ")));
    }
    Some(note)
}

pub fn with_directory(context: String, text: &str, typed: bool) -> String {
    match directory(text, typed) {
        Some(note) => crate::briefing::with_note(&context, &note),
        None => context,
    }
}


#[cfg(test)]
#[path = "setting_words_tests.rs"]
mod tests;
