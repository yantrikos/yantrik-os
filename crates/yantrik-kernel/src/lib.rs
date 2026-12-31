//! The Yantrik kernel's door, first part (design 4.10): the contract every adapter keeps, the
//! mail adapter over the existing `email.*` calls, and the pump that drives an adapter into the
//! brain's one ingestion.
//!
//! A library with no UI. Nothing here acts: an adapter only reads, the ingestion only records, and
//! nothing in this crate starts work, calls a model or sends anything. The shell's
//! door to it is `yantrik_companion::mail_sense`.
//!
//! Nothing here logs an address, a subject, an identity or an error's text above debug level.

pub mod adapter;
pub mod kind;
pub mod mail;
pub mod pump;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod kind_tests;
#[cfg(test)]
mod tests_mail;
#[cfg(test)]
mod tests_pump;

pub use kind::{service_kind, store_kind};
pub use adapter::{Adapter, Described, Error, Pending, Result, SyncState, Synced, Vouch};
pub use mail::{Bounded, MailAdapter, Names, Rpc};
pub use pump::{busy_waits, pump, pump_with, Budget, Run, Whole, Deadline, Report, Step, Stop};
