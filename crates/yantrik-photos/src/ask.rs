//! What a typed question matches in this slice: a picture's file name, its folder, and day words
//! ("december", "9 dec", "2026-12-09", "2026", "screenshot"). Every match says why.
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
    Day,
}

/// "its name", "its folder", "the day": the reasons as the tile says them.
pub fn why_text(why: &[Why]) -> String {
    let parts: Vec<&str> = why
        .iter()
        .map(|w| match w {
            Why::Name => "its name",
            Why::Folder => "its folder",
            Why::Day => "the day",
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
    let tokens: Vec<String> = text
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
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
            asked.words.push(t.to_string());
            1
        };
        i += used;
    }
    asked
}

/// Why this picture answers the question, or `None` when it does not. `name` is the file's name,
/// `folder` the name of the folder it is in, `source` the words that say where it came from.
pub fn matches(asked: &Asked, name: &str, folder: &str, source: &str, date: NaiveDate) -> Option<Vec<Why>> {
    if asked.is_empty() {
        return None;
    }
    let (name, folder, source) = (name.to_lowercase(), folder.to_lowercase(), source.to_lowercase());
    let mut why = Vec::new();
    for w in &asked.words {
        if name.contains(w.as_str()) {
            why.push(Why::Name);
        } else if folder.contains(w.as_str()) || source.contains(w.as_str()) {
            why.push(Why::Folder);
        } else {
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
        assert_eq!(why_text(&[Why::Name, Why::Day]), "its name and the day");
        assert_eq!(why_text(&[Why::Folder]), "its folder");
    }

    #[test]
    fn the_answer_has_the_count() {
        assert_eq!(answer(14, " pump "), "14 pictures match \u{201c}pump\u{201d}");
        assert_eq!(answer(1, "a"), "1 picture matches \u{201c}a\u{201d}");
        assert_eq!(answer(0, "a"), "No picture matches \u{201c}a\u{201d}");
    }
}
