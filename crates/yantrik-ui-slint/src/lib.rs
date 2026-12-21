//! Yantrik OS — Slint UI types.
//!
//! This crate owns the Slint compilation step. It compiles all `.slint` files
//! and re-exports the generated types (`App`, data structs, callbacks).
//!
//! Separated from yantrik-ui so that Rust-only changes (wire/*.rs) don't
//! trigger Slint recompilation (~10 min saved per incremental build).

// Everything in this library is code the Slint compiler writes (1.37 million lines on 21 Dec 2026), so a
// clippy finding in it is nothing anyone here can act on. Reading it was most of the `clippy` job: on a
// 16-core machine this one crate took 53 min under `cargo clippy` against 6 min 45 s under `cargo check`,
// and 6 min 36 s with this line; on the hosted runner the job took 41 to 51 minutes and was cancelled at
// its 60-minute limit. The compiler's own lints still run, and so does clippy on every other crate.
#![allow(clippy::all)]

slint::include_modules!();
