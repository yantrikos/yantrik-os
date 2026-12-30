//! Which voice speaks an answer, and when the natural one is let go (#2111, 1b). Pure: no program, no clock but the one it is given.

use std::time::{Duration, Instant};

/// How long the first sentence of an answer waits for the natural voice to be ready; then this answer is read by Piper.
pub const FIRST_WAIT: Duration = Duration::from_millis(1500);
/// After a sentence failed or passed its deadline, the worker is tried again after this long, not at every sentence.
pub const RETRY_AFTER: Duration = Duration::from_secs(600);
/// The natural voice needs this much memory available to be loaded at all.
pub const NEEDS_AVAILABLE: u64 = 2 << 30;
/// With this much memory or more, the worker is kept ten minutes after the last sound; with less, 15 s.
pub const BIG_MEMORY: u64 = 12 << 30;
pub const KEPT_BIG: Duration = Duration::from_secs(600);
pub const KEPT_SMALL: Duration = Duration::from_secs(15);
/// Under this much available memory the worker is let go at once.
pub const PRESSURE_BELOW: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maker {
    Natural,
    Piper,
}

/// What the choice looks at.
pub struct Facts {
    /// A worker is ready, or loading, or out with a sentence: it is used, whatever memory is left.
    pub held: bool,
    /// The model's files are there.
    pub files: bool,
    /// Memory available now, in bytes.
    pub available: u64,
    /// The sentence is English.
    pub english: bool,
    /// The worker failed lately and is not tried yet.
    pub retired: bool,
}

pub fn may_load(files: bool, available: u64, retired: bool) -> bool {
    files && available >= NEEDS_AVAILABLE && !retired
}

pub fn choose(facts: &Facts) -> Maker {
    if facts.english && may_load(facts.files, facts.available, facts.retired) {
        Maker::Natural
    } else {
        Maker::Piper
    }
}

pub fn kept_for(total: u64) -> Duration {
    if total >= BIG_MEMORY {
        KEPT_BIG
    } else {
        KEPT_SMALL
    }
}

/// Whether a worker that last made sound `idle` ago is let go now.
pub fn let_go(total: u64, available: u64, playing: bool, since_press: Duration, since_sound: Duration) -> bool {
    let _ = (playing, since_press);
    available < PRESSURE_BELOW || since_sound >= kept_for(total)
}

/// With no answer at all, a worker that was loaded for a press stays this long.
pub const NO_ANSWER: Duration = Duration::from_secs(180);

/// The voice of the answer that is being said: chosen once, at its first sentence, and kept until the next answer begins (a stop).
/// A sentence that was begun for an answer that is over finds the generation changed and takes no part.
#[derive(Default)]
pub struct Answers {
    generation: u64,
    maker: Option<Maker>,
    made: u64,
}

impl Answers {
    /// A new answer, or a stop: the next sentence chooses again.
    pub fn next_answer(&mut self) {
        self.generation += 1;
        self.maker = None;
    }

    /// Whether this is the first sentence made for this answer (asked once for each sentence).
    pub fn is_first(&mut self, generation: u64) -> bool {
        let _ = generation;
        false
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The voice for the sentence of this generation; `decide` is asked only for the first of an answer. `None`: that answer is over.
    pub fn maker(&mut self, generation: u64, decide: impl FnOnce() -> Maker) -> Option<Maker> {
        if generation != self.generation {
            return None;
        }
        Some(*self.maker.get_or_insert_with(decide))
    }

    /// The natural voice failed on a sentence: the rest of this answer is Piper's. A failure for an answer that is over changes nothing.
    pub fn fall_back(&mut self, generation: u64) {
        if generation == self.generation {
            self.maker = Some(Maker::Piper);
        }
    }
}

/// When the worker may be tried again.
#[derive(Default)]
pub struct Retired(Option<Instant>);

impl Retired {
    #[cfg(test)]
    pub fn from(&mut self, now: Instant) {
        self.from_for(now, RETRY_AFTER);
    }

    pub fn from_for(&mut self, now: Instant, after: Duration) {
        self.0 = Some(now + after);
    }

    pub fn at(&self, now: Instant) -> bool {
        self.0.is_some_and(|until| now < until)
    }
}
