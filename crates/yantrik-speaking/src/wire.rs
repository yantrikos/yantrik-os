pub use yantrik_sealed_pipe::Header;

/// Sent once, when the model is loaded.
pub const READY: [u8; 4] = *b"YS01";
/// Sound is 16-bit mono at this rate.
pub const RATE: u32 = 24_000;
/// A request is one sentence of UTF-8 without control characters, one to this many bytes.
pub const MAX_TEXT: usize = 1_000;
/// A reply is at most 40 s of sound; an empty one means there was nothing to say.
pub const MAX_SOUND: usize = 40 * RATE as usize * 2;

/// The answer of one byte means "this sentence cannot be made" (a sound is always of whole samples, so it is never one byte).
pub const CANNOT: [u8; 1] = [0];

/// Whether a text may be asked for: never an empty one, a long one or one with a control character.
pub fn askable(text: &str) -> bool {
    (1..=MAX_TEXT).contains(&text.len()) && !text.chars().any(char::is_control)
}

/// Address space of the worker, in bytes: 1.5 GiB, a first figure (the owner measures).
pub const ADDRESS_SPACE: u64 = 1536 * 1024 * 1024;
