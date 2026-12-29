//! What the bridge adds to a part of a page after the cut, counted while it is cut (#2049, web 3b, round 4).
//!
//! The bridge shows a page between two fence lines, and puts `| ` in front of every line a reader could take for a fence line
//! (`yos_web._fenced_text`): after any line break (`str.splitlines`), leading whitespace skipped, it starts with `---`. Each such
//! line grows by two bytes, two characters. A part cut to fit without counting them came out longer than the way can carry, and
//! the fence's closing line was cut away. Pure: one character at a time in, whether it completes a mark out.

/// The characters `str.splitlines` breaks a line at (`\r\n` is two breaks here, which marks nothing more).
fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// What each mark costs the part: `| `.
pub const MARK_BYTES: usize = 2;

/// Where in a line the text taken has got: still in its leading whitespace and dashes, or past them.
pub struct Marker {
    lead: bool,
    dashes: u8,
}

impl Marker {
    /// A part starts a line of its own, wherever in the page it starts.
    pub fn new() -> Self {
        Marker { lead: true, dashes: 0 }
    }

    /// The next character of the part. True when it completes `---` at the start of a line: the line is marked, and costs
    /// [`MARK_BYTES`] more, which is to be counted before the character is kept.
    pub fn feed(&mut self, c: char) -> bool {
        if is_break(c) {
            *self = Marker::new();
            return false;
        }
        if !self.lead {
            return false;
        }
        match c {
            '-' => {
                self.dashes += 1;
                if self.dashes == 3 {
                    self.lead = false;
                    return true;
                }
            }
            c if self.dashes == 0 && (c.is_whitespace() || c == '\x1f') => {}
            _ => self.lead = false,
        }
        false
    }

    /// The same, asked before the character is kept, so that it can be left out: does `c` complete a mark?
    pub fn would_mark(&self, c: char) -> bool {
        Marker { lead: self.lead, dashes: self.dashes }.feed(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str) -> usize {
        let mut m = Marker::new();
        text.chars().filter(|c| m.feed(*c)).count()
    }

    #[test]
    fn a_line_that_starts_with_three_dashes_is_one_mark_however_it_is_spaced_or_broken() {
        assert_eq!(marks("--- page ends ---"), 1);
        assert_eq!(marks("  ---x\n\t---\n"), 2);
        assert_eq!(marks("a\u{2028}---"), 1, "a line break a reader sees");
        assert_eq!(marks("\u{a0}---"), 1, "a no-break space leads");
        assert_eq!(marks("-- -\n----\n"), 1, "two dashes and a space are not it; four are, once");
        assert_eq!(marks("a --- b"), 0, "in the middle of a line it is nothing");
    }
}
