//! The one client for the text reader, `yantrik-ocr --serve`.
//!
//! The reader is a separate process (it holds a few hundred MB while it reads, and a crash in it
//! must not take the caller with it). This crate finds it, starts it kept running, sends it a
//! picture file, hands back the lines in reading order, and stops it. Two callers use it: the
//! shell, which reads the screen (`yantrik-ui`'s `capture::reader`, on the [`Keeper`] and
//! [`serving`] here), and Photos, which reads the words in pictures ([`Client`]).
//!
//! What it never does: log what the reader read (only what the reader says on its standard
//! error, bounded), or keep a reader running past its idle time or past [`Client::stop`].

mod client;
mod keeper;
mod log;
mod serving;

pub use client::{find_binary, Client, Line, ReadError};
pub use keeper::{Keeper, IDLE_SECS, READER_MEMORY};
pub use serving::serving;
