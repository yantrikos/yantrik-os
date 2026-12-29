//! The cut into sentences, as text arrives in pieces of any size (the middle of a word included).
//!
//! A sentence ends at `.`, `!` or `?` (and the quotes or brackets that close it) when white space follows and then
//! a word begins; it also ends where a line ends (a heading, a list's point). `Dr.`, `3.5`, `10 a.m.`, `e.g.` and a
//! single initial do not end one. The end is only known when the next word's first letter has arrived, so that
//! `10 a.m. tomorrow` is not cut after `a.m.`.
//!
//! The text is looked at once: a run of one sign (dots, spaces, quotes) is followed as it grows and never searched again, and
//! a piece is cut at [`MAX_CHARS`], so that no text can make the search long.

/// Words whose full stop does not end a sentence, whatever follows.
const ABBREVIATIONS: &[&str] = &[
    "dr", "mr", "mrs", "ms", "prof", "sr", "jr", "st", "vs", "mt", "no", "fig", "inc", "ltd", "co", "approx", "e.g", "i.e", "cf", "dept", "est",
];
/// Words whose full stop ends a sentence only when a capital letter follows.
const OFTEN_LAST: &[&str] = &["etc", "a.m", "p.m", "am", "pm", "u.s", "u.k"];

/// A line with no end is cut after this many words (at its last comma if it has one).
pub const MAX_WORDS: usize = 40;

/// A piece is never longer than this many characters, whatever it is: cut at its last space if it has one.
pub const MAX_CHARS: usize = 300;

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

fn is_run(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\u{2026}' | '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}' | '*' | '_')
}

/// A run of stops (`...`, `?!`, and the quotes or brackets that close the sentence) that has begun, and the white space after it.
#[derive(Debug, Clone, Copy)]
struct Stop {
    /// Where the run begins, and how long it is so far in bytes.
    at: usize,
    len: usize,
    first: char,
    dots: usize,
    /// White space came after the run; the next word's first character decides.
    space: bool,
    /// The run is over (a character that is not of it came, white space or not).
    over: bool,
}

#[derive(Debug, Default)]
pub struct Sentencer {
    buf: String,
    /// Where the search goes on, and how many characters are before it: what it has passed is never looked at again, until a
    /// piece is cut off the front.
    pos: usize,
    chars: usize,
    words: usize,
    in_word: bool,
    /// Just after the last comma of the words so far, and where the last white space begins.
    comma_at: usize,
    space_at: Option<usize>,
    stop: Option<Stop>,
}

impl Sentencer {
    /// More text of a line. Returns the sentences that are now complete.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buf.push_str(if self.buf.is_empty() { text.trim_start() } else { text });
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let rest = self.buf.split_off(end);
            let done = std::mem::replace(&mut self.buf, rest.trim_start().to_string());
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
        *self = Sentencer { buf: std::mem::take(&mut self.buf), ..Sentencer::default() };
    }

    /// Byte index just after the first complete sentence in the buffer, if one is complete.
    fn boundary(&mut self) -> Option<usize> {
        let len = self.buf.len();
        while self.pos < len {
            let i = self.pos;
            if self.chars >= MAX_CHARS {
                return Some(self.out_of_a_run(self.space_at.unwrap_or(i)));
            }
            let c = self.buf[i..].chars().next()?;
            if let Some(end) = self.in_stop(c) {
                return end;
            }
            self.pos += c.len_utf8();
            self.chars += 1;
        }
        None
    }

    /// One character `c` at `pos`. `Some(answer)` when the search is over (`answer` is the end of a sentence), `None` when `c` was
    /// taken in and the search goes on.
    fn in_stop(&mut self, c: char) -> Option<Option<usize>> {
        let i = self.pos;
        if let Some(mut st) = self.stop {
            if !st.over && is_run(c) {
                st.len += c.len_utf8();
                st.dots += usize::from(matches!(c, '.' | '\u{2026}'));
                self.stop = Some(st);
                return None;
            }
            st.over = true;
            if c.is_whitespace() {
                st.space = true;
                self.stop = Some(st);
                self.space_at = Some(i);
                return None;
            }
            // `c` is the first character of what follows the run (with no white space between: `3.5`, `file.txt`).
            self.stop = None;
            self.in_word = true;
            if st.space {
                let ellipsis = st.dots >= 2 || st.first == '\u{2026}';
                let held_back = (ellipsis && c.is_lowercase()) || (st.first == '.' && st.len == 1 && !self.full_stop_ends(&self.buf[..st.at], c));
                if !held_back {
                    return Some(Some(st.at + st.len));
                }
                // The white space after it still ends a word.
                if self.count_word() {
                    return Some(Some(self.cut_at(i)));
                }
                self.in_word = true;
            }
        }
        if is_wide_stop(c) {
            // A closing mark may still come; the stop is a sentence's end all the same.
            let mut j = i + c.len_utf8();
            let mut n = self.chars + 1;
            while let Some(d) = self.buf[j..].chars().next().filter(|d| (is_wide_stop(*d) || is_wide_closer(*d)) && n < MAX_CHARS) {
                j += d.len_utf8();
                n += 1;
            }
            return Some(Some(j));
        }
        if matches!(c, '.' | '!' | '?' | '\u{2026}') {
            self.stop = Some(Stop { at: i, len: c.len_utf8(), first: c, dots: usize::from(matches!(c, '.' | '\u{2026}')), space: false, over: false });
        } else if c.is_whitespace() {
            self.space_at = Some(i);
            if self.count_word() {
                return Some(Some(self.cut_at(i)));
            }
        } else {
            self.in_word = true;
            if is_comma(c) {
                self.comma_at = i + c.len_utf8();
            }
        }
        None
    }

    /// A word ends here. True when forty words have passed without an end.
    fn count_word(&mut self) -> bool {
        if std::mem::replace(&mut self.in_word, false) {
            self.words += 1;
            return self.words >= MAX_WORDS;
        }
        false
    }

    /// No end in forty words: cut at the last comma, or here.
    fn cut_at(&self, here: usize) -> usize {
        self.out_of_a_run(if self.comma_at > 0 { self.comma_at } else { here })
    }

    /// A cut that falls inside a run of digits (`4111 1111 1111 1111`) is moved back to where the run begins, so that a run is never cut.
    fn out_of_a_run(&self, at: usize) -> usize {
        let (before, after) = (&self.buf[..at], &self.buf[at..]);
        let joins = |c: char| c.is_ascii_digit() || !(c.is_alphanumeric() || c.is_control());
        let (last, first) = (before.trim_end().chars().next_back(), after.trim_start().chars().next());
        if !(last.is_some_and(|c| c.is_ascii_digit()) && first.is_some_and(|c| c.is_ascii_digit())) {
            return at;
        }
        match before.char_indices().rev().take(40).take_while(|(_, c)| joins(*c)).last() {
            Some((start, _)) if start > 0 => start,
            _ => at,
        }
    }

    /// The text held ends in a digit: the line that ended may go on in a run of digits.
    pub fn ends_in_digits(&self) -> bool {
        self.buf.trim_end().ends_with(|c: char| c.is_ascii_digit())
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
            return next.is_uppercase() || !(next.is_alphabetic() || next.is_ascii_digit());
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
