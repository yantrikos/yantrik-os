//! An answer to a spoken request, read aloud (#2111, part 1a).
//!
//! * [`prose`]: what a reply says for a person, as it arrives (no code, table, thinking or step line);
//! * [`sentence`]: the cut into sentences (`Dr.`, `3.5`, `10 a.m.`);
//! * [`speakable`]: one sentence made fit to be heard (a link is "a link", no marks, no emoji);
//! * [`budget`]: how much is read before "The rest is on the screen.";
//! * [`marks`]: the safe reads, by name; any other read of a chat keeps its answers on the screen;
//! * [`codes`]: secrets (a password, a PIN, a code with its value, a card, an account) are never read, whatever the marks say;
//! * `allow`: "Allow" and the desktop's own voice are never spoken;
//! * `speech`: times, days, months, units and signs said as a person says them, formulas left out;
//! * `ending`: the voice's programs ended off the thread that asks, and waited for at the end of the shell;
//! * [`output`]: which sinks of the sound server are a sound output; [`told`]: which chats were told they are private;
//! * [`queue`]: one queue, one voice, the next sentence made while one is said, quiet at once.

mod allow;
pub mod ending;
pub mod budget;
pub mod codes;
mod digits;
pub mod marks;
pub mod output;
pub mod prose;
pub mod queue;
pub mod sentence;
pub mod speakable;
mod speech;
pub mod told;
pub mod turn;

pub use queue::{Aloud, Gate, Sound, Voice};
pub use turn::{Origin, Turn};

/// Said once, after the sentences that fit, when more was written.
pub const THE_REST: &str = "The rest is on the screen.";
/// Said once per chat, in place of the answer to a chat that holds a read that is not on the safe list.
pub const PRIVATE_CHAT: &str = "There is something private in this chat, so I answer on the screen.";
pub const CODE_ON_SCREEN: &str = "It's on the screen.";

#[cfg(test)]
mod codes_tests;
#[cfg(test)]
mod ending_tests;
#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod output_tests;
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
