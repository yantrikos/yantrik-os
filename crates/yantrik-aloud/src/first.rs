//! The first sentence of a turn is made in two parts, so that the first sound comes sooner.

/// Only a sentence longer than this many characters is cut.
pub(crate) const LONGER_THAN: usize = 60;
/// The cut is at the first comma, colon or dash after this many characters.
pub(crate) const AFTER: usize = 20;

/// The sentence as one part, or as two: up to its first comma, colon or dash after twenty characters, and the rest.
pub(crate) fn first_parts(sentence: &str) -> Vec<String> {
    let text = sentence.trim();
    if text.chars().count() <= LONGER_THAN {
        return vec![text.to_string()];
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (n, &(at, c)) in chars.iter().enumerate().skip(AFTER) {
        let before = chars[n - 1].1;
        let after = chars.get(n + 1).map(|&(_, c)| c);
        if before.is_ascii_digit() && after.is_some_and(|c| c.is_ascii_digit()) {
            continue; // a year range, a number with a comma
        }
        let spaced = before.is_whitespace() && after.is_some_and(char::is_whitespace);
        // (head, rest) for a comma or colon before a space, and for a dash.
        let cut = match c {
            ',' | ':' if after.is_some_and(char::is_whitespace) => Some((&text[..at + 1], &text[at + 1..])),
            '\u{2014}' | '\u{2013}' => Some((&text[..at], &text[at + c.len_utf8()..])),
            '-' if spaced => Some((&text[..at], &text[at + 1..])),
            _ => None,
        };
        if let Some((head, rest)) = cut {
            let (head, rest) = (head.trim(), rest.trim());
            if head.chars().any(char::is_alphanumeric) && rest.chars().any(char::is_alphanumeric) {
                return vec![head.to_string(), rest.to_string()];
            }
        }
    }
    vec![text.to_string()]
}
