//! What a voice stumbles on, said as a person says it: times ("09:00" is "nine o'clock"), days and months written short ("Wed 30 Dec"),
//! units, signs ("−5 °C", "m²", "≥", "CO₂"), "~", "e.g." and arrows. Only a real formula is left out (a word with `/`, `^`, `=` or `_` and
//! a sign no voice can say, with its bracket), and then [`say`] tells it, so that the screen is named. English only: a small count of
//! common words decides, and any other language goes to the voice unchanged.

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen",
    "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 6] = ["", "", "twenty", "thirty", "forty", "fifty"];

/// 0 to 59 in words.
fn num(n: u32) -> String {
    match n {
        0..=19 => ONES[n as usize].to_string(),
        _ if n.is_multiple_of(10) => TENS[(n / 10) as usize].to_string(),
        _ => format!("{}-{}", TENS[(n / 10) as usize], ONES[(n % 10) as usize]),
    }
}

const WEEKDAYS: [(&str, &str); 7] =
    [("mon", "Monday"), ("tue", "Tuesday"), ("wed", "Wednesday"), ("thu", "Thursday"), ("fri", "Friday"), ("sat", "Saturday"), ("sun", "Sunday")];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

const UNITS: &[(&str, &str)] = &[
    ("\u{b0}C", "degrees Celsius"), ("\u{2103}", "degrees Celsius"), ("\u{b0}F", "degrees Fahrenheit"), ("\u{2109}", "degrees Fahrenheit"), ("\u{b0}", "degrees"),
    ("m/s\u{b2}", "metres per second squared"), ("km/h", "kilometres per hour"), ("kmh", "kilometres per hour"), ("kph", "kilometres per hour"), ("mph", "miles per hour"), ("m/s", "metres per second"),
    ("GB", "gigabytes"), ("MB", "megabytes"), ("KB", "kilobytes"), ("kB", "kilobytes"), ("TB", "terabytes"), ("GHz", "gigahertz"), ("MHz", "megahertz"),
    ("m\u{b2}", "square metres"), ("km\u{b2}", "square kilometres"), ("cm\u{b2}", "square centimetres"), ("m\u{b3}", "cubic metres"), ("cm\u{b3}", "cubic centimetres"),
    ("kg", "kilograms"), ("km", "kilometres"), ("cm", "centimetres"), ("mm", "millimetres"), ("%", "percent"),
];

/// A sign no voice can say: Greek, superscripts and subscripts, mathematical operators.
fn is_unsayable(c: char) -> bool {
    matches!(c as u32, 0x370..=0x3FF | 0x2070..=0x209F | 0xB2 | 0xB3 | 0xB9 | 0x2200..=0x22FF)
}

/// A real formula: a word with `/`, `^`, `=` or `_` together with a sign no voice can say (`1/λ⁴`, `k_B^2`). A Greek word is a word.
fn is_formula(token: &str) -> bool {
    token.contains(['/', '^', '=', '_']) && token.chars().any(is_unsayable) && unit(token).is_none()
}

/// Whether the words of a text are not more of another language than of English: the words that English has the most of (`the`, `and`,
/// `is`) against those of German, Spanish, French and Portuguese, and words with a letter that English does not use (`Türcode`, not Greek:
/// a formula has Greek in it). A tie, and a text with neither, counts as English.
pub fn english(text: &str) -> bool {
    const ENGLISH: &[&str] = &["the", "and", "is", "are", "of", "to", "that", "with", "for", "you", "this", "have", "your", "it", "at", "be", "will", "from", "or", "not", "can", "my", "we", "has", "by", "if"];
    const OTHER: &[&str] = &[
        "der", "die", "das", "und", "ist", "nicht", "mit", "ein", "eine", "zu", "von", "um", "im", "el", "la", "los", "las", "una", "que", "es", "por", "con",
        "para", "est", "les", "des", "une", "le", "du", "et", "pas", "mais", "um", "uma", "nao", "com",
    ];
    let words = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_lowercase);
    let (mut english, mut other) = (0, 0);
    for w in words {
        english += usize::from(ENGLISH.contains(&w.as_str()));
        other += usize::from(OTHER.contains(&w.as_str()) || w.chars().any(|c| c.is_alphabetic() && c as u32 >= 0xC0 && !matches!(c as u32, 0x370..=0x3FF)));
    }
    english >= other
}

