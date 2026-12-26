//! How an action is said: words, `a|b` for either, `[a|b]` for one that may be left out, `{slot}` for
//! what the person fills in. A sentence fits only whole: every word of it is accounted for.

use crate::when;
use crate::words::{self, Word};
use chrono::NaiveDateTime;

/// What a slot holds once read.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Number(i64),
    Day(chrono::NaiveDate),
    /// A date said in full words (#1987), with or without the year.
    Date(chrono::NaiveDate),
    /// A time of day said with am or pm, or in 24 hours.
    Time(chrono::NaiveTime),
    /// A plain decimal, and a percent.
    Dec(crate::sum::Dec),
    /// Free words, as typed.
    Text(String),
}

/// One way a sentence fits: the slots, and how many of its words the phrase itself named.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub slots: Vec<(&'static str, Held)>,
    pub named: usize,
}

impl Fit {
    pub fn text(&self, slot: &str) -> &str {
        match self.get(slot) {
            Some(Held::Text(t)) => t,
            _ => "",
        }
    }
    pub fn number(&self, slot: &str) -> Option<i64> {
        match self.get(slot) {
            Some(Held::Number(n)) => Some(*n),
            _ => None,
        }
    }
    pub fn day(&self, slot: &str) -> Option<chrono::NaiveDate> {
        match self.get(slot) {
            Some(Held::Day(d)) => Some(*d),
            _ => None,
        }
    }
    pub fn date(&self, slot: &str) -> Option<chrono::NaiveDate> {
        match self.get(slot) {
            Some(Held::Date(d)) => Some(*d),
            _ => None,
        }
    }
    pub fn time(&self, slot: &str) -> Option<chrono::NaiveTime> {
        match self.get(slot) {
            Some(Held::Time(t)) => Some(*t),
            _ => None,
        }
    }
    pub fn dec(&self, slot: &str) -> Option<crate::sum::Dec> {
        match self.get(slot) {
            Some(Held::Dec(d)) => Some(*d),
            _ => None,
        }
    }
    fn get(&self, slot: &str) -> Option<&Held> {
        self.slots.iter().find(|(name, _)| *name == slot).map(|(_, held)| held)
    }
}

/// The most words a free slot takes. A longer one is a letter, not a list item.
const MAX_FREE: usize = 14;

/// Every way `words` fits `pattern`.
pub fn fits(pattern: &'static str, words: &[Word], now: NaiveDateTime) -> Vec<Fit> {
    let tokens: Vec<&'static str> = pattern.split(' ').collect();
    let mut out = Vec::new();
    walk(&tokens, words, now, Fit { slots: Vec::new(), named: 0 }, &mut out);
    out
}

fn walk(tokens: &[&'static str], words: &[Word], now: NaiveDateTime, so_far: Fit, out: &mut Vec<Fit>) {
    let Some((token, rest)) = tokens.split_first() else {
        if words.is_empty() && !out.contains(&so_far) {
            out.push(so_far);
        }
        return;
    };
    if let Some(slot) = token.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        for n in 1..=words.len().min(MAX_FREE) {
            if let Some(held) = hold(slot, &words[..n], now) {
                let mut next = so_far.clone();
                next.slots.push((slot, held));
                walk(rest, &words[n..], now, next, out);
            }
        }
        return;
    }
    let (options, may_skip) = match token.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        Some(inner) => (inner, true),
        None => (*token, false),
    };
    if may_skip {
        walk(rest, words, now, so_far.clone(), out);
    }
    if let Some((first, after)) = words.split_first() {
        if options.split('|').any(|o| o == first.low) {
            walk(rest, after, now, Fit { named: so_far.named + 1, ..so_far }, out);
        }
    }
}

fn hold(slot: &str, words: &[Word], now: NaiveDateTime) -> Option<Held> {
    match slot {
        "n" => match words {
            [w] => words::number(&w.low).map(Held::Number),
            [n @ .., unit] if !n.is_empty() && matches!(unit.low.as_str(), "percent" | "%") => hold("n", n, now),
            [a, b] => words::number(&format!("{}-{}", a.low, b.low)).map(Held::Number),
            _ => None,
        },
        "day" => {
            let low: Vec<&str> = words.iter().map(|w| w.low.as_str()).collect();
            when::day_only(&low, now).map(Held::Day)
        }
        "date" => {
            let low: Vec<&str> = words.iter().map(|w| w.low.as_str()).collect();
            when::date_said(&low, now.date()).map(Held::Date)
        }
        "time" => {
            let low: Vec<&str> = words.iter().map(|w| w.low.as_str()).collect();
            when::time_said(&low).map(Held::Time)
        }
        "a" | "b" => match words {
            [w] => crate::sum::Dec::parse(&w.low).map(Held::Dec),
            _ => None,
        },
        "p" => match words {
            [w] => crate::sum::Dec::parse_percent(&w.low).map(Held::Dec),
            _ => None,
        },
        _ => free(words).map(Held::Text),
    }
}

