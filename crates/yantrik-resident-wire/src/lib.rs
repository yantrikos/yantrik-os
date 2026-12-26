//! The day on its way to the Resident app (#1946, Y's decision on part 2).
//!
//! The shell starts the app with its standard input as a pipe and writes the day into it: one JSON line at the
//! start and a new one when something changed, at most every 30 seconds. The app never asks anybody for anything.
//! What goes in is sentences, never the records: `{at, kind, waits, line, open}` for each knot, and the 96 quarters.
//! `open` is a number the shell handed out; the app writes it back on its standard output and the shell, which
//! knows what it was for, opens it. A number it did not hand out does nothing.
//!
//! `host` is the shell's half (when to write, what to write, what a number means); `reader` is the app's half.
//! Neither opens a file, a socket or a window, so every rule is tested here.

pub mod epoch;
pub mod files;
pub mod going;
pub mod host;
pub mod lines;
pub mod reader;
pub mod said;
pub mod shell;
pub mod trip;
pub mod went;
pub mod worker;
mod wire;

/// A line is never longer than this (bytes, without its newline).
pub const MAX_LINE: usize = 64 * 1024;
/// A line never carries more knots than this.
pub const MAX_KNOTS: usize = 200;
/// The shell writes a changed day at most this often (seconds). Private mode and its end are not held back.
pub const EVERY_SECONDS: u64 = 30;
/// The wire's version, in every line.
pub const VERSION: u32 = 1;

#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod said_tests;
#[cfg(test)]
mod glue_tests;
#[cfg(test)]
mod trip_tests;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod lines_tests;
