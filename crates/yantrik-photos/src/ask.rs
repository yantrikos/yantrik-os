//! What a typed question matches in this slice: a picture's file name, its folder, and day words
//! ("december", "9 dec", "2026-12-09", "2026", "screenshot"). Every match says why.
//!
//! The words read in a picture (`texts`) are a fourth place a word may be found: the caller looks
//! them up in the index (prefix match) and says, for each word, whether this picture has it.
//!
//! Every word of the question must be found; a picture matches when each is in its name, or in
//! its folder (the name of the folder it is in, and where it came from), and the day, if the
//! question names one, is the picture's day.

use chrono::{Datelike, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Year(i32),
    Month { year: Option<i32>, month: u32 },
    Date { year: Option<i32>, month: u32, day: u32 },
    Exact(NaiveDate),
}

impl Day {
    pub fn holds(&self, d: NaiveDate) -> bool {
        match *self {
            Day::Year(y) => d.year() == y,
            Day::Month { year, month } => d.month() == month && year.is_none_or(|y| d.year() == y),
            Day::Date { year, month, day } => d.month() == month && d.day() == day && year.is_none_or(|y| d.year() == y),
            Day::Exact(e) => d == e,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asked {
    /// Lower case.
    pub words: Vec<String>,
    /// The same words as they were typed (same order), for what is said back.
    pub typed: Vec<String>,
    pub day: Option<Day>,
}

impl Asked {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.day.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    Name,
    Folder,
    /// The word at this position of [`Asked::words`] is in the words read in the picture.
    Word(usize),
    Day,
}

/// The most words of a question that are looked for, and the most characters of each. The rest
/// are dropped, so a long question costs no more than a short one (and a mind's `search` takes
/// any text).
pub const MOST_WORDS: usize = 8;
pub const MOST_WORD_CHARS: usize = 64;

/// "its name", "its folder", "the word “pump”", "the day": the reasons as the tile says them. Of
/// the words found in the picture's own words only the first is said.
pub fn why_text(why: &[Why], asked: &Asked) -> String {
    let mut said_word = false;
    let parts: Vec<String> = why
        .iter()
        .filter_map(|w| match w {
            Why::Name => Some("its name".to_string()),
            Why::Folder => Some("its folder".to_string()),
            Why::Word(i) if !said_word => {
                said_word = true;
                Some(format!("the word \u{201c}{}\u{201d}", asked.typed.get(*i).or(asked.words.get(*i)).map_or("", String::as_str)))
            }
            Why::Word(_) => None,
            Why::Day => Some("the day".to_string()),
        })
        .collect();
    parts.join(" and ")
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month_of(word: &str) -> Option<u32> {
    if word.len() < 3 {
        return None;
    }
    MONTHS.iter().position(|m| *m == word || (word.len() == 3 && m.starts_with(word)) || (word == "sept" && *m == "september")).map(|i| i as u32 + 1)
}

fn year_of(word: &str) -> Option<i32> {
    (word.len() == 4).then(|| word.parse::<i32>().ok()).flatten().filter(|y| (1990..=2100).contains(y))
}

fn day_of(word: &str) -> Option<u32> {
    word.parse::<u32>().ok().filter(|d| (1..=31).contains(d) && word.len() <= 2)
}

pub fn parse(text: &str) -> Asked {
    let typed_tokens: Vec<&str> = text.split_whitespace().map(|t| t.trim_matches(|c: char| !c.is_alphanumeric())).filter(|t| !t.is_empty()).collect();
    let tokens: Vec<String> = typed_tokens.iter().map(|t| t.to_lowercase()).collect();
    let mut asked = Asked::default();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        let next = tokens.get(i + 1).map(String::as_str);
        let after = tokens.get(i + 2).map(String::as_str);
        let take = |day: Day, used: usize, asked: &mut Asked| {
            if asked.day.is_none() {
                asked.day = Some(day);
            }
            used
        };
        let used = if let Some(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d").ok().filter(|_| t.len() == 10) {
            take(Day::Exact(d), 1, &mut asked)
        } else if let (Some(day), Some(month)) = (day_of(t), next.and_then(month_of)) {
            let year = after.and_then(year_of);
            take(Day::Date { year, month, day }, if year.is_some() { 3 } else { 2 }, &mut asked)
        } else if let (Some(month), Some(day)) = (month_of(t), next.and_then(day_of)) {
            let year = after.and_then(year_of);
            take(Day::Date { year, month, day }, if year.is_some() { 3 } else { 2 }, &mut asked)
        } else if let Some(month) = month_of(t) {
            let year = next.and_then(year_of);
            take(Day::Month { year, month }, if year.is_some() { 2 } else { 1 }, &mut asked)
        } else if let Some(y) = year_of(t) {
            take(Day::Year(y), 1, &mut asked)
        } else {
            let word: String = t.chars().take(MOST_WORD_CHARS).collect();
            if asked.words.len() < MOST_WORDS && !asked.words.contains(&word) {
                asked.words.push(word);
                asked.typed.push(typed_tokens[i].chars().take(MOST_WORD_CHARS).collect());
            }
            1
        };
        i += used;
    }
    asked
}

/// Why this picture answers the question, or `None` when it does not. `name` is the file's name,
/// `folder` the name of the folder it is in, `source` the words that say where it came from.
pub fn matches(asked: &Asked, name: &str, folder: &str, source: &str, date: NaiveDate) -> Option<Vec<Why>> {
    matches_with_words(asked, name, folder, source, date, &[])
}

/// As [`matches`], and `in_words[i]` says whether the picture's own words (the ones read in it)
/// have a word that the question's word `i` begins. A word may be found in more than one place;
/// every place is a reason.
pub fn matches_with_words(asked: &Asked, name: &str, folder: &str, source: &str, date: NaiveDate, in_words: &[bool]) -> Option<Vec<Why>> {
    if asked.is_empty() {
        return None;
    }
    let (name, folder, source) = (name.to_lowercase(), folder.to_lowercase(), source.to_lowercase());
    let mut why = Vec::new();
    for (i, w) in asked.words.iter().enumerate() {
        let before = why.len();
        if name.contains(w.as_str()) {
            why.push(Why::Name);
        }
        if folder.contains(w.as_str()) || source.contains(w.as_str()) {
            why.push(Why::Folder);
        }
        if in_words.get(i).copied().unwrap_or(false) {
            why.push(Why::Word(i));
        }
        if why.len() == before {
            return None;
        }
    }
    if let Some(day) = asked.day {
        if !day.holds(date) {
            return None;
        }
        why.push(Why::Day);
    }
    why.sort();
    why.dedup();
    Some(why)
}

/// One sentence with the count.
pub fn answer(count: usize, text: &str) -> String {
    let text = text.trim();
    match count {
        0 => format!("No picture matches \u{201c}{text}\u{201d}"),
        1 => format!("1 picture matches \u{201c}{text}\u{201d}"),
        n => format!("{n} pictures match \u{201c}{text}\u{201d}"),
    }
}

/// The sentence for a question whose answer holds pictures found by their own words: the count,
/// then how many were found for each reason ("9 pictures: the word “pump” is in 6 of them, and 3
/// are from that day"). A picture found for several reasons is counted under each. When no picture
/// was found by its words the sentence is [`answer`]'s, as it always was.
pub fn answer_by(text: &str, asked: &Asked, hits: &[Vec<Why>]) -> String {
    let n = hits.len();
    if !hits.iter().flatten().any(|w| matches!(w, Why::Word(_))) {
        return answer(n, text);
    }
    let count = |reason: Why| hits.iter().filter(|h| h.contains(&reason)).count();
    let of = |k: usize| match (n, k) {
        (1, _) => "it".to_string(),
        (n, k) if k == n => "all of them".to_string(),
        (_, k) => format!("{k} of them"),
    };
    let mut parts = Vec::new();
    for (i, typed) in asked.typed.iter().enumerate() {
        let k = count(Why::Word(i));
        if k > 0 {
            parts.push(format!("the word \u{201c}{typed}\u{201d} is in {}", of(k)));
        }
    }
    for (reason, said) in [(Why::Name, "the name"), (Why::Folder, "the folder")] {
        let k = count(reason);
        if k > 0 {
            parts.push(format!("{said} matches in {}", of(k)));
        }
    }
    let k = count(Why::Day);
    if k > 0 {
        parts.push(match (n, k) {
            (1, _) => "it is from that day".to_string(),
            (n, k) if k == n => "all are from that day".to_string(),
            (_, k) => format!("{k} are from that day"),
        });
    }
    let noun = if n == 1 { "picture" } else { "pictures" };
    let last = parts.pop().unwrap_or_default();
    let said = if parts.is_empty() { last } else { format!("{}, and {last}", parts.join(", ")) };
    format!("{n} {noun}: {said}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn day_words_are_read() {
        assert_eq!(parse("december").day, Some(Day::Month { year: None, month: 12 }));
        assert_eq!(parse("Dec 2025").day, Some(Day::Month { year: Some(2025), month: 12 }));
        assert_eq!(parse("9 dec").day, Some(Day::Date { year: None, month: 12, day: 9 }));
        assert_eq!(parse("dec 9").day, Some(Day::Date { year: None, month: 12, day: 9 }));
        assert_eq!(parse("9 december 2025").day, Some(Day::Date { year: Some(2025), month: 12, day: 9 }));
        assert_eq!(parse("2026-12-09").day, Some(Day::Exact(d(2026, 12, 9))));
        assert_eq!(parse("2026").day, Some(Day::Year(2026)));
        assert_eq!(parse("pump 2 may").words, ["pump"]);
        assert_eq!(parse("screenshot").words, ["screenshot"]);
        assert!(parse("  ,, ").is_empty());
        assert_eq!(parse("ma").day, None, "too short to be a month");
        assert_eq!(parse("mayor").words, ["mayor"]);
    }

    #[test]
    fn a_match_says_why() {
        let q = |t: &str| parse(t);
        let m = |t: &str, name: &str, folder: &str, src: &str, date| matches(&q(t), name, folder, src, date);
        let day = d(2026, 12, 9);
        assert_eq!(m("pump", "Pump-room.JPG", "trip", "From trip", day), Some(vec![Why::Name]));
        assert_eq!(m("trip", "a.jpg", "Trip", "From Trip", day), Some(vec![Why::Folder]));
        assert_eq!(m("screenshot", "a.png", "Pictures", "A screenshot", day), Some(vec![Why::Folder]));
        assert_eq!(m("december", "a.jpg", "x", "From x", day), Some(vec![Why::Day]));
        assert_eq!(m("9 dec", "a.jpg", "x", "From x", d(2026, 12, 10)), None);
        assert_eq!(m("pump 2026-12-09", "pump.jpg", "x", "From x", day), Some(vec![Why::Name, Why::Day]));
        assert_eq!(m("pump trip", "pump.jpg", "x", "From x", day), None, "every word must be found");
        assert_eq!(m("", "a", "b", "c", day), None);
        let a = parse("x");
        assert_eq!(why_text(&[Why::Name, Why::Day], &a), "its name and the day");
        assert_eq!(why_text(&[Why::Folder], &a), "its folder");
    }

    #[test]
    fn a_word_in_the_picture_is_a_reason_as_typed() {
        let asked = parse("Pump");
        let day = d(2026, 12, 9);
        let found = matches_with_words(&asked, "scan.png", "x", "From x", day, &[true]).expect("found by its words");
        assert_eq!(found, [Why::Word(0)]);
        assert_eq!(why_text(&found, &asked), "the word \u{201c}Pump\u{201d}");
        assert_eq!(matches_with_words(&asked, "scan.png", "x", "From x", day, &[false]), None);
        // Found in its name too: both are reasons, and the tile says both.
        let both = matches_with_words(&asked, "pump.png", "x", "From x", day, &[true]).unwrap();
        assert_eq!(why_text(&both, &asked), "its name and the word \u{201c}Pump\u{201d}");
    }

    #[test]
    fn every_word_must_be_found_somewhere_and_a_day_too() {
        let asked = parse("pump invoice 9 dec");
        let day = d(2026, 12, 9);
        // "pump" in the words, "invoice" in the name.
        let why = matches_with_words(&asked, "invoice.png", "x", "From x", day, &[true, false]).unwrap();
        assert_eq!(why, [Why::Name, Why::Word(0), Why::Day]);
        assert_eq!(matches_with_words(&asked, "invoice.png", "x", "From x", day, &[false, false]), None, "pump is nowhere");
        assert_eq!(matches_with_words(&asked, "invoice.png", "x", "From x", d(2026, 12, 10), &[true, false]), None, "not that day");
        // Of two words in the picture the tile says the first.
        let two = parse("pump diesel");
        let w = matches_with_words(&two, "a.png", "x", "From x", day, &[true, true]).unwrap();
        assert_eq!(why_text(&w, &two), "the word \u{201c}pump\u{201d}");
    }

    #[test]
    fn the_sentence_counts_by_reason() {
        let asked = parse("Pump");
        let by_word = vec![Why::Word(0)];
        let by_name = vec![Why::Name];
        let mut hits: Vec<Vec<Why>> = vec![by_word.clone(); 6];
        hits.extend(vec![by_name.clone(); 3]);
        assert_eq!(answer_by("Pump", &asked, &hits), "9 pictures: the word \u{201c}Pump\u{201d} is in 6 of them, and the name matches in 3 of them");
        let day = parse("pump 9 dec");
        let mut hits = vec![vec![Why::Word(0), Why::Day]; 6];
        hits.extend(vec![vec![Why::Name, Why::Day]; 3]);
        assert_eq!(
            answer_by("pump 9 dec", &day, &hits),
            "9 pictures: the word \u{201c}pump\u{201d} is in 6 of them, the name matches in 3 of them, and all are from that day"
        );
        assert_eq!(answer_by("pump", &asked, std::slice::from_ref(&by_word)), "1 picture: the word \u{201c}Pump\u{201d} is in it");
        assert_eq!(answer_by("pump", &asked, &[by_word.clone(), by_word]), "2 pictures: the word \u{201c}Pump\u{201d} is in all of them");
        // No picture found by its words: the sentence it always was.
        assert_eq!(answer_by("pump", &asked, &[by_name.clone(), by_name]), "2 pictures match \u{201c}pump\u{201d}");
        assert_eq!(answer_by("pump", &asked, &[]), "No picture matches \u{201c}pump\u{201d}");
    }

    #[test]
    fn a_long_question_is_at_most_eight_distinct_words_of_at_most_sixty_four_characters() {
        let long = (0..10_000).map(|i| format!("w{}", i % 500)).collect::<Vec<_>>().join(" ");
        let asked = parse(&long);
        assert_eq!(asked.words.len(), MOST_WORDS);
        assert_eq!(asked.typed.len(), MOST_WORDS);
        assert_eq!(asked.words, ["w0", "w1", "w2", "w3", "w4", "w5", "w6", "w7"]);
        let wide = parse(&"x".repeat(10_000));
        assert_eq!(wide.words[0].chars().count(), MOST_WORD_CHARS);
        // The one-letter words of a 10,000-character question are one word.
        assert_eq!(parse(&"a ".repeat(5_000)).words, ["a"]);
        // What is dropped is not in the sentence.
        let hits = vec![vec![Why::Word(0)]];
        assert!(!answer_by(&long, &asked, &hits).contains("w9"));
    }

    #[test]
    fn the_answer_has_the_count() {
        assert_eq!(answer(14, " pump "), "14 pictures match \u{201c}pump\u{201d}");
        assert_eq!(answer(1, "a"), "1 picture matches \u{201c}a\u{201d}");
        assert_eq!(answer(0, "a"), "No picture matches \u{201c}a\u{201d}");
    }
}
