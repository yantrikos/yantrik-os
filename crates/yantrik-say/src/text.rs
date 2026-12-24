//! Words that fill a slot: a line for a note, a title, what to be reminded of. Each is plain words
//! or it is not this crate's. What points at something the conversation holds, cuts a sentence in two,
//! says "not", or names a time or a person's place in it, is for the mind.

/// Words that point at something said or shown before, or at something not named.
const POINTING: &[&str] = &[
    "this", "that", "it", "its", "these", "those", "them", "they", "there", "here", "your", "yours", "last", "today's",
    "tomorrow's", "yesterday's", "above", "below", "same", "another", "again", "back", "more", "previous", "next",
    "everything", "something", "nothing", "anything", "all", "which", "what", "whatever", "other", "others", "rest",
    "he", "she", "him",
];

/// Words that join, cut, deny or condition: more than one thing, or the opposite of one.
const JOINING: &[&str] = &[
    "and", "or", "but", "then", "also", "not", "no", "never", "dont", "don't", "doesn't", "didn't", "isn't", "if",
    "unless", "when", "while", "because", "so", "except", "instead", "without", "whether", "cannot", "can't",
    "won't", "nor", "plus", "until", "till", "before", "after",
];

/// Words that name a time or how often: a time is said once, in its own place.
const TIMING: &[&str] = &[
    "today", "tomorrow", "tonight", "yesterday", "morning", "afternoon", "evening", "night", "noon", "midnight",
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "march",
    "april", "may", "june", "july", "august", "september", "october", "november", "december", "am", "pm", "every",
    "each", "daily", "weekly", "monthly", "yearly", "annually", "weekend", "week", "month", "year", "hour", "hours",
    "minute", "minutes", "days", "later", "soon", "now", "at", "on", "by",
];

/// What a note's line is not: a thing done to a document, and not a thing for a list.
const DOCUMENT: &[&str] = &[
    "colour", "color", "colours", "colors", "title", "heading", "header", "footer", "line", "lines", "paragraph",
    "section", "picture", "image", "photo", "link", "url", "page", "table", "chart", "summary", "total", "password",
    "pin", "code", "date", "time", "reminder", "alarm", "note", "notes", "list", "tag", "emoji",
];

/// Little words that begin a phrase and not an item.
const DETERMINERS: &[&str] = &["the", "a", "an", "some", "any", "my", "our", "his", "her", "their", "new", "one"];

/// Little words that make a phrase a place or a way: no item has them.
const PLACING: &[&str] = &["to", "my", "in", "from", "for", "with", "of", "about", "into", "onto", "over", "under", "as", "like"];

fn words_of(text: &str) -> Option<Vec<&str>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain = |w: &str| w.chars().all(|c| c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '-' | '&'));
    (!words.is_empty() && words.iter().all(|w| plain(w))).then_some(words)
}

fn low(w: &str) -> String {
    w.to_lowercase().replace('\u{2019}', "'")
}

fn clock_like(w: &str) -> bool {
    let digits = w.trim_end_matches("am").trim_end_matches("pm");
    digits.len() < w.len() && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// A line to add to a note: one to four plain lower-case words, an item and nothing else. A word
/// that begins with a capital is a name, a title or another language: the mind's.
pub fn note_line(text: &str) -> bool {
    let Some(words) = words_of(text) else { return false };
    if words.len() > 4 || words.iter().any(|w| w.chars().next().is_some_and(char::is_uppercase)) {
        return false;
    }
    let lows: Vec<String> = words.iter().map(|w| low(w)).collect();
    if DETERMINERS.contains(&lows[0].as_str()) {
        return false;
    }
    !lows.iter().any(|w| {
        let w = w.as_str();
        POINTING.contains(&w) || JOINING.contains(&w) || TIMING.contains(&w) || DOCUMENT.contains(&w) || PLACING.contains(&w) || clock_like(w)
    })
}

/// The title of a new note: plain words, not a sentence of its own.
pub fn note_title(text: &str) -> bool {
    let Some(words) = words_of(text) else { return false };
    let lows: Vec<String> = words.iter().map(|w| low(w)).collect();
    words.len() <= 8
        && !lows.iter().any(|w| {
            let w = w.as_str();
            (w == "it" && words.len() == 1) || JOINING.contains(&w) && matches!(w, "not" | "no" | "never" | "if" | "unless")
        })
}

/// What to be reminded of. A negation, a second thing, a thing the conversation holds, or a time of
/// its own inside it is not read.
pub fn reminder(text: &str) -> bool {
    let Some(words) = words_of(text) else { return false };
    if words.len() > 10 {
        return false;
    }
    !words.iter().map(|w| low(w)).any(|w| {
        let w = w.as_str();
        POINTING.contains(&w) || JOINING.contains(&w) || TIMING.contains(&w) || clock_like(w)
    })
}

/// A title for the calendar: plain words, and not a thing the calendar is not (a call, a mail, a
/// message, an alarm or a reminder is another app's).
pub fn event_title(text: &str) -> bool {
    if !reminder(text) {
        return false;
    }
    // "a reminder to call mum" and "the call with Ravi" begin with what they are.
    let first = text.split_whitespace().map(low).find(|w| !matches!(w.as_str(), "a" | "an" | "the" | "my" | "our" | "new")).unwrap_or_default();
    !["reminder", "email", "mail", "message", "call", "alarm"].iter().any(|stem| first.starts_with(stem))
        && !text.split_whitespace().any(|w| PLACING.contains(&low(w).as_str()) && matches!(low(w).as_str(), "to" | "my"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_for_a_note_is_an_item() {
        for ok in ["milk", "oat milk", "2 lemons", "salt and"] {
            assert_eq!(note_line(ok), ok != "salt and", "{ok}");
        }
        for no in ["Milk", "Ravi", "the milk", "a lemon", "milk, eggs", "milk and eggs", "this", "it", "your answer", "last answer", "today's weather", "no milk", "milk tomorrow", "colour", "a title", "one two three four five", "oat milk for Ravi", ""] {
            assert!(!note_line(no), "{no}");
        }
    }

    #[test]
    fn a_reminder_is_one_plain_thing() {
        assert!(reminder("call Dana") && reminder("take the pill") && reminder("book the table for two"));
        for no in ["not call Dana", "never call", "call Dana at 6", "call Dana tomorrow", "call Dana and Ravi", "do that", "call Dana every day", "call Dana 6pm", "see it", "call Dana, then Ravi"] {
            assert!(!reminder(no), "{no}");
        }
    }

    #[test]
    fn a_calendar_title_is_not_another_apps_job() {
        assert!(event_title("lunch with Ravi") && event_title("Dentist"));
        for no in ["call Ravi", "Call Ravi", "email Ravi", "mail the form", "message Dana", "alarm", "a reminder", "an email to Ravi", "the call with Ravi", "reminder to call", "lunch to my plans"] {
            assert!(!event_title(no), "{no}");
        }
    }
}
