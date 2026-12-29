//! One turn of the person's, as the speaker follows it: begun, answered in pieces, ended.
//!
//! Only a turn that began with the voice key or the microphone is read aloud ([`Origin::Spoken`], told by the
//! shell's `turn_source`, never guessed). A typed turn, and a turn a mind, a schedule or a program began, is silent
//! (but a new message is still a way to be quiet: [`Aloud::begin`] ends what was said).

use crate::budget::{Admit, Budget};
use crate::marks;
use crate::prose::Prose;
use crate::queue::{Aloud, Quiet};
use crate::speakable::speakable;
use crate::{ON_THE_SCREEN, THE_REST};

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
    /// A read of the turn keeps its answer on the screen.
    screen_only: bool,
}

impl Aloud {
    /// A turn begins. Whatever was said ends; only a spoken turn is then read aloud.
    pub fn begin_turn(&self, origin: Origin) -> Turn {
        let epoch = self.begin();
        let aloud = (origin == Origin::Spoken).then(|| self.clone());
        Turn { aloud, epoch, prose: Prose::default(), budget: Budget::default(), screen_only: false }
    }
}

impl Turn {
    /// Whether this turn is read aloud at all (it is spoken, and has not been made quiet).
    pub fn is_read_aloud(&self) -> bool {
        self.aloud.as_ref().is_some_and(|a| a.live(self.epoch))
    }

    /// The turn read this (a mark of `taint_scope`): from here its answer stays on the screen.
    pub fn note_read(&mut self, read: &str) {
        let Some(aloud) = &self.aloud else { return };
        if self.screen_only || !marks::keeps_on_screen(read) {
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

    /// The answer ended.
    pub fn finish(&mut self) {
        if !self.open() {
            return;
        }
        let sentences = self.prose.finish();
        self.say(sentences);
        if self.screen_only {
            self.queue(ON_THE_SCREEN.to_string());
        }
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
            let Some(text) = speakable(&raw) else { continue };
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
}
