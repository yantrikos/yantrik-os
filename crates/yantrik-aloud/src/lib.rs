//! An answer to a spoken request, read aloud (#2111, part 1a).
//!
//! * [`prose`]: what a reply says for a person, as it arrives (no code, table, thinking or step line);
//! * [`sentence`]: the cut into sentences (`Dr.`, `3.5`, `10 a.m.`);
//! * [`speakable`]: one sentence made fit to be heard (a link is "a link", no marks, no emoji);
//! * [`budget`]: how much is read before "The rest is on the screen.";
//! * [`marks`]: which reads of a turn keep its answer on the screen (never decided from the words);
//! * [`queue`]: one queue, one voice, the next sentence made while one is said, quiet at once.

pub mod budget;
pub mod marks;
pub mod prose;
pub mod queue;
pub mod sentence;
pub mod speakable;
pub mod turn;

pub use queue::{Aloud, Gate, Sound, Voice};
pub use turn::{Origin, Turn};

/// Said once, after the sentences that fit, when more was written.
pub const THE_REST: &str = "The rest is on the screen.";
/// Said instead of the answer to a turn in which mail, a vault or a card was read.
pub const ON_THE_SCREEN: &str = "I've put it on the screen.";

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
