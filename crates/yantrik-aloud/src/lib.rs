//! An answer to a spoken request, read aloud (#2111, part 1a).
//!
//! * [`prose`] and [`sentence`]: what a reply says for a person, as it arrives, cut into sentences;
//! * [`speakable`] (with `speech`): one sentence made fit to be heard, and what was left out of it;
//! * [`marks`]: the safe reads, by name; [`codes`] (with `digits`): one judge over the answer as written, asked before anything is said: secrets stay on the screen; `allow`: "Allow" and the desktop's voice, never;
//! * [`budget`]: how much is read before "The rest is on the screen."; [`ending`]: the voice's programs, ended off the thread that asks;
//! * [`queue`]: one queue, one voice, the next sentence made while one is said, quiet at once, the first sentence of a turn in two parts for a voice that asks (`first`); [`turn`]: one turn, begun, answered, ended.

mod allow;
mod first;
pub mod ending;
pub mod budget;
pub mod codes;
mod digits;
mod mixed;
pub mod heard;
pub mod looked;
pub mod marks;
pub mod prose;
pub mod queue;
pub mod sentence;
pub mod speakable;
mod speech;
pub mod turn;
pub mod windows;

pub use queue::{Aloud, Gate, Sound, Voice};
/// Whether a sentence is English: the natural voice speaks nothing else.
pub use speech::english;
pub use heard::{Heard, Verdict, Why};
pub use marks::Kind;
pub use turn::{Origin, ScreenNote, Turn};

/// Said once, after the sentences that fit, when more was written.
pub const THE_REST: &str = "The rest is on the screen.";
/// Said each time, in place of the answer of a turn that read something ordinary (a command's output, the screen, a memory).
pub const ON_SCREEN: &str = "That is on the screen.";
/// The quiet line under such an answer.
pub const THIS_ANSWER_LINE: &str = "This answer is on the screen because of what was just read. The next one can be read aloud.";
pub const CODE_ON_SCREEN: &str = "It's on the screen.";

#[cfg(test)]
mod first_tests;
#[cfg(test)]
mod ending_tests;
#[cfg(test)]
mod speech_tests;
#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod looked_tests;
#[cfg(test)]
mod heard_tests;
#[cfg(test)]
mod round2_tests;
#[cfg(test)]
mod secrets_tests;
#[cfg(test)]
mod long_chat_tests;
#[cfg(test)]
mod prose_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod sentence_tests;
#[cfg(test)]
mod speakable_tests;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod table_tests;
