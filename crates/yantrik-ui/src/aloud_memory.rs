//! Memory for the natural voice: what is there and what is available now, as the ears read it (`voice::memory::Room`), not by a second reader.

use crate::voice::memory::Room;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

/// Now. A machine that cannot say counts as having none available.
pub fn now() -> Memory {
    let room = Room::read();
    Memory { total: room.total(), available: room.available() }
}
