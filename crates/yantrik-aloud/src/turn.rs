//! One turn of the person's, as the speaker follows it: begun, answered in pieces, ended.
//!
//! Only a turn that began with the voice key or the microphone is read aloud ([`Origin::Spoken`], told by the
//! shell's `turn_source`, never guessed). A typed turn, and a turn a mind, a schedule or a program began, is silent
//! (but a new message is still a way to be quiet: [`Aloud::begin`] ends what was said).

use crate::allow;
use crate::budget::{Admit, Budget, SENTENCES};
use crate::codes;
use crate::marks;
use crate::prose::Prose;
use crate::queue::Aloud;
use crate::speakable::speak;
use crate::{CODE_ON_SCREEN, PRIVATE_CHAT, THE_REST};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The voice key or the microphone in the chat.
    Spoken,
    Typed,
    /// A mind, a schedule or a program began it.
    Program,
}

pub struct Turn {
    aloud: Option<Aloud>,
    epoch: u64,
    prose: Prose,
    budget: Budget,
    /// The chat holds a read that is not on the safe list: its answers stay on the screen.
    screen_only: bool,
    /// The chat is told that it is private, once; the shell says when that has been done.
    announce: bool,
    /// The screen was named for what was left out of this answer.
    code_named: bool,
    /// The person's question, for the judge.
    question: String,
    /// Finished sentences that wait for the judge: they are let go when the last letter or digit of the kept text is a letter, or the
    /// answer has ended.
    waiting: Vec<String>,
    /// The judge said yes: nothing that waited is said, nor anything after it in this answer.
    hidden: bool,
    /// Sentences the judge let go.
    seen: usize,
    /// Something of this answer was queued.
    said_any: bool,
    /// A mind that writes no marks answers (the built-in companion, and every mind but Yantrik Mind in 1a): its answers stay on the
    /// screen, with no word about it, since nothing can judge them.
    unmarked: bool,
}

impl Aloud {
    /// A turn begins. Whatever was said ends; only a spoken turn is then read aloud.
    pub fn begin_turn(&self, origin: Origin) -> Turn {
        let epoch = self.begin();
        let aloud = (origin == Origin::Spoken).then(|| self.clone());
        Turn { aloud, epoch, prose: Prose::default(), budget: Budget::default(), screen_only: false, announce: true, code_named: false, question: String::new(), waiting: Vec::new(), hidden: false, seen: 0, said_any: false, unmarked: false }
    }
}

impl Turn {
    /// Whether the chat has been told that it is private (false: say it at the end of this answer, once).
    pub fn announce_private(&mut self, on: bool) {
        self.announce = on;
    }

    /// Everything the chat has read so far, by name: one that is not on the safe list keeps this answer, and every later
    /// answer of the chat, on the screen. Say it again before each turn: the chat counts, not the turn.
    pub fn chat_reads<S: AsRef<str>>(&mut self, reads: &[S], kept: usize) {
        if marks::any_keeps_on_screen(reads, kept) {
            self.keep_on_screen();
        }
    }

    /// The person's question, for the judge: a secret word in it keeps the whole answer on the screen.
    pub fn question(&mut self, question: &str) {
        self.question.push(' ');
        self.question.push_str(question);
    }

    /// A mind that writes no marks answers this turn (`marks::reads_aloud_for` says which): its answers stay on the screen, always, and nothing is said about it.
    pub fn unmarked(&mut self) {
        self.unmarked = true;
        self.keep_on_screen();
    }

    fn keep_on_screen(&mut self) {
        let Some(aloud) = &self.aloud else { return };
        if self.screen_only {
            return;
        }
        self.screen_only = true;
        if aloud.live(self.epoch) {
            self.epoch = aloud.begin();
        }
    }

    /// More of the answer, in a piece of any size.
    pub fn push(&mut self, chunk: &str) {
        if !self.open() {
            return;
        }
        let sentences = self.prose.push(chunk);
        self.waiting.extend(sentences);
        self.judge(false);
    }