/// A bracket with a formula in it goes, bracket and all (true when one did).
fn without_formula_brackets(s: &str) -> (String, bool) {
    let (mut out, mut left) = (String::with_capacity(s.len()), false);
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        match after.find(')').filter(|close| !after[..*close].contains('(')) {
            Some(close) if after[..close].split_whitespace().any(is_formula) => {
                out.push_str(rest[..open].trim_end());
                out.push(' ');
                rest = &after[close + 1..];
                left = true;
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, left)
}

/// A token without the marks, brackets and quotes around it, which keeps the stops that end it: `**09:00**.` and `(09:00.)` are `09:00.`.
/// Minds write times and dates that way, and every rule below looks at the token alone.
fn bare(t: &str) -> String {
    let mark = |c: char| matches!(c, '*' | '_' | '(' | ')' | '[' | ']' | '"' | '\'' | '\u{2018}'..='\u{201f}');
    let t = t.replace("~~", "");
    let t = t.trim_start_matches(mark);
    let body = trim_edge_end(t, |c: char| mark(c) || matches!(c, '.' | ',' | ';' | ':' | '!' | '?'));
    let stops: String = t[body.len()..].chars().filter(|c| !mark(*c)).collect();
    format!("{body}{stops}")
}

/// `t` without the signs of `edge` at its end; a closing bracket only when its opening one is not in the word (`U.S.(West)`).
pub(crate) fn trim_edge_end(t: &str, edge: impl Fn(char) -> bool) -> &str {
    let mut t = t;
    while let Some(last) = t.chars().next_back() {
        let opener = match last {
            ')' => Some('('),
            ']' => Some('['),
            _ => None,
        };
        let body = &t[..t.len() - last.len_utf8()];
        if !edge(last) || opener.is_some_and(|o| body.contains(o)) {
            break;
        }
        t = body;
    }
    t
}

/// A token without the signs that end it, and those signs.
fn split_tail(t: &str) -> (&str, &str) {
    let core = t.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    (core, &t[core.len()..])
}

fn is_number(t: &str) -> bool {
    !t.is_empty() && t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

/// The 1st, 2nd, 3rd, 30th of a day token (`30`, `30th`).
fn day_of(t: &str) -> Option<String> {
    let digits = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &t[digits.len()..];
    let n: u32 = digits.parse().ok()?;
    if !(1..=31).contains(&n) || !(suffix.is_empty() || matches!(suffix, "st" | "nd" | "rd" | "th")) || digits.len() > 2 {
        return None;
    }
    let end = match (n % 10, n / 10 == 1) {
        (1, false) => "st",
        (2, false) => "nd",
        (3, false) => "rd",
        _ => "th",
    };
    Some(format!("{n}{end}"))
}

/// A weekday as written short (capital first, as at the head of a date): `Wed`, `Tues`, `Thurs`; the full name when `any` is true.
fn weekday(t: &str, any: bool) -> Option<(&'static str, bool)> {
    let lower = t.to_ascii_lowercase();
    WEEKDAYS.iter().find_map(|(short, full)| {
        let whole = lower == full.to_ascii_lowercase();
        let abbreviated = lower.starts_with(short) && matches!(&lower[3..], "" | "s" | "r" | "rs") && !whole && t.starts_with(char::is_uppercase);
        ((whole && any) || abbreviated).then_some((*full, abbreviated))
    })
}

/// A month as written short (`Dec`, `Sept`; capital first), or whole when `any` is true.
fn month(t: &str, any: bool) -> Option<(&'static str, bool)> {
    let lower = t.to_ascii_lowercase();
    MONTHS.iter().find_map(|full| {
        let whole = lower == full.to_ascii_lowercase();
        let abbreviated = !whole && *full != "May" && t.starts_with(char::is_uppercase) && (lower == full[..3].to_ascii_lowercase() || (lower == "sept" && *full == "September"));
        ((whole && any) || abbreviated).then_some((*full, abbreviated))
    })
}

/// Words in front of a time, and the words that make a day or a date: a sign that `1:30` is a time and not a ratio or a verse.
const BEFORE_TIME: &[&str] = &["at", "from", "until", "till", "by", "before", "after", "around", "since", "to", "between", "and", "on", "today", "tomorrow", "tonight", "yesterday"];
const NEAR_TIME: &[&str] = &["today", "tomorrow", "tonight", "yesterday", "morning", "evening", "noon", "midnight", "daily", "sharp"];

/// A time `9:30`, `21:15`, `10:00-11:30`, with an `am`/`pm` that follows (`next`, or attached): its words, and whether `next` was used up.
/// `near`: a word of a time or a day is beside it, or it begins a span (`12:00 to 13:00`). Without a sign of a time (`near`, am/pm, a leading
/// zero, an hour from 13 up, a range) it is no time (`John 3:16`, `1:10`). The part of the day is said only with am/pm, a leading zero or an hour from 13 up.
fn time(core: &str, next: Option<&str>, near: bool) -> Option<(String, bool)> {
    if let Some((from, to)) = core.split_once(['-', '\u{2013}']).filter(|(a, b)| a.contains(':') && b.contains(':')) {
        let (first, _) = time(from, None, true)?;
        let (second, _) = time(to, None, true)?;
        return Some((format!("{} to {second}", first.trim_end_matches(" o'clock")), false));
    }
    let lower = core.to_ascii_lowercase();
    let (clock, attached) = match lower.strip_suffix("pm").or_else(|| lower.strip_suffix("am")) {
        Some(clock) => (clock.to_string(), Some(lower.ends_with("pm"))),
        None => (lower, None),
    };
    let (h, m) = clock.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().all(|b| b.is_ascii_digit()) || !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (mut hour_of_day, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let (zone, used) = match (attached, next.map(|n| n.trim_end_matches(['.', ',', ';', '!', '?']).to_ascii_lowercase())) {
        (Some(pm), _) => (Some(pm), false),
        (None, Some(n)) if n == "pm" || n == "am" || n == "p.m" || n == "a.m" => (Some(n.starts_with('p')), true),
        _ => (None, false),
    };
    // The leading zero and the hour from 13 up are signs of a clock of 24 hours.
    let clock24 = (h.len() == 2 && h.starts_with('0')) || hour_of_day >= 13;
    match zone {
        Some(pm) if (1..=12).contains(&hour_of_day) => hour_of_day = hour_of_day % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => {}
    }
    if hour_of_day > 23 || m > 59 || !(zone.is_some() || clock24 || near) {
        return None;
    }
    if (hour_of_day, m) == (0, 0) {
        return Some(("midnight".into(), used));
    }
    if (hour_of_day, m) == (12, 0) {
        return Some(("noon".into(), used));
    }
    let hour = num(if hour_of_day % 12 == 0 { 12 } else { hour_of_day % 12 });
    let minutes = match m {
        0 => " o'clock".to_string(),
        1..=9 => format!(" oh {}", num(m)),
        _ => format!(" {}", num(m)),
    };
    let part = match hour_of_day {
        _ if zone.is_none() && !clock24 => "",
        12..=17 => " in the afternoon",
        18..=21 => " in the evening",
        22..=23 | 0..=4 => " at night",
        _ => "",
    };
    Some((format!("{hour}{minutes}{part}"), used))
}

/// The unit that is written after a number (`GB`, `km/h`, `°C`), with its words.
fn unit(t: &str) -> Option<&'static str> {
    UNITS.iter().find(|(u, _)| *u == t).map(|(_, w)| *w)
}

/// `16GB`, `21°C` as the number and the unit's words.
fn number_with_unit(core: &str) -> Option<String> {
    let at = core.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))?;
    (at > 0 && is_number(&core[..at])).then_some(())?;
    unit(&core[at..]).filter(|_| &core[at..] != "%").map(|w| format!("{} {w}", &core[..at]))
}