/// Words that begin another order. "add milk to my list and send it to Ravi" is two, and the second
/// is not what this crate can do, so none of it is done here.
const ORDERS: [&str; 33] = [
    "add", "ask", "book", "buy", "call", "cancel", "change", "check", "close", "copy", "create", "delete", "email",
    "find", "make", "message", "move", "open", "order", "pay", "play", "put", "read", "remind", "remove", "rename",
    "save", "send", "set", "share", "show", "tell", "write",
];

/// Free words, when they are only that.
fn free(words: &[Word]) -> Option<String> {
    let low = |i: usize| words[i].low.trim_end_matches([',', ';', ':']);
    let last = words.len() - 1;
    // Cut in the middle of a phrase, or not a statement.
    if matches!(low(0), "and" | "or" | "then" | "of" | "to" | "at" | "on" | "for" | "not" | "but")
        || matches!(low(last), "and" | "or" | "then" | "of" | "to" | "at" | "on" | "for" | "in" | "with" | "the" | "a" | "my")
        || words.iter().any(|w| w.low.contains('?'))
    {
        return None;
    }
    for i in 0..words.len() {
        // Something the sentence points back to, which only the conversation knows.
        if words.len() == 1 && matches!(low(i), "it" | "that" | "this" | "them" | "those" | "these" | "everything" | "all") {
            return None;
        }
        // The next word after a joint, past any "then" or "also", begins an order.
        let joint = matches!(low(i), "and" | "then" | "but") || words[i].low.ends_with([',', ';']);
        if joint {
            let next = (i + 1..words.len()).map(low).find(|w| !matches!(*w, "and" | "then" | "also" | "please"));
            if next.is_some_and(|w| ORDERS.contains(&w)) {
                return None;
            }
        }
    }
    let text = words.iter().map(|w| w.raw.as_str()).collect::<Vec<_>>().join(" ");
    let quotes: &[char] = &['"', '\u{201c}', '\u{201d}'];
    let text = text.trim_matches(quotes).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(pattern: &'static str, said: &str) -> Vec<Fit> {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(10, 0, 0).unwrap();
        fits(pattern, &words::split(said).unwrap(), now)
    }

    #[test]
    fn a_sentence_fits_whole_or_not_at_all() {
        let p = "add {text} to [my|the] {note} list|note";
        let got = fit(p, "Add Oat milk to my shopping list");
        assert_eq!(got.len(), 2, "with `my` as a word of the phrase, and as part of the name");
        let best = got.iter().max_by_key(|f| f.named).unwrap();
        assert_eq!((best.text("text"), best.text("note"), best.named), ("Oat milk", "shopping", 4));
        assert!(fit(p, "add milk to my shopping list and email it to Ravi").is_empty());
        assert!(fit(p, "please do not add milk to my shopping list").is_empty());
        assert!(fit(p, "add milk to my shopping").is_empty());
    }

    #[test]
    fn a_second_order_inside_free_words_is_seen_and_a_plain_and_is_not() {
        let p = "new note {title}";
        assert!(fit(p, "new note Plans and send it to Dana").is_empty());
        assert!(fit(p, "new note Plans, then delete the old one").is_empty());
        assert!(fit(p, "new note Plans; also share it").is_empty());
        assert_eq!(fit(p, "new note Salt and pepper")[0].text("title"), "Salt and pepper");
        assert_eq!(fit(p, "new note \"Call list\"")[0].text("title"), "Call list");
        assert!(fit(p, "new note that").is_empty());
        assert!(fit(p, "new note why?").is_empty());
    }

    #[test]
    fn numbers_in_one_word_or_two() {
        for s in ["volume 45", "volume 45%", "volume forty five", "volume forty-five", "volume 45 percent", "volume forty five percent"] {
            assert_eq!(fit("volume {n}", s)[0].number("n"), Some(45), "{s}");
        }
        assert!(fit("volume {n}", "volume 45 50").is_empty());
        assert!(fit("volume {n}", "volume 145").is_empty());
        assert!(fit("volume {n}", "volume percent").is_empty());
    }
}
