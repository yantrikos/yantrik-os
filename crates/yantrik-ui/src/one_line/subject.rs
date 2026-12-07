//! What a card is about, for the desktop's one line.
//!
//! The service sends the event's own title with the card (`Notice::subject`) and the line says
//! that. A card stored before it did has only its title, which carries the service's own dressing
//! ("Tomorrow 15:00: Record the demo", "Dentist in 10 minutes", "Ready for “X”"); that is
//! stripped here, as a fallback, and only there.

use yantrik_ipc_contracts::notifications::notice::Notice;

const DAYS: [&str; 9] = ["Today", "Tomorrow", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The thing the card is about: its `subject` when the service sent one, else its title cleaned.
pub(super) fn of(card: &Notice, title: &str) -> String {
    match card.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(subject) => subject.to_string(),
        None => from_title(title),
    }
}

/// A title of a card stored before cards had a subject: no leading "Tomorrow 15:00: ", what sits
/// in quotes if anything does, and never the title's own words of time.
pub(super) fn from_title(title: &str) -> String {
    let title = title.trim();
    let title = day_prefix(title).unwrap_or(title);
    without_time_words(&quoted(title))
}

/// `Record the demo` from `Tomorrow 15:00: Record the demo`.
fn day_prefix(title: &str) -> Option<&str> {
    let (head, rest) = title.split_once(": ")?;
    let (day, clock) = head.split_once(' ')?;
    let b = clock.as_bytes();
    let is_clock = b.len() == 5 && b[2] == b':' && b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit);
    (is_clock && DAYS.contains(&day) && !rest.trim().is_empty()).then(|| rest.trim())
}

/// What sits in quotes ("Prepared for ‘X’: …", "Ready for “X”"), else the title.
fn quoted(title: &str) -> String {
    for (open, close) in [('\u{2018}', '\u{2019}'), ('\u{201c}', '\u{201d}'), ('\'', '\''), ('"', '"')] {
        if let Some(start) = title.find(open) {
            let rest = &title[start + open.len_utf8()..];
            if let Some(end) = rest.rfind(close) {
                if end > 0 {
                    return rest[..end].trim().to_string();
                }
            }
        }
    }
    title.to_string()
}

/// "Dentist" from "Dentist in 10 minutes", "Dentist in a minute" and "Dentist now". Works on the
/// words, so no byte offset is carried from one string to another.
fn without_time_words(name: &str) -> String {
    let words: Vec<&str> = name.split(' ').collect();
    let is = |w: &str, to: &str| w.eq_ignore_ascii_case(to);
    let unit = |w: &str| ["minute", "minutes", "hour", "hours"].iter().any(|u| is(w, u));
    let n = words.len();
    let keep = if n >= 4 && is(words[n - 3], "in") && unit(words[n - 1]) && (words[n - 2].parse::<u32>().is_ok() || is(words[n - 2], "a") || is(words[n - 2], "an")) {
        n - 3
    } else if n >= 2 && is(words[n - 1], "now") {
        n - 1
    } else {
        n
    };
    words[..keep].join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_the_service_makes_is_cleaned_to_the_events_own_name() {
        assert_eq!(from_title("Tomorrow 15:00: Record the demo"), "Record the demo");
        assert_eq!(from_title("Today 09:30: Standup"), "Standup");
        assert_eq!(from_title("Friday 08:00: Dentist"), "Dentist");
        // A title that only looks like it: no clock, or no day, is the title.
        assert_eq!(from_title("Later 15:00: Record the demo"), "Later 15:00: Record the demo");
        assert_eq!(from_title("Tomorrow: Record the demo"), "Tomorrow: Record the demo");
        assert_eq!(from_title("Dentist in 10 minutes"), "Dentist");
        assert_eq!(from_title("Dentist in 2 hours"), "Dentist");
        assert_eq!(from_title("Dentist in a minute"), "Dentist");
        assert_eq!(from_title("Standup now"), "Standup");
        assert_eq!(from_title("Plan in depth"), "Plan in depth");
        assert_eq!(from_title("in 10 minutes"), "in 10 minutes", "never to nothing");
        assert_eq!(from_title("Ready for \u{201c}Demo\u{201d}"), "Demo");
        assert_eq!(from_title("Prepared for \u{2018}A \u{2018}b\u{2019} c\u{2019}: 3 sources"), "A \u{2018}b\u{2019} c");
        assert_eq!(from_title("Plain title"), "Plain title");
    }

    #[test]
    fn a_name_whose_lowercase_is_longer_is_cut_where_it_should_be() {
        // U+0130 lowercases to two characters: no offset may cross from one string to the other.
        assert_eq!(from_title("\u{130}stanbul call in 5 minutes"), "\u{130}stanbul call");
        assert_eq!(from_title("\u{130}\u{130}\u{130} in 5 minutes"), "\u{130}\u{130}\u{130}");
    }
}
