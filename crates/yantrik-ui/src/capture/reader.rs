//! The text reader, kept running between reads (#1256).
//!
//! The reader, its client and what it must not do (not kept for ever, not across a lock or
//! Private mode, not trusted to answer, not let loose on memory) live in `yantrik-ocr-client`,
//! the one client of the reader that Photos uses too. What is here is the shell's one reader
//! and the three ways the rest of the shell reaches it: [`ask`], [`epoch`] and [`forget`].

use std::path::Path;
use std::time::Duration;

pub use yantrik_ocr_client::Keeper;
use yantrik_ocr_client::serving;

/// The desktop's one reader.
static READER: Keeper = Keeper::new();

/// The desktop's reader itself, for what has to tell it to forget (`reader_minds`).
pub fn keeper() -> &'static Keeper {
    &READER
}

/// The epoch of the desktop's reader: take it when a read is asked for.
pub fn epoch() -> u64 {
    READER.epoch()
}

/// Ask the desktop's reader (the `yantrik-ocr` at `bin`) one thing, as a read that took `epoch`.
pub fn ask(bin: &Path, request: &serde_json::Value, limit: Duration, epoch: u64) -> Result<serde_json::Value, String> {
    READER.ask(|| serving(bin, None), request, limit, epoch)
}

/// End the desktop's reader: the screen locked, or the person went private, or they came back.
pub fn forget() {
    READER.forget();
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
