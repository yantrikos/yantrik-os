//! A sentence as words: lower case to compare, as typed to keep.

/// One word: `low` is compared, `raw` is what goes into a note or a title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub low: String,
    pub raw: String,
}

/// The longest sentence looked at. A longer one is a request for a mind, not a command.
const MAX_CHARS: usize = 200;

/// The words of `text`, or `None` when it is not one plain sentence: empty, long, or of several
/// lines. A final `.` or `!` goes; a question mark stays on its word and so matches nothing.
pub fn split(text: &str) -> Option<Vec<Word>> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_CHARS || text.chars().any(|c| c.is_control()) {
        return None;
    }
    let text = text.trim_end_matches(['.', '!']);
    let mut words: Vec<Word> = text
        .split_whitespace()
        .map(|raw| Word { low: raw.to_lowercase().replace('\u{2019}', "'"), raw: raw.to_string() })
        .collect();
    // Said to someone, and politely.
    let heads: [&[&str]; 8] = [
        &["hey", "yantrik"], &["ok", "yantrik"], &["yantrik"], &["please"], &["can", "you"], &["could", "you"],
        &["can", "you", "please"], &["could", "you", "please"],
    ];
    loop {
        let longest = heads
            .iter()
            .filter(|h| words.len() > h.len() && h.iter().zip(&words).all(|(a, w)| w.low.trim_end_matches(',') == *a))
            .map(|h| h.len())
            .max();
        match longest {
            Some(n) => drop(words.drain(..n)),
            None => break,
        }
    }
    if words.len() > 1 && words.last().is_some_and(|w| w.low == "please") {
        words.pop();
        if let Some(last) = words.last_mut() {
            last.low = last.low.trim_end_matches(',').into();
            last.raw = last.raw.trim_end_matches(',').into();
        }
    }
    (!words.is_empty()).then_some(words)
}

/// A whole number, in digits or in words, 0 to 100.
pub fn number(word: &str) -> Option<i64> {
    let word = word.trim_end_matches('%');
    if !word.is_empty() && word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit()) {
        return word.parse().ok().filter(|n| *n <= 100);
    }
    const ONES: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    if let Some(n) = ONES.iter().position(|w| *w == word) {
        return Some(n as i64);
    }
    if word == "hundred" {
        return Some(100);
    }
    let (ten, one) = word.split_once('-').map_or((word, None), |(t, o)| (t, Some(o)));
    let t = (TENS.iter().position(|w| *w == ten)? as i64 + 2) * 10;
    match one {
        None => Some(t),
        Some(o) => ONES[1..10].iter().position(|w| *w == o).map(|n| t + n as i64 + 1),
    }
}

/// A name as it is compared: lower case, letters and digits only, one space between words.
pub fn key(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Which of `names` was meant.
#[derive(Debug, PartialEq, Eq)]
pub enum Pick {
    One(usize),
    /// Several fit; the person is asked.
    Several(Vec<usize>),
    None,
}

/// The name said, among the names there are: the same name, or else the only one that holds every
/// word said. Never the nearest: a name that is not there is not there.
pub fn pick(said: &str, names: &[&str]) -> Pick {
    let said = key(said);
    if said.is_empty() {
        return Pick::None;
    }
    let keys: Vec<String> = names.iter().map(|n| key(n)).collect();
    let some = |hits: Vec<usize>| match hits.len() {
        0 => None,
        1 => Some(Pick::One(hits[0])),
        _ => Some(Pick::Several(hits)),
    };
    let same: Vec<usize> = (0..keys.len()).filter(|i| keys[*i] == said).collect();
    let holds: Vec<usize> = (0..keys.len())
        .filter(|i| said.split(' ').all(|w| keys[*i].split(' ').any(|k| k == w)))
        .collect();
    some(same).or_else(|| some(holds)).unwrap_or(Pick::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_loses_its_manners_and_keeps_its_words() {
        let low = |s: &str| split(s).map(|w| w.iter().map(|w| w.low.clone()).collect::<Vec<_>>().join(" "));
        assert_eq!(low("Hey Yantrik, could you please open Notes.").as_deref(), Some("open notes"));
        assert_eq!(low("Volume thirty, please!").as_deref(), Some("volume thirty"));
        assert_eq!(low("please").as_deref(), Some("please"));
        assert_eq!(low("two\nlines"), None);
        assert_eq!(low(&"a".repeat(201)), None);
        assert_eq!(split("Add Oat Milk").unwrap()[1].raw, "Oat");
    }

    #[test]
    fn numbers() {
        for (w, n) in [("30", 30), ("30%", 30), ("thirty", 30), ("forty-five", 45), ("zero", 0), ("100", 100)] {
            assert_eq!(number(w), Some(n), "{w}");
        }
        for w in ["101", "-5", "3.5", "thirty-", "dozen", "", "%", "0030"] {
            assert_eq!(number(w), None, "{w}");
        }
    }

    #[test]
    fn a_name_is_the_same_or_the_only_one_that_holds_it_and_never_the_nearest() {
        let names = ["Shopping list", "Shopping for Dana", "Trip", "trip", "Müller & Co"];
        assert_eq!(pick("shopping list", &names), Pick::One(0));
        assert_eq!(pick("dana", &names), Pick::One(1));
        assert_eq!(pick("shopping", &names), Pick::Several(vec![0, 1]));
        assert_eq!(pick("trip", &names), Pick::Several(vec![2, 3]));
        assert_eq!(pick("müller co", &names), Pick::One(4));
        assert_eq!(pick("shoping list", &names), Pick::None);
        assert_eq!(pick("&", &names), Pick::None);
    }
}
