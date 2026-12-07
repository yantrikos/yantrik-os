//! The words of a notice made plain and bounded: cut by words, stripped of controls, one line.

use super::{clamp, MAX_BODY_CHARS, MAX_BODY_NEWLINES, MAX_BODY_WORDS};

/// Cut `s` after `max` words, counted by whitespace, keeping the text as it was written up to the
/// cut. Answers the text and whether anything was cut.
///
/// The cut lands on a character boundary because it is taken where a word starts, so it can
/// never split a UTF-8 sequence; the character bound is applied after it with [`clamp`].
pub fn clamp_words(s: &str, max: usize) -> (String, bool) {
    let mut words = 0;
    let mut in_word = false;
    for (at, c) in s.char_indices() {
        if c.is_whitespace() {
            in_word = false;
        } else if !in_word {
            in_word = true;
            words += 1;
            if words > max {
                return (s[..at].trim_end().to_string(), true);
            }
        }
    }
    (s.to_string(), false)
}

/// Characters that change how the text around them is drawn rather than being text: the bidi
/// embeddings, overrides, isolates and marks. `a\u{202E}gpj.exe` draws as `aexe.jpg`.
pub(super) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A mind's text, made plain before it is stored: every bidi control and every control character
/// becomes a space, and so do the line and paragraph separators, except `\n`, which survives
/// only where `newlines` allows it — the first `newlines` of them; later ones become spaces too.
///
/// The shell draws these words as plain text, but plain text still obeys U+202E and still breaks
/// at CR: a body could reverse its own tail, or put a fake "Sent by … · verified" line under the
/// real one. And the store keeps the record and `describe` hands it out, so it is cleaned here,
/// once, rather than wherever it is drawn.
pub fn plain(s: &str, newlines: usize) -> String {
    let mut kept = 0;
    s.chars()
        .map(|c| {
            if c == '\n' && kept < newlines {
                kept += 1;
                '\n'
            } else if c.is_control() || is_bidi_control(c) || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// One line: the first, cut to `max` characters. Answers the line and whether anything was lost.
pub fn one_line(s: &str, max: usize) -> (String, bool) {
    let s = plain(s, usize::MAX);
    let trimmed = s.trim();
    let first = trimmed.lines().next().unwrap_or_default().trim();
    let line = clamp(first, max);
    let cut = line.len() != trimmed.len();
    (line, cut)
}

/// A body: 45 words and 400 characters, whichever is shorter.
pub fn clamp_body(s: &str) -> (String, bool) {
    let cleaned = plain(s, MAX_BODY_NEWLINES);
    let trimmed = cleaned.trim();
    let (words, cut_words) = clamp_words(trimmed, MAX_BODY_WORDS);
    let body = clamp(&words, MAX_BODY_CHARS);
    let cut = cut_words || body.len() != words.len();
    (body, cut)
}
