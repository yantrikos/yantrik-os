//! What a voice stumbles on, said as a person says it: times ("09:00" is "nine o'clock"), days and months written short ("Wed 30 Dec"),
//! units, "~", "e.g.", arrows, and formulas (left out, with their bracket). English only: the language of the answer is not told here, so
//! the other languages keep what they had (and the words are said as the voice reads them).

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
    ("km/h", "kilometres per hour"), ("kmh", "kilometres per hour"), ("kph", "kilometres per hour"), ("mph", "miles per hour"), ("m/s", "metres per second"),
    ("GB", "gigabytes"), ("MB", "megabytes"), ("KB", "kilobytes"), ("kB", "kilobytes"), ("TB", "terabytes"), ("GHz", "gigahertz"), ("MHz", "megahertz"),
    ("kg", "kilograms"), ("km", "kilometres"), ("cm", "centimetres"), ("mm", "millimetres"), ("%", "percent"),
];

fn is_formula_char(c: char) -> bool {
    matches!(c as u32, 0x370..=0x3FF | 0x2070..=0x209F | 0xB2 | 0xB3 | 0xB9 | 0x2200..=0x22FF)
}

/// A bracket with a formula in it goes, bracket and all.
fn without_formula_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        match after.find(')').filter(|close| !after[..*close].contains('(')) {
            Some(close) if after[..close].chars().any(is_formula_char) => {
                out.push_str(rest[..open].trim_end());
                out.push(' ');
                rest = &after[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A token without the signs that end it, and those signs.
fn split_tail(t: &str) -> (&str, &str) {
    let core = t.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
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

/// A time `9:30`, `21:15`, with an `am`/`pm` that follows (`next`, or attached): its words, and whether `next` was used up.
fn time(core: &str, next: Option<&str>) -> Option<(String, bool)> {
    let lower = core.to_ascii_lowercase();
    let (clock, attached) = match lower.strip_suffix("pm").or_else(|| lower.strip_suffix("am")) {
        Some(clock) => (clock.to_string(), Some(lower.ends_with("pm"))),
        None => (lower, None),
    };
    let (h, m) = clock.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().all(|b| b.is_ascii_digit()) || !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (mut h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let (zone, used) = match (attached, next.map(|n| n.trim_end_matches(['.', ',', ';', '!', '?']).to_ascii_lowercase())) {
        (Some(pm), _) => (Some(pm), false),
        (None, Some(n)) if n == "pm" || n == "am" || n == "p.m" || n == "a.m" => (Some(n.starts_with('p')), true),
        _ => (None, false),
    };
    match zone {
        Some(pm) if (1..=12).contains(&h) => h = h % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => {}
    }
    if h > 23 || m > 59 {
        return None;
    }
    if (h, m) == (0, 0) {
        return Some(("midnight".into(), used));
    }
    if (h, m) == (12, 0) {
        return Some(("noon".into(), used));
    }
    let hour = num(if h % 12 == 0 { 12 } else { h % 12 });
    let minutes = match m {
        0 => " o'clock".to_string(),
        1..=9 => format!(" oh {}", num(m)),
        _ => format!(" {}", num(m)),
    };
    let part = match h {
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

/// The sentence with its times, dates, units and signs written as they are said.
pub fn say(sentence: &str) -> String {
    let mut text = without_formula_brackets(sentence);
    for arrow in ["->", "=>", "\u{2192}", "\u{21d2}", "\u{27f6}", "\u{27f9}", "\u{2190}", "\u{21d0}"] {
        text = text.replace(&format!(" {arrow} "), ", ").replace(arrow, ", ");
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let (core, tail) = split_tail(tokens[i]);
        let next = tokens.get(i + 1).copied();
        if core.chars().any(is_formula_char) {
            i += 1;
            continue;
        }
        if let Some((words, used)) = time(core, next) {
            out.push(format!("{words}{}", if used { split_tail(next.unwrap_or("")).1 } else { tail }));
            i += 1 + usize::from(used);
            continue;
        }
        if let Some((words, used)) = date(&tokens[i..]) {
            out.push(words);
            i += used;
            continue;
        }
        if let Some(spoken) = number_with_unit(core) {
            out.push(format!("{spoken}{tail}"));
        } else if is_number(core) && next.is_some_and(|n| unit(split_tail(n).0).is_some()) {
            let (u, utail) = split_tail(next.unwrap_or(""));
            out.push(format!("{core} {}{utail}", unit(u).unwrap_or("")));
            i += 2;
            continue;
        } else if let Some(said) = abbreviation(core, tail) {
            out.push(said);
        } else if core == "~" && next.is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
            out.push("about".into());
        } else if core.len() > 1 && core.starts_with('~') && core[1..].starts_with(|c: char| c.is_ascii_digit()) {
            out.push(format!("about {}{tail}", &core[1..]));
        } else {
            out.push(tokens[i].to_string());
        }
        i += 1;
    }
    out.join(" ")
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
