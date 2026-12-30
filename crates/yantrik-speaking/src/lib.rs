//! The sealed speaking worker's client (#2111, 1b). Start it on a thread of its own when the person presses to speak, ask it for
//! one sentence at a time, and drop it off the thread that draws. Nothing of a sentence is logged, kept or put in an error.
#![cfg(target_os = "linux")]

mod client;
#[cfg(feature = "worker")]
pub mod engine;
pub mod espeak;
pub mod first;
pub mod ids;
pub mod pcm;
pub mod pieces;
pub mod server;
pub mod speak;
pub mod style;
mod wire;

pub use client::{deadline_for, first_deadline_for, Worker};
pub use wire::{askable, ADDRESS_SPACE, MAX_SOUND, MAX_TEXT, RATE};
pub use yantrik_sealed_pipe::Error;

/// A sentence as sound: 16-bit mono little-endian at [`RATE`]. Empty when there was nothing to say.
pub type Pcm = Vec<u8>;

#[cfg(test)]
#[cfg(test)]
mod espeak_tests;
#[cfg(test)]
mod first_tests;
#[cfg(test)]
mod ids_tests;
#[cfg(test)]
mod pcm_tests;
#[cfg(test)]
mod pieces_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod speak_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod quiet_tests;
