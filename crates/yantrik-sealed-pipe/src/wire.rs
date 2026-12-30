use super::Error;

/// Every frame after the greeting: an exact turn number and a count (input or output items), little-endian.
pub struct Header;
impl Header {
    pub const SIZE: usize = 12;
    pub fn encode(turn: u64, count: usize) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..8].copy_from_slice(&turn.to_le_bytes());
        bytes[8..].copy_from_slice(&(count as u32).to_le_bytes());
        bytes
    }
    pub fn decode(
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
