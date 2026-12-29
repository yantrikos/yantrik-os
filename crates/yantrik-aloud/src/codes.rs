//! A sentence that holds a code is never read aloud, whatever the marks of the chat say: digits that look like a card, an
//! account, a code or a PIN, and what follows "password", "code", "PIN" or "key". It is left out and [`crate::CODE_ON_SCREEN`]
//! is said in its place. Years, times, dates, prices and amounts with their unit are not codes.

/// Words after a number that make it an amount (`1500 dollars`, `12000 steps`, `5000 MB`).
const UNITS: &[&str] = &[
    "dollars", "dollar", "usd", "eur", "euros", "euro", "rupees", "rupee", "inr", "pounds", "gbp", "yen", "cents", "km", "kilometers", "kilometres",
    "miles", "mile", "meters", "metres", "m", "kg", "kilograms", "grams", "g", "lb", "lbs", "kb", "mb", "gb", "tb", "mah", "steps", "calories", "kcal",
    "watts", "w", "hz", "khz", "mhz", "ghz", "px", "pixels", "minutes", "minute", "mins", "hours", "seconds", "days", "weeks", "months", "years",
    "people", "items", "words", "characters", "points", "views", "times", "percent", "degrees", "ml", "litres", "liters", "rpm", "bpm", "wh", "kwh", "ms",
];

/// Words that introduce a secret.
const SECRET_WORDS: &[&str] = &["password", "passwords", "passcode", "passphrase", "code", "pin", "key"];

/// What may stand between the word and the secret: "is", "of", a colon, an equals sign.
const LINKS: &[&str] = &["is", "are", "was", "of", ":", "=", "-", "\u{2014}"];

fn edge(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '(' | ')' | '[' | ']' | '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2019}' | '*' | '_')
}

fn clean(token: &str) -> &str {
    token.trim_matches(edge)
}

fn digits(s: &str) -> usize {
    s.chars().filter(char::is_ascii_digit).count()
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Whether the sentence holds something that must not be said.
pub fn hides_a_code(sentence: &str) -> bool {
    let tokens: Vec<&str> = sentence.split_whitespace().collect();
    secret_follows(&tokens) || digits_look_like_a_code(&tokens)
}

fn secret_follows(tokens: &[&str]) -> bool {
    for (i, token) in tokens.iter().enumerate() {
        let word = clean(token).to_lowercase();
        if !SECRET_WORDS.contains(&word.as_str()) {
            continue;
        }
        let Some(next) = tokens.get(i + 1) else { continue };
        let after = token.ends_with(':') || token.ends_with('=');
        let linked = LINKS.contains(&next.to_lowercase().as_str()) && tokens.get(i + 2).is_some();
        if after || linked || digits(next) > 0 {
            return true;
        }
    }
    false
}

fn digits_look_like_a_code(tokens: &[&str]) -> bool {
    let mut run = (0usize, 0usize); // adjacent groups of digits: how many, how many digits
    for (i, token) in tokens.iter().enumerate() {
        let c = clean(token);
        if all_digits(c) {
            run = (run.0 + 1, run.1 + c.len());
            if run.0 >= 2 && run.1 >= 4 {
                return true;
            }
        } else {
            run = (0, 0);
        }
        let next = tokens.get(i + 1).map(|t| clean(t).to_lowercase());
        if token_is_a_code(token, c, next.as_deref()) {
            return true;
        }
    }
    false
}

fn token_is_a_code(raw: &str, c: &str, next: Option<&str>) -> bool {
    if digits(c) < 4 {
        return false;
    }
    if raw.starts_with(['$', '\u{20ac}', '\u{a3}', '\u{20b9}', '\u{a5}']) || c.ends_with('%') {
        return false;
    }
    if c.contains(':') {
        return false; // a time
    }
    let year = |p: &str| p.len() == 4 && all_digits(p) && (1900..=2100).contains(&p.parse::<u32>().unwrap_or(0));
    if c.contains('.') && c.split('.').all(all_digits) {
        return false; // a decimal, a version
    }
    let parts: Vec<&str> = c.split(['-', '/']).collect();
    if parts.len() == 3 && parts.iter().all(|p| all_digits(p)) && parts.iter().filter(|p| year(p)).count() == 1 && parts.iter().all(|p| p.len() <= 4) && parts.iter().filter(|p| p.len() <= 2).count() == 2 {
        return false; // a date
    }
    if all_digits(c) && year(c) {
        return false;
    }
    let grouped = c.split(',').collect::<Vec<_>>();
    if grouped.len() > 1 && grouped[0].len() <= 3 && all_digits(grouped[0]) && grouped[1..].iter().all(|g| g.len() >= 3 && g.chars().take(3).all(|d| d.is_ascii_digit())) {
        return false; // 12,500 and 1,500.50
    }
    // `20000km`: a unit written right after the number.
    let letters: String = c.chars().skip_while(|d| d.is_ascii_digit() || *d == '.' || *d == ',').collect();
    if !letters.is_empty() && letters.chars().all(|d| d.is_alphabetic()) && digits(c) == c.len() - letters.len() && UNITS.contains(&letters.to_lowercase().as_str()) {
        return false;
    }
    if next.is_some_and(|n| UNITS.contains(&n)) {
        return false;
    }
    true
}
