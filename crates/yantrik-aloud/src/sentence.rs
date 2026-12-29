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

/// A line with no end is cut after this many words (at its last comma if it has one).
pub const MAX_WORDS: usize = 40;

/// Stops of text that is written without spaces between sentences: no white space is waited for after them.
fn is_wide_stop(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '｡')
}

fn is_wide_closer(c: char) -> bool {
    matches!(c, '」' | '』' | '）' | '】' | '”' | '’' | '"' | '\'' | ')' | ']')
}

fn is_comma(c: char) -> bool {
    matches!(c, ',' | '，' | '、' | ';' | '；')
}

#[derive(Debug, Default)]
pub struct Sentencer {
    buf: String,
    /// Where the search goes on: everything before it holds no end (so a piece of one letter costs one step, not the whole line).
    pos: usize,
    words: usize,
    in_word: bool,
    /// Just after the last comma of the words so far.
    comma_at: usize,
}

impl Sentencer {
    /// More text of a line. Returns the sentences that are now complete.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buf.push_str(text);
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let rest = self.buf.split_off(end);
            let done = std::mem::replace(&mut self.buf, rest);
            self.restart_scan();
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
        self.restart_scan();
        let rest = rest.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    }

    fn restart_scan(&mut self) {
        self.pos = 0;
        self.words = 0;
        self.in_word = false;
        self.comma_at = 0;
    }

    /// Byte index just after the first complete sentence in the buffer, if one is complete. The search goes on from where it
    /// stopped: what it has passed is never looked at again, until a sentence is cut off the front.
    fn boundary(&mut self) -> Option<usize> {
        let len = self.buf.len();
        let mut i = self.pos;
        while i < len {
            let c = self.buf[i..].chars().next()?;
            if is_wide_stop(c) {
                let mut j = i + c.len_utf8();
                while let Some(d) = self.buf[j..].chars().next().filter(|d| is_wide_stop(*d) || is_wide_closer(*d)) {
                    j += d.len_utf8();
                }
                if j >= len {
                    // A closing mark may still come; the stop is a sentence's end all the same.
                    self.pos = i;
                    return Some(len);
                }
                return Some(j);
            }
            if matches!(c, '.' | '!' | '?' | '…') {
                // The whole run: `?!`, `...`, and the quotes or brackets that close the sentence.
                let run = &self.buf[i..];
                let j = i + run.char_indices().find(|(_, d)| !matches!(d, '.' | '!' | '?' | '…' | '"' | '\'' | ')' | ']' | '”' | '’' | '*' | '_')).map_or(run.len(), |(o, _)| o);
                // White space must follow, and then the next word's first character: until both are here, wait.
                if j >= len {
                    self.pos = i;
                    return None;
                }
                let after = &self.buf[j..];
                let k = j + after.char_indices().find(|(_, d)| !d.is_whitespace()).map_or(after.len(), |(o, _)| o);
                if k > j {
                    if k >= len {
                        self.pos = i;
                        return None;
                    }
                    let next = self.buf[k..].chars().next()?;
                    let ellipsis = self.buf[i..j].chars().filter(|d| matches!(d, '.' | '…')).count() >= 2 || c == '…';
                    let held_back = (ellipsis && next.is_lowercase()) || (c == '.' && j == i + 1 && !self.full_stop_ends(&self.buf[..i], next));
                    if !held_back {
                        return Some(j);
                    }
                }
                // `3.5`, `a.m`, `file.txt`, `Dr.`: not an end. The run is part of a word.
                self.in_word = true;
                i = j;
                continue;
            }
            if c.is_whitespace() {
                if std::mem::replace(&mut self.in_word, false) {
                    self.words += 1;
                    if self.words >= MAX_WORDS {
                        // No end in forty words: cut at the last comma, or here.
                        return Some(if self.comma_at > 0 { self.comma_at } else { i });
                    }
                }
            } else {
                self.in_word = true;
                if is_comma(c) {
                    self.comma_at = i + c.len_utf8();
                }
            }
            i += c.len_utf8();
            self.pos = i;
        }
        self.pos = len;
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
