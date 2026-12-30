//! The private pipe to a sealed worker process, shared by the hearing and the speaking workers.
//!
//! One child, started by a thread of its own; a greeting; then numbered turns, each an exchange with one absolute
//! deadline and a ticket checked on every step. A child that failed is retired, never retried.
#![cfg(target_os = "linux")]

mod exchange;
mod pipe;
mod wire;

pub use exchange::{check, Exchange};
pub use pipe::{Pipe, Process};
pub use wire::Header;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("speech worker unavailable")]
    Unavailable,
    #[error("speech worker stopped")]
    Stopped,
    #[error("speech turn cancelled")]
    Cancelled,
    #[error("speech worker deadline exceeded")]
    Timeout,
    #[error("invalid speech frame")]
    Invalid,
    #[error("unexpected speech turn")]
    Stale,
    /// The worker answered that it could not make this one sentence; it is well and answers the next.
    #[error("speech worker could not make this")]
    Cannot,
}

#[cfg(test)]
mod tests;
