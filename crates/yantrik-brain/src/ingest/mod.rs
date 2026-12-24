//! The one ingestion (design 4.1): every signal from every adapter passes here, and only here
//! reaches the agenda. Plain code over a `rusqlite::Connection`: no model, no network, no clock
//! (the caller passes `now`), no thread. It never acts.
//!
//! - [`signal`] — the generic [`Signal`] and its [`Labels`]: nothing in them is outside text
//! - [`take`]   — [`take`]: one transaction for the whole batch, and what may be acknowledged
//! - [`unseen`] — the entries nobody saw, counted and removed by one predicate
//! - [`mail`]   — how a mail signal becomes the agenda's `Kind::Mail` entry (generic, inert)

pub mod mail;
pub mod signal;
pub mod take;
pub mod unseen;

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests_inert;
#[cfg(test)]
mod tests_take;
#[cfg(test)]
mod tests_unseen;

pub use signal::{Authenticated, Labels, Privacy, Sender, Signal};
pub use take::{migrate, take, take_gated, Always, CommitGate};
pub use unseen::{count_unseen, remove_unseen, UNSEEN};
