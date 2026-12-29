//! The cut into sentences, as text arrives in pieces of any size (the middle of a word included).
//!
//! A sentence ends at `.`, `!` or `?` (and the quotes or brackets that close it) when white space follows and then
//! a word begins; it also ends where a line ends (a heading, a list's point). `Dr.`, `3.5`, `10 a.m.`, `e.g.` and a
//! single initial do not end one. The end is only known when the next word's first letter has arrived, so that
//! `10 a.m. tomorrow` is not cut after `a.m.`.

/// Words whose full stop does not end a sentence, whatever follows.
const ABBREVIATIONS: &[&str] = &[
    "dr", "mr", "mrs", "ms", "prof", "sr", "jr", "st", "vs", "mt", "no", "fig", "inc", "ltd", "co", "approx", "e.g", "i.e", "cf", "dept", "est",
];
/// Words whose full stop ends a sentence only when a capital letter follows.
const OFTEN_LAST: &[&str] = &["etc", "a.m", "p.m", "am", "pm", "u.s", "u.k"];

#[derive(Debug, Default)]
pub struct Sentencer {
    buf: String,
}

impl Sentencer {
    /// More text of a line. Returns the sentences that are now complete.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buf.push_str(text);
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let rest = self.buf.split_off(end);
            let done = std::mem::replace(&mut self.buf, rest);
            let done = done.trim();
            if !done.is_empty() {
                out.push(done.to_string());
            }
        }
        out
    }

    /// The line ended (or the answer did): what is held is a sentence.
    pub fn flush(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.buf);
        let rest = rest.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    }

    /// Byte index just after the first complete sentence in the buffer, if one is complete.
    fn boundary(&self) -> Option<usize> {
        let chars: Vec<(usize, char)> = self.buf.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            let (at, c) = chars[i];
            if !matches!(c, '.' | '!' | '?' | '…') {
                i += 1;
                continue;
            }
            // The whole run: `?!`, `...`, and the quotes or brackets that close the sentence.
            let mut j = i + 1;
            while j < chars.len() && matches!(chars[j].1, '.' | '!' | '?' | '…' | '"' | '\'' | ')' | ']' | '”' | '’' | '*' | '_') {
                j += 1;
            }
            // White space must follow, and then the next word's first character: until both are here, wait.
            let mut k = j;
            while k < chars.len() && chars[k].1.is_whitespace() {
                k += 1;
            }
            if j >= chars.len() || k == j {
                if j >= chars.len() {
                    return None;
                }
                i = j;
                continue; // `3.5`, `a.m`, `file.txt`: no white space after.
            }
            if k >= chars.len() {
                return None;
            }
            let next = chars[k].1;
            let run_end = chars.get(j).map_or(self.buf.len(), |(b, _)| *b);
            let ellipsis = chars[i..j].iter().filter(|(_, d)| matches!(d, '.' | '…')).count() >= 2 || c == '…';
            if ellipsis && next.is_lowercase() {
                i = j;
                continue;
            }
            if c == '.' && j == i + 1 && !self.full_stop_ends(&self.buf[..at], next) {
                i = j;
                continue;
            }
            return Some(run_end);
        }
        None
    }

    /// Whether a single full stop after `before` ends the sentence, given the first character of what follows.
    fn full_stop_ends(&self, before: &str, next: char) -> bool {
        let word: String = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
        let word = word.trim_start_matches('.').to_lowercase();
        if word.is_empty() {
            return true;
        }
        if word.chars().all(|c| c.is_ascii_digit()) {
            // `3.` alone is a list's number or the end of a sentence about a number; the line-end rule handles lists.
            return next.is_uppercase() || !next.is_alphabetic();
        }
        let mut letters = word.chars().filter(|c| c.is_alphabetic());
        if word.chars().count() == 1 && letters.next().is_some() {
            return false; // an initial: `J. Smith`
        }
        if ABBREVIATIONS.contains(&word.as_str()) {
            return false;
        }
        if OFTEN_LAST.contains(&word.as_str()) {
            return next.is_uppercase();
        }
        true
    }
}
