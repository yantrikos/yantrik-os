//! Numbers: digits of every script as `0`-`9`, number words, and the one rule for a run of digits.
//!
//! A run is digits with at most three signs that are not letters between them (space, line end, comma, slash, dot, dash, underscore,
//! colon, anything). Dates, times and amounts of money or measure are taken out first. Twelve digits or more in one run, or the shape
//! 3-2-4 (a social security number), is a secret.

/// The code point of the zero of each script that has digits of its own (Arabic-Indic, Devanagari, Thai, full width, ...).
const ZEROS: &[u32] = &[
    0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810,
    0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
];

/// The text with every digit written as `0`-`9`.
pub fn ascii_digits(s: &str) -> String {
    let value = |c: char| ZEROS.iter().find(|z| (**z..**z + 10).contains(&(c as u32))).map(|z| c as u32 - z);
    s.chars().map(|c| if c.is_ascii_digit() { c } else { value(c).and_then(|d| char::from_digit(d, 10)).unwrap_or(c) }).collect()
}

/// Number words in English, German and Spanish, accents folded (`fünf` is `funf`). Other languages are not listed: they are not checked.
const WORDS: &[&str] = &[
    "zero", "oh", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
    "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "double", "triple",
    "null", "eins", "zwei", "drei", "vier", "funf", "sechs", "sieben", "acht", "neun", "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete",
    "ocho", "nueve",
];

/// The most number words that stand one after the other (separated by anything that is not a letter or digit) in a folded lower-case text.
pub fn words_in_a_row(text: &str) -> usize {
    let (mut run, mut best) = (0, 0);
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        run = if WORDS.contains(&word) { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `9:30`, `21:15:00`, `9:15pm`, and a range of two (`10:00-11:30`).
fn is_time(t: &str) -> bool {
    let one = |t: &str| {
        let t = t.strip_suffix("pm").or_else(|| t.strip_suffix("am")).unwrap_or(t);
        let parts: Vec<&str> = t.split(':').collect();
        (2..=3).contains(&parts.len()) && parts.iter().all(|p| all_digits(p) && p.len() <= 2)
    };
    t.split(['-', '\u{2013}']).count() <= 2 && t.split(['-', '\u{2013}']).all(one)
}

/// `2026-12-29`, `29.12.2026`, `12/29/26`: three numbers of one or two digits, one of them of four or none.
fn is_date(t: &str) -> bool {
    let parts: Vec<&str> = t.split(['-', '/', '.']).collect();
    parts.len() == 3 && parts.iter().all(|p| all_digits(p) && matches!(p.len(), 1 | 2 | 4)) && parts.iter().filter(|p| p.len() == 4).count() <= 1
}

/// An amount of money or measure: a currency sign in front, a percent sign behind.
fn is_amount(t: &str) -> bool {
    (t.starts_with(['$', '\u{20ac}', '\u{a3}', '\u{a5}', '\u{20b9}']) || t.ends_with('%')) && t.chars().any(|c| c.is_ascii_digit())
}

/// The text of a folded sentence with every date, time and amount said as one letter (a letter ends a run).
pub fn without_dates_and_amounts(text: &str) -> String {
    let edge = |c: char| matches!(c, '(' | ')' | '[' | ']' | '"' | '\'' | '.' | ',' | ';' | ':' | '!' | '?');
    let words: Vec<&str> = text.split_whitespace().map(|w| if is_time(w.trim_matches(edge)) || is_date(w.trim_matches(edge)) || is_amount(w.trim_matches(edge)) { "x" } else { w }).collect();
    words.join(" ")
}

/// A run of twelve digits or more, or of the shape 3-2-4, in a folded text (digits of every script as `0`-`9`).
pub fn has_a_long_run(text: &str) -> bool {
    let (mut groups, mut seps): (Vec<usize>, usize) = (Vec::new(), 0);
    let found = |g: &[usize]| g.iter().sum::<usize>() >= 12 || g == [3, 2, 4];
    for c in ascii_digits(&without_dates_and_amounts(text)).chars() {
        if c.is_ascii_digit() {
            if !groups.is_empty() && seps > 3 {
                if found(&groups) {
                    return true;
                }
                groups.clear();
            }
            if groups.is_empty() || seps > 0 {
                groups.push(0);
            }
            if let Some(last) = groups.last_mut() {
                *last += 1;
            }
            seps = 0;
        } else if c.is_alphanumeric() {
            if found(&groups) {
                return true;
            }
            groups.clear();
        } else {
            seps += 1;
        }
    }
    found(&groups)
}
