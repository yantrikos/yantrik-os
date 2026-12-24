//! Which mail is worth the person's attention (#1828, slice I2; design 4.3 and 4.4).
//!
//! Three parts, and only the middle one is a model:
//! 1. [`question`]: what is asked. The mail goes in as data, in one JSON string; there are no tools.
//! 2. a model answers. It is not here: the caller asks one the person's sharing rule allows.
//! 3. [`read`] distrusts the answer and [`decide`] picks the outcome, both plain code.
//!
//! **The model writes nothing the person reads about a stranger's mail.** It picks a kind from a closed
//! list, and the sentence is made here. An amount or a day is shown only when it stands in the mail,
//! letter for letter. Only for someone the person writes to is one short line of the model's shown, and
//! only when it could not be a way out: no address, no link, no long number.
//!
//! A wrong answer can cost a notice too many or too few. It cannot start, send or change anything:
//! the only outcomes are to say nothing and to tell the person.

mod answer;
mod apply;
mod decide;

pub use answer::{question, read, Asks, Judged, MailText, MAX_BODY};
pub use apply::{apply, waiting, Applied, Waiting};
pub use decide::{before_reading, decide, Facts, Notice, Outcome};

#[cfg(test)]
mod tests;
