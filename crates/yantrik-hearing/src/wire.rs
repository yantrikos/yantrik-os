use super::Error;

pub(crate) const READY: [u8; 4] = *b"YH01";
pub(crate) const MAX_SAMPLES: usize = 30 * 16_000;
pub(crate) const MAX_TEXT: usize = 16 * 1024;

// Every connection starts with READY. Each subsequent frame has an exact
// turn number and a count (input samples or output UTF-8 bytes), little-endian.
pub(crate) struct Header;
impl Header {
    pub(crate) const SIZE: usize = 12;
    pub(crate) fn encode(turn: u64, count: usize) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..8].copy_from_slice(&turn.to_le_bytes());
        bytes[8..].copy_from_slice(&(count as u32).to_le_bytes());
        bytes
    }
    pub(crate) fn decode(
        bytes: [u8; Self::SIZE],
        expected: u64,
        counts: std::ops::RangeInclusive<usize>,
    ) -> Result<usize, Error> {
        let turn = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        if turn != expected {
            return Err(Error::Stale);
        }
        let n = u32::from_le_bytes(bytes[8..].try_into().unwrap()) as usize;
        if !counts.contains(&n) {
            return Err(Error::Invalid);
        }
        Ok(n)
    }
}
