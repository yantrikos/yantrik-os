//! Which mail is worth the person's attention (#1828, slice I2; design 4.3 and 4.4).
//!
//! Three parts, and only the middle one is a model:
//! 1. [`question`]: what is asked. The mail goes in as data, in one JSON string; there are no tools.
//! 2. a model answers. It is not here: the caller asks one the person's sharing rule allows.
//! 3. [`read`] distrusts the answer and [`decide`] picks the outcome, both plain code.
//!
//! **The person reads no word of the mail's or the model's.** The model picks a kind from a closed list and
//! the sentence is made here. A sum or a day that stands in the mail is read into a value and written again
//! ([`facts`]). A "nothing" can be dictated by the mail, so plain code looks for a few signs of its own
//! (words meant for a program, an account, money) and then says there is mail. Some will still pass.
//!
//! **One mail, one judgement** ([`apply`]): a "Thanks!" neither hides the question before it nor ends the
//! thread for what comes after. What is let go in silence is counted ([`let_go`]).
//!
//! A wrong answer can cost a notice too many or too few. It cannot start, send or change anything:
//! the only outcomes are to say nothing and to tell the person.

mod answer;
mod apply;
mod decide;
mod facts;
/// A mail is news for this many days; after them it is no longer wanted on any card or summary.
pub const MAIL_DAYS: f64 = 3.0;

pub mod told;

pub use answer::{question, read, Asks, Judged, MailText, Sign, MAX_BODY};
pub(crate) use apply::let_go_entry;
pub use apply::{apply, let_go, waiting, waiting_first, Applied, Waiting};
pub use decide::{before_reading, decide, Facts, Notice, Outcome, ASKS_NOTHING, A_LIST, GONE, GONE_BEFORE};

#[cfg(test)]
mod tests;
