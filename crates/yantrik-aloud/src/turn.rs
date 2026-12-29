//! One turn of the person's, as the speaker follows it: begun, answered in pieces, ended.
//!
//! Only a turn that began with the voice key or the microphone is read aloud ([`Origin::Spoken`], told by the
//! shell's `turn_source`, never guessed). A typed turn, and a turn a mind, a schedule or a program began, is silent
//! (but a new message is still a way to be quiet: [`Aloud::begin`] ends what was said).

use crate::budget::{Admit, Budget};
use crate::codes::{self, Watch};
use crate::marks;
use crate::prose::Prose;
use crate::queue::{Aloud, Quiet};
use crate::speakable::speakable;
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
    /// A sentence of this answer was left out for a secret, and the screen was named for it.
    code_named: bool,
    watch: Watch,
    /// The question named a secret: the whole answer stays on the screen.
    secret_question: bool,
    /// The built-in companion answers: its answers stay on the screen, with no word about it (it writes no marks, so nothing can judge it).
    built_in: bool,
}

impl Aloud {
    /// A turn begins. Whatever was said ends; only a spoken turn is then read aloud.
    pub fn begin_turn(&self, origin: Origin) -> Turn {
        let epoch = self.begin();
        let aloud = (origin == Origin::Spoken).then(|| self.clone());
        Turn { aloud, epoch, prose: Prose::default(), budget: Budget::default(), screen_only: false, announce: true, code_named: false, watch: Watch::default(), secret_question: false, built_in: false }
    }
}

impl Turn {
    /// Whether this turn is read aloud at all (it is spoken, and has not been made quiet).
    pub fn is_read_aloud(&self) -> bool {
        self.aloud.as_ref().is_some_and(|a| a.live(self.epoch))
    }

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

    /// The person's question: a secret word in it keeps the whole answer on the screen.
    pub fn question(&mut self, question: &str) {
        self.secret_question |= codes::question_asks_for_a_secret(question);
    }

    /// The built-in companion answers this turn: in 1a its answers stay on the screen, always, and nothing is said about it.
    pub fn built_in(&mut self) {
        self.built_in = true;
        self.keep_on_screen();
    }

    /// The chat read this just now (a mark of `taint_scope`).
    pub fn note_read(&mut self, read: &str) {
        if marks::keeps_on_screen(read) {
            self.keep_on_screen();
        }
    }

    fn keep_on_screen(&mut self) {
        let Some(aloud) = &self.aloud else { return };
        if self.screen_only {
            return;
        }
        self.screen_only = true;
        if aloud.live(self.epoch) {
            self.epoch = aloud.restart();
        }
    }

    /// More of the answer, in a piece of any size.
    pub fn push(&mut self, chunk: &str) {
        if !self.open() {
            return;
        }
        let sentences = self.prose.push(chunk);
        self.say(sentences);
    }

    /// A mind took back what it had streamed and wrote this instead: what was queued or said of the first is dropped, and
    /// the correction is read, once, as if it were all there was.
    pub fn replace(&mut self, whole: &str) {
        let Some(aloud) = &self.aloud else { return };
        if !aloud.live(self.epoch) {
            return;
        }
        self.epoch = aloud.restart();
        self.prose = Prose::default();
        self.budget = Budget::default();
        self.code_named = false;
        self.watch = Watch::default();
        self.push(whole);
    }

    /// The answer ended. True when the chat was told that it is private, which the shell then keeps from saying again.
    pub fn finish(&mut self) -> bool {
        if !self.open() {
            return false;
        }
        let sentences = self.prose.finish();
        self.say(sentences);
        if self.screen_only && !self.built_in && std::mem::take(&mut self.announce) {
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
            aloud.quiet(Quiet::Gate);
            return false;
        }
        true
    }

    fn say(&mut self, sentences: Vec<String>) {
        if self.screen_only {
            return;
        }
        for raw in sentences {
            let hidden = self.watch.leaves_out(&raw) || self.secret_question;
            let text = if hidden {
                // However the answer came to be, a secret is not said: the screen is named once, in its place.
                if std::mem::replace(&mut self.code_named, true) {
                    continue;
                }
                CODE_ON_SCREEN.to_string()
            } else {
                match speakable(&raw) {
                    Some(text) => text,
                    None => continue,
                }
            };
            match self.budget.admit(&text) {
                Admit::Say => self.queue(text),
                Admit::TellRest => self.queue(THE_REST.to_string()),
                Admit::Nothing => {}
            }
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
