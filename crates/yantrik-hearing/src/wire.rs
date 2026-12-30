#[allow(unused_imports)] // the program (server.rs) uses it; the library takes it from the pipe crate
pub(crate) use yantrik_sealed_pipe::Header;

pub(crate) const READY: [u8; 4] = *b"YH01";
pub(crate) const MAX_SAMPLES: usize = 30 * 16_000;
pub(crate) const MAX_TEXT: usize = 16 * 1024;

// Every connection starts with READY. Each subsequent frame is a `Header` (turn and count, little-endian):
// the count is input samples or output UTF-8 bytes.