    /// A mind took back what it had streamed and wrote this instead: what was queued or said of the first is dropped, and
    /// the correction is read, once, as if it were all there was.
    pub fn replace(&mut self, whole: &str) {
        let Some(aloud) = &self.aloud else { return };
        if !aloud.live(self.epoch) {
            return;
        }
        self.epoch = aloud.begin();
        self.prose = Prose::default();
        self.budget = Budget::default();
        self.code_named = false;
        self.waiting.clear();
        self.hidden = false;
        self.seen = 0;
        self.push(whole);
    }

    /// The answer ended. True when the chat was told that it is private, which the shell then keeps from saying again.
    pub fn finish(&mut self) -> bool {
        if !self.open() {
            return false;
        }
        let sentences = self.prose.finish();
        self.waiting.extend(sentences);
        self.judge(true);
        // A call that was the whole answer: the person is told where the answer is.
        if self.prose.dropped_a_call() && !self.said_any && !self.screen_only {
            self.name_the_screen();
        }
        if self.screen_only && !self.unmarked && std::mem::take(&mut self.announce) {
            self.notice(PRIVATE_CHAT.to_string());
            return true;
        }
        false
    }

    /// Whether anything may still be said for this turn.
    fn open(&self) -> bool {
        let Some(aloud) = &self.aloud else { return false };
        if !aloud.live(self.epoch) {
            return false;
        }
        if !aloud.may_speak() {
            aloud.quiet();
            return false;
        }
        true
    }

    /// Asks the judge about the whole kept text, up to its last complete word (at the end: all of it), before anything that waits is said.
    /// Not while the last letter or digit of what is spoken is a digit: a run of digits is never half spoken, also not over a skipped line.
    fn judge(&mut self, ended: bool) {
        if self.screen_only || (self.waiting.is_empty() && !ended) {
            return;
        }
        // Six sentences have been let go, or the words are spent: nothing more is read, so the judge is not asked again (each ask reads
        // the whole kept text, and a hundred thousand characters of short lines would be asked about for every line).
        if !self.hidden && (self.seen >= SENTENCES || self.budget.spent()) {
            if !std::mem::take(&mut self.waiting).is_empty() && self.budget.rest() == Admit::TellRest {
                self.queue(THE_REST.to_string());
            }
            return;
        }
        let kept = self.prose.kept();
        if !ended && self.prose.spoken().chars().rev().find(|c| c.is_alphanumeric()).is_some_and(|c| !c.is_alphabetic()) {
            return;
        }
        let whole = if ended || !kept.ends_with(char::is_alphanumeric) { kept } else { kept.trim_end_matches(char::is_alphanumeric) };
        if self.hidden || codes::hidden(&self.question, whole, self.prose.spoken()) {
            let anything = self.hidden || !self.waiting.is_empty() || !kept.trim().is_empty();
            self.hidden = true;
            self.waiting.clear();
            if anything {
                self.name_the_screen();
            }
            return;
        }
        self.seen += self.waiting.len();
        for raw in std::mem::take(&mut self.waiting) {
            self.say(&raw);
        }
    }

    /// "It's on the screen.", once per answer.
    fn name_the_screen(&mut self) {
        if !std::mem::replace(&mut self.code_named, true) {
            self.admit(CODE_ON_SCREEN.to_string());
        }
    }

    /// One sentence that the judge let go: as the voice would say it, unless it is "Allow" or the desktop's voice. A sentence that was left
    /// out whole, or lost a word on the way (a formula), has the screen named for it.
    fn say(&mut self, raw: &str) {
        let (spoken, left) = speak(raw);
        let refused = spoken.as_deref().is_some_and(allow::refuses);
        let text = spoken.filter(|_| !refused);
        if let Some(text) = text {
            self.admit(text);
        }
        if refused || left {
            self.name_the_screen();
        }
    }

    fn admit(&mut self, line: String) {
        match self.budget.admit(&line) {
            Admit::Say => {
                self.said_any = true;
                self.queue(line);
            }
            Admit::TellRest => self.queue(THE_REST.to_string()),
            Admit::Nothing => {}
        }
    }

    fn queue(&mut self, text: String) {
        if let Some(aloud) = &self.aloud {
            aloud.enqueue(self.epoch, text);
        }
    }

    fn notice(&mut self, text: String) {
        if let Some(aloud) = &self.aloud {
            aloud.enqueue_notice(self.epoch, text);
        }
    }
}
