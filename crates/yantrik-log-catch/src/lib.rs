//! Test help, never shipped: catch what a piece of code logs (#2174). A dev-dependency only.
//!
//! A test that checks a secret is *not* in the log must first check that the line it is about *was* caught
//! (`assert!(lines.iter().any(|l| l.contains("its own words")))`); a line nobody heard makes the other check pass on nothing.
//! `logged` hears the thread of the test; `everywhere` hears every thread of the binary.

mod everywhere;
mod log_catch;

pub use everywhere::{everywhere, Heard};
pub use log_catch::logged;
