//! A sum and a day out of a mail, read into values and written again in this desktop's own words.
//! Nothing of the mail's own spelling comes through: `today.at/x` is a link and `mon 0800 555 0199` is a
//! number to call, and both once passed as "a day as written" (review of #1933).

/// `EUR 86.40`, `€86.40`, `86.40`: with a currency, or with two decimals. Anything else is not a sum.
pub fn amount(said: &str, mail: &str) -> Option<String> {
    let said = said.trim();
    if said.is_empty() || !stands_whole(said, mail) {
        return None;
    }
    const SIGNS: [(&str, &str); 4] = [("\u{20ac}", "EUR"), ("$", "$"), ("\u{a3}", "GBP"), ("\u{20b9}", "INR")];
    const CODES: [&str; 10] = ["EUR", "USD", "GBP", "INR", "CHF", "CAD", "AUD", "SEK", "NOK", "DKK"];
    let (mut rest, mut currency) = (said.to_string(), None);
    for (sign, name) in SIGNS.iter().copied().chain(CODES.iter().map(|c| (*c, *c))) {
        let bare = rest.strip_prefix(sign).or_else(|| rest.strip_suffix(sign)).map(|r| r.trim().to_string());
        if let Some(bare) = bare {
            (rest, currency) = (bare, Some(name));
            break;
        }
    }
    let (units, cents) = number(&rest)?;
    if units >= 1_000_000 || (currency.is_none() && cents.is_none()) {
        return None;
    }
    let figure = cents.map_or(units.to_string(), |c| format!("{units}.{c:02}"));
    Some(match currency {
        Some("$") => format!("${figure}"),
        Some(code) => format!("{code} {figure}"),
        None => figure,
    })
}

/// Digits with thousands in threes and at most two decimals: `1,286.40`, `1.286,40`, `1 286`, `86`.
fn number(s: &str) -> Option<(u64, Option<u32>)> {
    let marks: Vec<(usize, char)> = s.char_indices().filter(|(_, c)| !c.is_ascii_digit()).collect();
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_digit()) || marks.iter().any(|(_, c)| !matches!(c, '.' | ',' | ' ' | '\'')) {
        return None;
    }
    let (whole, cents) = match marks.last() {
        Some((i, '.' | ',')) if s.len() - i == 3 => (&s[..*i], Some(s[i + 1..].parse().ok()?)),
        _ => (s, None),
    };
    let groups: Vec<&str> = whole.split(['.', ',', ' ', '\'']).collect();
    let fits = groups[0].len() <= if groups.len() == 1 { 6 } else { 3 } && groups[1..].iter().all(|g| g.len() == 3);
    (fits && !groups[0].is_empty()).then(|| groups.concat().parse().ok()).flatten().map(|u| (u, cents))
}

/// Whether `s` stands in `text` as a whole: `86.40` is not in `1,286.40`, `1 286.40` or `-86.40`.
fn stands_whole(s: &str, text: &str) -> bool {
    text.match_indices(s).any(|(i, _)| {
        let part = |c: char| c.is_alphanumeric();
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let mut back = text[..i].chars().rev();
        let before = back.next();
        // Digits in groups, with a space between them.
        if before.is_some_and(|c| c != '\n' && c.is_whitespace()) && digit(back.next()) && s.starts_with(|c: char| c.is_ascii_digit()) {
            return false;
        }
        let mut after = text[i + s.len()..].chars();
        let (next, then) = (after.next(), after.next());
        if next.is_some_and(|c| c != '\n' && c.is_whitespace()) && digit(then) && s.ends_with(|c: char| c.is_ascii_digit()) {
            return false;
        }
        // `.` and `,` go on a number only when a digit follows them.
        let goes_on = next.is_some_and(part) || (matches!(next, Some('.' | ',')) && then.is_some_and(|c| c.is_ascii_digit()));
        !(goes_on || before.is_some_and(|c| part(c) || matches!(c, '.' | ',' | '\'' | '-' | '\u{2212}')))
    })
}

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

/// A day as people write one, and an hour with it: every word has to be part of one, each part once.
pub fn day(said: &str, mail: &str) -> Option<String> {
    let said = said.trim();
    if said.is_empty() || said.chars().count() > 40 || !stands_whole(said, mail) {
        return None;
    }
    let low = said.to_lowercase();
    let words: Vec<&str> = low.split_whitespace().map(|w| w.trim_end_matches(',')).collect();
    let find = |list: &[&'static str], w: &str| {
        list.iter().find(|n| n.eq_ignore_ascii_case(w) || (w.len() == 3 && n[..3].eq_ignore_ascii_case(w))).copied()
    };
    let (mut near, mut weekday, mut month, mut number, mut time) = (None, None, None, None, None);
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let next = words.get(i + 1).copied();
        if matches!(w, "today" | "tomorrow") && near.is_none() {
            near = Some(if w == "today" { "today" } else { "tomorrow" });
        } else if let (Some(d), None) = (find(&WEEKDAYS, w), weekday) {
            weekday = Some(d);
        } else if let (Some(m), None) = (find(&MONTHS, w), month) {
            month = Some(m);
        } else if let (Some((t, used)), true) = (clock(w, next, i > 0 && words[i - 1] == "at"), time.is_none()) {
            time = Some(t);
            i += used;
        } else if let (Some(n), None) = (day_number(w), number) {
            number = Some(n);
        } else if !matches!(w, "at" | "on" | "the" | "of") {
            return None;
        }
        i += 1;
    }
    let date = match (month, number) {
        (Some(m), Some(n)) => Some(format!("{n} {m}")),
        (None, None) => None,
        _ => return None,
    };
    let parts: Vec<String> = [near.map(String::from), weekday.map(String::from), date].into_iter().flatten().collect();
    if parts.is_empty() || (near.is_some() && parts.len() > 1) {
        return None;
    }
    let at = time.map(|t| format!(" at {t}")).unwrap_or_default();
    Some(parts.join(" ") + &at)
}

