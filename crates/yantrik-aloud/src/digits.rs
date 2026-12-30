//! Numbers: digits of every script as `0`-`9`, number words, and the one rule for a run of digits.
//!
//! A run is digits with at most three signs that are not letters between them; white space and a sign repeated count as one sign (space,
//! line end, comma, slash, dot, dash, underscore, colon, anything). Real dates and times are taken out first, amounts are not.
//! Twelve digits or more in one run, or the shape 3-2-4 (a social security number), is a secret; a run of years (1900 to 2099) is not.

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

fn number(s: &str) -> Option<u32> {
    if all_digits(s) { s.parse().ok() } else { None }
}

/// `9:30`, `21:15:00`, `9:15pm`, and a range of two (`10:00-11:30`): the hour under 24, the minutes and seconds under 60.
fn is_time(t: &str) -> bool {
    let one = |t: &str| {
        let t = t.strip_suffix("pm").or_else(|| t.strip_suffix("am")).unwrap_or(t);
        let parts: Vec<&str> = t.split(':').collect();
        let fits = |p: &str, most: u32, long: usize| p.len() <= long && number(p).is_some_and(|n| n < most);
        (2..=3).contains(&parts.len()) && fits(parts[0], 24, 2) && parts[1..].iter().all(|p| p.len() == 2 && fits(p, 60, 2))
    };
    t.split(['-', '\u{2013}']).count() <= 2 && t.split(['-', '\u{2013}']).all(one)
}

/// `2026-12-29`, `29.12.2026`, `12/29/26`: three numbers, the month 1 to 12 and the day 1 to 31 (in either order, but the year first is
/// year, month, day), and a year of two or four digits.
fn is_date(t: &str) -> bool {
    let parts: Vec<&str> = t.split(['-', '/', '.']).collect();
    let [a, b, c] = parts[..] else { return false };
    let (Some(x), Some(y), Some(z)) = (number(a), number(b), number(c)) else { return false };
    let month_day = |m: u32, d: u32| (1..=12).contains(&m) && (1..=31).contains(&d);
    if a.len() == 4 {
        return b.len() <= 2 && c.len() <= 2 && month_day(y, z);
    }
    a.len() <= 2 && b.len() <= 2 && matches!(c.len(), 2 | 4) && (month_day(x, y) || month_day(y, x))
}

/// The folded text with every real date and time said as one letter (a letter ends a run). Amounts stay.
fn without_dates_and_times(text: &str) -> String {
    let edge = |c: char| matches!(c, '(' | ')' | '[' | ']' | '"' | '\'' | '.' | ',' | ';' | ':' | '!' | '?');
    let words: Vec<&str> = text.split_whitespace().map(|w| if is_time(w.trim_matches(edge)) || is_date(w.trim_matches(edge)) { "x" } else { w }).collect();
    words.join(" ")
}

/// One run: how long each group of digits is, and the signs that stood before it.
struct Run(Vec<(usize, String, String)>);

impl Run {
    fn digits(&self) -> usize {
        self.0.iter().map(|g| g.0).sum()
    }

    /// Two groups or more, each a year from 1900 to 2099 ("In 2023, 2024, 2025 it grew."): no card.
    fn is_years(&self) -> bool {
        self.0.len() >= 2 && self.0.iter().all(|g| g.0 == 4 && (1900..=2099).contains(&g.2.parse::<u32>().unwrap_or(0)))
    }

    /// The shape 3-2-4 anywhere in it, the two joins the same single sign.
    fn is_shaped_like_a_social_security_number(&self) -> bool {
        self.0.windows(3).any(|w| (w[0].0, w[1].0, w[2].0) == (3, 2, 4) && w[1].1 == w[2].1 && w[1].1.chars().count() == 1)
    }
}

/// The runs of a folded text (digits of every script as `0`-`9`): digits with at most three signs between two groups; white space and a
/// sign repeated count as one sign, and a letter ends a run.
fn runs(text: &str) -> Vec<Run> {
    let (mut out, mut groups): (Vec<Run>, Vec<(usize, String, String)>) = (Vec::new(), Vec::new());
    let (mut sep, mut signs, mut last) = (String::new(), 0, None::<char>);
    for c in text.chars() {
        if c.is_ascii_digit() {
            match groups.last_mut() {
                Some(g) if sep.is_empty() => {
                    g.0 += 1;
                    g.2.push(c);
                }
                Some(_) if signs > 3 => {
                    out.push(Run(std::mem::take(&mut groups)));
                    groups.push((1, String::new(), c.to_string()));
                }
                _ => groups.push((1, std::mem::take(&mut sep), c.to_string())),
            }
            (sep, signs, last) = (String::new(), 0, None);
        } else if c.is_alphanumeric() {
            if !groups.is_empty() {
                out.push(Run(std::mem::take(&mut groups)));
            }
            (sep, signs, last) = (String::new(), 0, None);
        } else if !groups.is_empty() {
            let same = last.is_some_and(|l| l == c || (l.is_whitespace() && c.is_whitespace()));
            signs += usize::from(!same);
            sep.push(c);
            last = Some(c);
        }
    }
    if !groups.is_empty() {
        out.push(Run(groups));
    }
    out
}

/// Twelve digits or more in a run, or the shape 3-2-4 in one, once the real dates and times are taken out.
pub fn has_a_long_run(text: &str) -> bool {
    runs(&without_dates_and_times(text)).iter().any(|r| (r.digits() >= 12 && !r.is_years()) || r.is_shaped_like_a_social_security_number())
}

/// Three digits or more in one run, a word of letters and digits, or two number words in a row. Nothing is taken out first.
pub fn holds_a_value(text: &str) -> bool {
    let mixed = text.split_whitespace().any(|w| w.chars().count() >= 3 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(char::is_alphabetic));
    mixed || words_in_a_row(text) >= 2 || runs(text).iter().any(|r| r.digits() >= 3)
}

/// Three digits or more in one run, singles in a row included (`4 8 2 1`), once the real dates and times are taken out: `alarm at 7:30` is a time.
pub fn has_three_digits(text: &str) -> bool {
    runs(&without_dates_and_times(text)).iter().any(|r| r.digits() >= 3)
}
