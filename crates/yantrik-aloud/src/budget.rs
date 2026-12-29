//! How much of an answer is read: at most three sentences or 40 words, whichever is later at a sentence's end.

pub const SENTENCES: usize = 3;
pub const WORDS: usize = 40;

#[derive(Debug, Default)]
pub struct Budget {
    said: usize,
    words: usize,
    rest_told: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Admit {
    /// Read this sentence.
    Say,
    /// The budget was spent before this sentence: tell once that the rest is on the screen.
    TellRest,
    /// The rest was told already: read nothing more.
    Nothing,
}

impl Budget {
    /// A sentence arrived.
    pub fn admit(&mut self, sentence: &str) -> Admit {
        if self.said >= SENTENCES && self.words >= WORDS {
            return if std::mem::replace(&mut self.rest_told, true) { Admit::Nothing } else { Admit::TellRest };
        }
        self.said += 1;
        self.words += sentence.split_whitespace().count();
        Admit::Say
    }
}