/// `CO₂` as "C O two".
fn chemical(core: &str) -> Option<String> {
    (core.chars().any(|c| ('\u{2080}'..='\u{2089}').contains(&c)) && core.chars().next().is_some_and(char::is_uppercase)).then(|| {
        let mut out = String::new();
        for c in core.chars() {
            let sub = (c as u32).checked_sub(0x2080).filter(|d| *d < 10);
            match sub {
                Some(d) => out.push_str(&format!(" {}", ONES[d as usize])),
                None if c.is_uppercase() && !out.is_empty() => out.push_str(&format!(" {c}")),
                None => out.push(c),
            }
        }
        out
    })
}

/// Words that stand beside a slash as a choice between the two. A slash is also a rate (`mg/kg`), a path (`src/aloud`), a type (`text/html`):
/// what is not here keeps it.
const CHOICES: &[&[&str]] = &[
    &["he", "she", "they"],
    &["him", "her", "them"],
    &["his", "her", "their"],
    &["yes", "no"],
    &["on", "off"],
    &["true", "false"],
    &["left", "right"],
    // Not black and white: a black/white photo, a red/black tree.
    &["grey", "gray", "red", "orange", "yellow", "green", "blue", "violet", "purple", "pink", "brown", "indigo", "cyan"],
];

/// `blue/violet`, `he/she` as "blue or violet"; `and/or` as "and or".
fn either(core: &str) -> Option<String> {
    let (one, other) = core.split_once('/')?;
    let (first, second) = (one.to_ascii_lowercase(), other.to_ascii_lowercase());
    if (first.as_str(), second.as_str()) == ("and", "or") {
        return Some(format!("{one} {other}"));
    }
    CHOICES.iter().any(|kind| kind.contains(&first.as_str()) && kind.contains(&second.as_str())).then(|| format!("{one} or {other}"))
}

