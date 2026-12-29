//! Digits of every script as the digits `0`-`9`, and digit words ("four eight two one").

/// The code point of the zero of each script that has digits of its own (Arabic-Indic, Devanagari, Thai, full width, ...).
const ZEROS: &[u32] = &[
    0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810,
    0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
];

/// The value of a digit of any script.
pub fn digit_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return c.to_digit(10);
    }
    let cp = c as u32;
    ZEROS.iter().find(|z| (**z..**z + 10).contains(&cp)).map(|z| cp - z)
}

/// The text with every digit written as `0`-`9`.
pub fn ascii_digits(s: &str) -> String {
    s.chars().map(|c| digit_value(c).and_then(|d| char::from_digit(d, 10)).unwrap_or(c)).collect()
}

/// Digit words in English, German and Spanish, accents folded (`fünf` is `funf`). Other languages are not listed: they are not checked.
const WORDS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "null", "eins", "zwei", "drei", "vier", "funf", "sechs", "sieben",
    "acht", "neun", "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve",
];

/// The most digit words that stand one after the other (separated by anything that is not a letter or digit) in a folded lower-case text.
pub fn digit_words_in_a_row(text: &str) -> usize {
    let (mut run, mut best) = (0, 0);
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        run = if WORDS.contains(&word) { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}
