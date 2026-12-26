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

/// The most things a note made in one sentence is given.
pub const MAX_NOTE_ITEMS: usize = 12;

/// Words a title has none of: what points, what joins (but "and"), a time, and the words that begin the list.
const NOT_IN_A_TITLE: &[&str] = &[
    "with", "from", "today", "tomorrow", "tonight", "yesterday", "am", "pm", "at", "in", "on", "by", "under", "about", "containing",
    "saying", "tagged", "titled", "called", "named", "untitled", "note", "notes",
];

/// A title for a note made in one sentence: one to eight plain words (letters, digits, hyphens and apostrophes), the first of them
/// a letter or a digit. It is kept as it was typed, capitals and all; it says nothing of a time, of another person's mail, of a
/// list to come, and does not point at something said before. No "and" (a second thing), no preposition that puts the note somewhere
/// ("in", "under", "on") and no number by itself (a time, a year, an amount). (A title is a name, not a list item: "Trip to Paris" is one.)
pub fn note_title(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain = |w: &str| w.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '\'' | '\u{2019}')) && w.chars().any(char::is_alphanumeric);
    if words.is_empty() || words.len() > 8 || !words.iter().all(|w| plain(w)) || !words[0].chars().next().is_some_and(char::is_alphanumeric) {
        return false;
    }
    !words.iter().map(|w| low(w)).any(|w| {
        let w = w.as_str();
        NOT_IN_A_TITLE.contains(&w) || POINTING.contains(&w) || JOINING.contains(&w) || clock_like(w) || w.bytes().all(|b| b.is_ascii_digit())
    })
}

/// The lines of a note made in one sentence from what was said after "with": things split at commas, and at the last "and" only when
/// there was a comma ("milk, eggs and bread" is three; "salt and pepper" is one). Each is a plain item ([`list_item`]: lower case, no
/// name, no time, nothing pointed at); a single "and" inside one item is allowed when no comma was said. `None` when anything is not.
pub fn note_items(text: &str) -> Option<Vec<String>> {
    // A comma between two digits is a thousands mark or a decimal comma, not a separator: "1,200" is one number. Such a sentence is
    // not read here at all.
    let bytes = text.as_bytes();
    if (1..bytes.len().saturating_sub(1)).any(|i| bytes[i] == b',' && bytes[i - 1].is_ascii_digit() && bytes[i + 1].is_ascii_digit()) {
        return None;
    }
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut items: Vec<String> = Vec::new();
    if parts.len() == 1 {
        // No comma: one thing, which may have one "and" in it ("salt and pepper").
        let words: Vec<&str> = parts[0].split_whitespace().collect();
        let ands: Vec<usize> = (0..words.len()).filter(|i| words[*i].eq_ignore_ascii_case("and")).collect();
        match ands[..] {
            [] => {}
            [at] if at > 0 && at + 1 < words.len() && list_item(&words[..at].join(" ")) && list_item(&words[at + 1..].join(" ")) => {
                return (words.len() <= 8).then(|| vec![parts[0].to_string()]);
            }
            _ => return None,
        }
        return list_item(parts[0]).then(|| vec![parts[0].to_string()]);
    }
    for (i, part) in parts.iter().enumerate() {
        if i + 1 < parts.len() {
            items.push((*part).to_string());
            continue;
        }
        // The last of a list said with commas: "and bread", or "eggs and bread".
        let words: Vec<&str> = part.split_whitespace().collect();
        match words.iter().rposition(|w| w.eq_ignore_ascii_case("and")) {
            Some(0) => items.push(words[1..].join(" ")),
            Some(at) => {
                items.push(words[..at].join(" "));
                items.push(words[at + 1..].join(" "));
            }
            None => items.push((*part).to_string()),
        }
    }
    (items.len() <= MAX_NOTE_ITEMS && items.iter().all(|i| list_item(i))).then_some(items)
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

    #[test]
    fn a_title_is_plain_words_and_may_be_a_name() {
        for ok in ["Groceries", "Trip to Paris", "Dana's birthday", "call the plumber", "Weekend plans", "Plans", "Porto plans"] {
            assert!(note_title(ok), "{ok}");
        }
        for no in ["", "it", "this", "Groceries tomorrow", "Call Ravi at 5 pm", "Groceries with milk", "milk, eggs", "Plans or ideas", "Salt and pepper", "Top 10", "Porto 2027", "foo tagged bar", "groceries in work", "what?", "a b c d e f g h i", "\"x\"", "-", "5pm"] {
            assert!(!note_title(no), "{no}");
        }
    }

    #[test]
    fn things_are_split_at_commas_and_at_the_last_and_only_after_a_comma() {
        let items = |s: &str| note_items(s);
        assert_eq!(items("milk, eggs and bread"), Some(vec!["milk".into(), "eggs".into(), "bread".into()]));
        assert_eq!(items("milk, eggs, and bread"), Some(vec!["milk".into(), "eggs".into(), "bread".into()]));
        assert_eq!(items("salt and pepper"), Some(vec!["salt and pepper".into()]));
        assert_eq!(items("milk"), Some(vec!["milk".into()]));
        // A comma between two digits is a thousands mark, not a separator: "1,200" is a number, and the sentence is the mind's.
        for no in ["1,200", "1,000 nails", "nails, 1,200 screws", "milk, 3,5 kg flour", "1,2,3"] {
            assert_eq!(items(no), None, "{no}");
        }
        assert_eq!(items("2 lemons, milk"), Some(vec!["2 lemons".into(), "milk".into()]));
        assert_eq!(items("milk, 2 lemons"), Some(vec!["milk".into(), "2 lemons".into()]));
        assert_eq!(items("salt, pepper and cumin").map(|v| v.len()), Some(3));
        for no in ["", "milk,", ", milk", "milk,, eggs", "Milk", "milk, Eggs", "the milk", "salt and pepper and cumin", "and milk", "milk and", "milk, eggs and bread and ham", "milk and eggs, bread and ham"] {
            assert_eq!(items(no), None, "{no}");
        }
        assert!(items(&vec!["x"; 13].join(", ")).is_none());
    }
}