/// A number said in words when it is small (`5` is "five"), as it is after "minus".
fn small(n: &str) -> String {
    n.parse::<u32>().ok().filter(|n| *n < 60).map_or_else(|| n.to_string(), num)
}

/// The sentence with its times, dates, units and signs written as they are said, and whether a formula was left out of it. An answer that
/// is not in English is not touched.
pub fn say(sentence: &str) -> (String, bool) {
    if !english(sentence) {
        return (sentence.to_string(), false);
    }
    let (mut text, mut left) = without_formula_brackets(sentence);
    for arrow in ["->", "=>", "\u{2192}", "\u{21d2}", "\u{27f6}", "\u{27f9}", "\u{2190}", "\u{21d0}"] {
        text = text.replace(&format!(" {arrow} "), ", ").replace(arrow, ", ");
    }
    // Preserve line boundaries until agenda times have been classified.
    let mut starts = Vec::new();
    let mut bared = Vec::new();
    for line in text.lines() {
        starts.push(bared.len());
        bared.extend(line.split_whitespace().map(bare).filter(|t| !t.is_empty()));
    }
    let tokens: Vec<&str> = bared.iter().map(String::as_str).collect();
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let (mut core, tail) = split_tail(tokens[i]);
        let next = tokens.get(i + 1).copied();
        if is_formula(core) {
            left = true;
            i += 1;
            continue;
        }
        let word = |t: Option<&&str>| t.map(|t| split_tail(t).0.to_lowercase()).unwrap_or_default();
        let near = |t: String| BEFORE_TIME.contains(&t.as_str()) || NEAR_TIME.contains(&t.as_str()) || weekday(&t, true).is_some() || month(&t, true).is_some();
        let beside = near(word(i.checked_sub(1).and_then(|p| tokens.get(p)))) || NEAR_TIME.contains(&word(next.as_ref()).as_str()) || weekday(&word(next.as_ref()), true).is_some();
        // The first of a span, `12:00 to 13:00`, with a word or a dash between, and the second behind a dash.
        let clock = |t: Option<&&str>| t.is_some_and(|t| time(split_tail(t).0, None, true).is_some());
        let dash = |t: String| matches!(t.as_str(), "-" | "\u{2013}");
        let first = (dash(word(next.as_ref())) || matches!(word(next.as_ref()).as_str(), "to" | "until" | "till")) && clock(tokens.get(i + 2));
        let second = i >= 2 && dash(word(tokens.get(i - 1))) && clock(tokens.get(i - 2));
        let at_start = starts.binary_search(&i).is_ok()
            || (i > 0 && starts.binary_search(&(i - 1)).is_ok() && matches!(tokens[i - 1], "-" | "•" | "–"));
        let agenda = at_start && (tail.starts_with(':') || matches!(next, Some("-" | "–" | "—" | ":")));
        let span = first || second || agenda;
        if let Some((words, used)) = time(core, next, beside || span) {
            out.push(format!("{words}{}", if used { split_tail(next.unwrap_or("")).1 } else { tail }));
            i += 1 + usize::from(used);
            continue;
        }
        if let Some((words, used)) = date(&tokens[i..]) {
            out.push(words);
            i += used;
            continue;
        }
        let mut minus = "";
        if let Some(rest) = core.strip_prefix(['\u{2212}', '-']).filter(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
            (minus, core) = ("minus ", rest);
        }
        let figure = if minus.is_empty() { core.to_string() } else { small(core) };
        if let Some(spoken) = number_with_unit(core) {
            out.push(format!("{minus}{spoken}{tail}"));
        } else if is_number(core) && next.is_some_and(|n| unit(split_tail(n).0).is_some()) {
            let (u, utail) = split_tail(next.unwrap_or(""));
            out.push(format!("{minus}{figure} {}{utail}", unit(u).unwrap_or("")));
            i += 2;
            continue;
        } else if let Some(said) = abbreviation(core, tail) {
            out.push(said);
        } else if let Some(said) = chemical(core).or_else(|| either(core)) {
            out.push(format!("{said}{tail}"));
        } else if let Some((words, rest)) = [("\u{2265}", "at least"), ("\u{2264}", "at most"), ("\u{2248}", "about"), ("~", "about")].iter().find_map(|(sign, words)| core.strip_prefix(sign).map(|r| (*words, r))).filter(|(_, r)| r.is_empty() || r.starts_with(|c: char| c.is_ascii_digit())) {
            out.push(format!("{words}{}{rest}{tail}", if rest.is_empty() { "" } else { " " }));
        } else {
            out.push(tokens[i].to_string());
        }
        i += 1;
    }
    (out.join(" "), left)
}

