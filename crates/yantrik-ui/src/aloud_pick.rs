//! Which voice speaks an answer, and when the natural one is let go (#2111, 1b). Pure: no program, no clock but the one it is given.

use std::time::{Duration, Instant};

/// How long the first sentence of an answer waits for the natural voice to be ready; then this answer is read by Piper.
pub const FIRST_WAIT: Duration = Duration::from_millis(1500);
/// After a sentence failed or passed its deadline, the worker is tried again after this long, not at every sentence.
pub const RETRY_AFTER: Duration = Duration::from_secs(600);
/// To be loaded, the natural voice needs this much memory available: 1.5 GiB (the model of 178 MB takes 404 MB, measured; the ears load
/// beside it). A worker that is ready is used whatever is left: the memory it holds is no longer free.
pub const NEEDS_AVAILABLE: u64 = (3 << 30) / 2;
/// With this much memory or more, the worker is kept ten minutes after the last sound; with less, 15 s.
pub const BIG_MEMORY: u64 = 12 << 30;
pub const KEPT_BIG: Duration = Duration::from_secs(600);
pub const KEPT_SMALL: Duration = Duration::from_secs(15);
/// Under this much available memory the worker is let go at once (as the ears are).
pub const PRESSURE_BELOW: u64 = 512 << 20;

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
    if facts.english && facts.files && !facts.retired && (facts.held || facts.available >= NEEDS_AVAILABLE) {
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

/// Whether a worker is let go now. At once under pressure. Never while a sound of the answer plays, nor while a turn is open
/// ([`turn_open`]). Otherwise `kept_for` after the end of the last sound.
pub fn let_go(total: u64, available: u64, playing: bool, turn_open: bool, since_sound: Duration) -> bool {
    if available < PRESSURE_BELOW {
        return true;
    }
    !playing && !turn_open && since_sound >= kept_for(total)
}

/// A turn is open from the press for three minutes (the answer to it may be on its way), and no longer once a sound of it has ended.
pub fn turn_open(since_press: Duration, answered: bool) -> bool {
    !answered && since_press < NO_ANSWER
}

/// With no answer at all, a worker that was loaded for a press stays this long.
pub const NO_ANSWER: Duration = Duration::from_secs(180);

/// Under this many seconds of sound for each second of work, the first line that the worker says was slow. It is a short one and the first,
/// so it is dearer than a sentence of an answer: 1.75 to 2.1 where long sentences come at 2.3 to 2.65 (measured with the real model).
pub const MIN_SPEED: f32 = 1.2;
/// A sentence with at least this many seconds of sound is judged while the answer is made.
pub const JUDGED_FROM: f32 = 2.0;
pub const SLOW_IN_A_ROW: u32 = 3;
/// A machine found too slow is tried again after this long: it may have been busy, or on battery, and many are not started anew for weeks.
/// Hours that it is awake (the clock stands still in sleep); "Try it" in Settings measures at once.
pub const SLOW_FOR: Duration = Duration::from_secs(6 * 3600);

/// What is known of this machine's speed. One slow moment is not a slow machine: `SLOW_IN_A_ROW` first lines, at as many presses, or as many
/// long sentences, each made more slowly than it is long.
#[derive(Default)]
pub struct Pace {
    lines: u32,
    sentences: u32,
    slow_until: Option<Instant>,
}

impl Pace {
    /// A first line was made at `speed` (`None`: not in its time). Whether the voice is used for this press.
    pub fn first_line(&mut self, speed: Option<f32>, now: Instant, slow_for: Duration) -> bool {
        let fast = speed.is_some_and(|s| s >= MIN_SPEED);
        self.lines = if fast { 0 } else { self.lines + 1 };
        self.judge(self.lines, now, slow_for);
        fast
    }

    /// A long sentence of an answer was made at `speed`.
    pub fn sentence(&mut self, speed: f32, now: Instant, slow_for: Duration) {
        self.sentences = if speed >= 1.0 { 0 } else { self.sentences + 1 };
        self.judge(self.sentences, now, slow_for);
    }

    fn judge(&mut self, in_a_row: u32, now: Instant, slow_for: Duration) {
        if in_a_row >= SLOW_IN_A_ROW {
            *self = Pace { slow_until: Some(now + slow_for), ..Pace::default() };
        }
    }

    pub fn too_slow(&self, now: Instant) -> bool {
        self.slow_until.is_some_and(|until| now < until)
    }
}
/// What Settings says where the machine is too slow.
pub const TOO_SLOW: &str = "This computer is too slow for the natural voice, so Lessac reads.";

/// Seconds of sound in so many bytes (16-bit mono at the worker's rate).
pub fn seconds(sound_bytes: usize) -> f32 {
    sound_bytes as f32 / 2.0 / yantrik_speaking::RATE as f32
}

/// Seconds of sound for each second of work. The work alone: not the waiting for the pipe or for another sentence.
pub fn speed(sound_bytes: usize, work: Duration) -> f32 {
    seconds(sound_bytes) / work.as_secs_f32().max(0.001)
}

/// The voice of the answer that is being said: chosen once, at its first sentence, and kept until the next answer begins (a stop).
/// A sentence that was begun for an answer that is over finds the generation changed and takes no part.
#[derive(Default)]
pub struct Answers {
    generation: u64,
    maker: Option<Maker>,
}

impl Answers {
    /// A new answer, or a stop: the next sentence chooses again.
    pub fn next_answer(&mut self) {
        self.generation += 1;
        self.maker = None;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The voice for the sentence of this generation; `decide` is used only for the first of an answer. `None`: that answer is over.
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
