//! A word of letters and digits is held back unless it is something said every day (#2179, round 2): a unit, a version, a time, an ordinal, the
//! name of a thing. What notes, files and memory hold is read aloud, so the judge is the only guard, and `k8x2m9qz` or `hunter2` is a secret
//! wherever it stands. Measured on real sentences in `secrets_tests`: 5 GB, 3pm, B12, A4, COVID-19, iPhone 15, M2, H2O, the 2nd stay spoken.

/// What may follow a number in one word: units, ordinals, times, sizes (`250mb`, `1080p`, `100ml`, `3pm`, `2nd`, `144hz`).
const AFTER_A_NUMBER: &[&str] = &[
    "st", "nd", "rd", "th", "am", "pm", "b", "kb", "mb", "gb", "tb", "pb", "kib", "mib", "gib", "g", "mg", "kg", "m", "cm", "mm", "km", "ml", "cl", "l", "s", "ms",
    "min", "h", "hz", "khz", "mhz", "ghz", "mah", "w", "kw", "mw", "v", "mv", "a", "ma", "c", "f", "k", "x", "p", "i", "d", "g", "mp", "px", "dpi", "fps", "bit",
    "kbps", "mbps", "gbps", "oz", "lb", "lbs", "ft", "in", "yd", "mi", "mph", "kmh", "rpm", "cc", "pc", "pcs", "pt", "wh", "kwh", "db", "bpm", "yo", "er", "eme",
];

/// The names of things in daily use that carry a number (`iphone15`, `python3`, `windows11`, `gpt4`, `wifi6`).
const THINGS: &[&str] = &[
    "iphone", "ipad", "ipados", "ios", "macos", "pixel", "galaxy", "windows", "win", "xbox", "ps", "playstation", "gpt", "claude", "gemini", "ipv", "wifi", "usb",
    "mp", "h", "x", "v", "python", "py", "java", "node", "ubuntu", "debian", "fedora", "android", "office", "covid", "web", "rtx", "gtx", "ryzen", "core", "model",
    "route", "highway", "iso", "rfc", "vitamin", "type", "level", "room", "floor", "terminal", "gate", "flight", "bus", "line", "apollo", "boeing", "airbus", "mk",
];

/// A word of letters and digits that is nothing said every day: length alone is not an exemption.
fn is_secret_shaped(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if digits == 0 || letters == 0 || matches!(word, "h2o" | "co2") {
        return false;
    }
    let split = word.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    let (head, tail) = word.split_at(split);
    // A number and then a unit, an ordinal or a time: `250mb`, `1080p`, `3pm`.
    if head.is_empty() {
        let suffix = tail.trim_start_matches(|c: char| c.is_ascii_digit());
        return !(suffix.chars().all(char::is_alphabetic) && AFTER_A_NUMBER.contains(&suffix));
    }
    // Paper, rooms, quarters and chip names (A4, B12, Q3, M2). A second group of
    // letters or digits, even in a short value like a7q4, must still be screened.
    if head.chars().count() == 1 && tail.len() <= 2 && tail.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    // The name of a thing and then its number: `iphone15`, `python3`, `ubuntu2204`.
    !(tail.chars().all(|c| c.is_ascii_digit()) && tail.len() <= 4 && THINGS.contains(&head))
}

/// Whether a folded text holds a word that looks like a secret (digits written `0`-`9`, lower case).
pub fn has_secret_shaped_word(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(is_secret_shaped)
}