/// `e.g.`, `i.e.`, `vs.`.
fn abbreviation(core: &str, tail: &str) -> Option<String> {
    let said = match core.to_ascii_lowercase().as_str() {
        "e.g" => "for example",
        "i.e" => "that is",
        "vs" => "versus",
        _ => return None,
    };
    Some(format!("{said}{}", tail.strip_prefix('.').unwrap_or(tail)))
}

/// A date at the head of these tokens, when its weekday or month is written short: the words and how many tokens it used.
fn date(tokens: &[&str]) -> Option<(String, usize)> {
    let at = |i: usize| tokens.get(i).map(|t| split_tail(t));
    let (first, _) = at(0)?;
    let (lead, mut short, at_day) = match weekday(first, true) {
        Some((full, abbreviated)) => (Some(full), abbreviated, 1),
        None => (None, false, 0),
    };
    let (a, _) = at(at_day)?;
    let (b, last_tail) = at(at_day + 1)?;
    let body = if let (Some(day), Some((m, abbreviated))) = (day_of(a), month(b, true)) {
        short |= abbreviated;
        format!("the {day} of {m}")
    } else if let (Some((m, abbreviated)), Some(day)) = (month(a, true), day_of(b)) {
        short |= abbreviated;
        format!("{m} the {day}")
    } else {
        return None;
    };
    short.then(|| (format!("{}{body}{last_tail}", lead.map_or(String::new(), |w| format!("{w}, "))), at_day + 2))
}
