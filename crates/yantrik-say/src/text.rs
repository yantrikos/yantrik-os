//! Words that fill a slot: one item for a list. It is plain words or it is not this crate's. What points
//! at something the conversation holds, cuts a sentence in two, says "not", or names a time or a person's
//! place in it, is for the mind. (The check is a floor, not the safety: a line added to a list can be
//! taken back with one press, #1931 round 3.)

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
    "pin", "code", "date", "time", "reminder", "alarm", "note", "notes", "list", "tag", "emoji", "numbers", "checkboxes",
    "checkbox", "emojis", "reminders", "ingredients", "items", "item", "first", "second", "third", "both", "none", "uh",
    "um", "please", "suggested", "suggestion", "suggestions", "missing",
];

/// Little words that begin a phrase and not an item.
const DETERMINERS: &[&str] = &["the", "a", "an", "some", "any", "my", "our", "his", "her", "their", "new", "one"];

/// Little words that make a phrase a place or a way: no item has them.
const PLACING: &[&str] = &["to", "my", "in", "from", "for", "with", "of", "about", "into", "onto", "over", "under", "as", "like"];

/// Words no item has, whatever else is said (round 3's list, kept whole beside the groups above).
const NOT_AN_ITEM: &[&str] = &["and", "with", "from", "in", "on", "at", "for", "to"];

/// The most words an item has.
const MAX_ITEM_WORDS: usize = 4;

/// Letters, digits and hyphens, one to four words.
fn item_words(text: &str) -> Option<Vec<&str>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain = |w: &str| w.chars().all(|c| c.is_alphanumeric() || c == '-') && w.chars().any(char::is_alphanumeric);
    (!words.is_empty() && words.len() <= MAX_ITEM_WORDS && words.iter().all(|w| plain(w))).then_some(words)
}

fn low(w: &str) -> String {
    w.to_lowercase()
}

fn clock_like(w: &str) -> bool {
    let digits = w.trim_end_matches("am").trim_end_matches("pm");
    digits.len() < w.len() && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// An item for a list: one to four plain words of letters, digits and hyphens, and nothing else. A word
/// that begins with a capital is a name, a title or another language: the mind's. No "and", "with",
/// "from", "in", "on", "at", "for" or "to", no word that points, no day and no time.
pub fn list_item(text: &str) -> bool {
    let Some(words) = item_words(text) else { return false };
    if words.iter().any(|w| w.chars().next().is_some_and(char::is_uppercase)) {
        return false;
    }
    let lows: Vec<String> = words.iter().map(|w| low(w)).collect();
    if DETERMINERS.contains(&lows[0].as_str()) {
        return false;
    }
    !lows.iter().any(|w| {
        let w = w.as_str();
        NOT_AN_ITEM.contains(&w)
            || POINTING.contains(&w)
            || JOINING.contains(&w)
            || TIMING.contains(&w)
            || DOCUMENT.contains(&w)
            || PLACING.contains(&w)
            || clock_like(w)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_one_to_four_plain_words() {
        for ok in ["milk", "oat milk", "2 lemons", "extra-virgin olive oil", "bread butter jam eggs"] {
            assert!(list_item(ok), "{ok}");
        }
        for no in [
            "Milk", "Ravi", "the milk", "a lemon", "milk, eggs", "milk and eggs", "this", "it", "your answer", "last answer",
            "today's weather", "no milk", "milk tomorrow", "colour", "a title", "one two three four five", "oat milk for Ravi", "",
            "milk with honey", "milk from Dana", "bread in the oven", "buy on friday", "milk at 5", "milk to go", "oat milk 3pm",
            "milk!", "milk?", "milk;eggs", "5:30", "milk & eggs", "dana's milk", "milk (oat)", "20%", "-",
        ] {
            assert!(!list_item(no), "{no}");
        }
    }
}