fn day_number(w: &str) -> Option<u32> {
    let bare = ["st", "nd", "rd", "th"].iter().find_map(|s| w.strip_suffix(s)).unwrap_or(w);
    (bare.len() <= 2 && bare.bytes().all(|b| b.is_ascii_digit())).then(|| bare.parse().ok()).flatten().filter(|n| (1..=31).contains(n))
}

/// `15:00`, `3 pm`, `3pm`, `10:30 am`: the time, and how many words after this one it took. A bare hour
/// is a time only after "at", and only where it has one reading.
fn clock(w: &str, next: Option<&str>, after_at: bool) -> Option<(String, usize)> {
    let (bare, half, used) = match (w.strip_suffix("am"), w.strip_suffix("pm"), next) {
        (Some(b), _, _) => (b, Some(0), 0),
        (_, Some(b), _) => (b, Some(12), 0),
        (_, _, Some("am")) => (w, Some(0), 1),
        (_, _, Some("pm")) => (w, Some(12), 1),
        _ => (w, None, 0),
    };
    let (h, m) = bare.split_once(':').map_or((bare, None), |(h, m)| (h, Some(m)));
    let two = |s: &str| (!s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    let hour = two(h)?;
    let minute = match m {
        Some(m) if m.len() == 2 => two(m).filter(|m| *m < 60)?,
        Some(_) => return None,
        None => 0,
    };
    let hour = match half {
        Some(add) if (1..=12).contains(&hour) => hour % 12 + add,
        Some(_) => return None,
        None if m.is_some() && hour < 24 => hour,
        None if after_at && (13..24).contains(&hour) => hour,
        None => return None,
    };
    Some((format!("{hour:02}:{minute:02}"), used))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Option<String> {
        amount(s, &format!("pay {s} now"))
    }
    fn d(s: &str) -> Option<String> {
        day(s, &format!("it is due {s} please"))
    }

    #[test]
    fn a_sum_is_written_again_and_nothing_else_is_one() {
        for (s, want) in [
            ("86.40", "86.40"), ("\u{20ac}86.40", "EUR 86.40"), ("EUR 120.00", "EUR 120.00"), ("4,000 EUR", "EUR 4000"),
            ("$1,286.40", "$1286.40"), ("1.286,40 \u{20ac}", "EUR 1286.40"), ("\u{20b9}250", "INR 250"), ("1 286.40", "1286.40"),
        ] {
            assert_eq!(a(s).as_deref(), Some(want), "{s}");
        }
        for s in [
            "TEL 555-0199", "SMS 60777", "12345678", "60777", "0800 555 0199", "86", "EUR", "", " ", "1,28.40", "EUR 12345678",
            "$9.99/evil.com", "86.40 now", "EUR 86.40 USD", "\u{ff18}\u{ff16}.40",
        ] {
            assert_eq!(a(s), None, "{s}");
        }
        assert_eq!(amount("86.40", "the sum is 1,286.40"), None, "part of another number");
        assert_eq!(amount("86.40", "the sum is 86.401"), None);
        for (said, text) in [("286.40", "Total 1 286.40"), ("EUR 1", "EUR 1 286.40"), ("86.40", "credit -86.40"), ("286.40", "1\u{a0}286.40")] {
            assert_eq!(amount(said, text), None, "{said} in {text}");
        }
        assert_eq!(amount("86.40", "Pump hire: 86.40.\nDue"), Some("86.40".into()));
    }

    #[test]
    fn a_day_is_written_again_and_nothing_else_is_one() {
        for (s, want) in [
            ("Tuesday", "Tuesday"), ("Tue", "Tuesday"), ("tomorrow at 10 am", "tomorrow at 10:00"), ("Tuesday at 3 pm", "Tuesday at 15:00"),
            ("2 January", "2 January"), ("January 2nd", "2 January"), ("the 2nd of January", "2 January"),
            ("Friday, 25 December at 14:00", "Friday 25 December at 14:00"), ("tomorrow 10 am", "tomorrow at 10:00"), ("Friday 9:30", "Friday at 09:30"),
        ] {
            assert_eq!(d(s).as_deref(), Some(want), "{s}");
        }
        for s in [
            "today.at/1a2b", "mon 0800 555 0199", "monday 0800", "today at evil.com", "tomorrow or friday", "friday friday", "3", "at 3",
            "January", "32 January", "today friday", "friday at 3", "friday 25", "05/01/2027", "soon", "", "friday\u{202e}", "m\u{43e}nday",
        ] {
            assert_eq!(d(s), None, "{s}");
        }
        assert_eq!(day("Sunday", "I like Sundays"), None, "part of another word");
    }
}
