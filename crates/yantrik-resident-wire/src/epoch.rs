//! One counter that rises at every lock and every change of Private mode (#1985): what was kept before it (the words of a trip
//! that wait for a Resident to start, a look under way) is kept with the number it had, and is used only while that is still the
//! number. A lock and an unlock in a second leave the number moved, though the state is back where it was.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use yantrik_river::record::Guard;

pub struct Epoch {
    n: AtomicU64,
    last: AtomicU8,
}

const NONE: u8 = 0;

fn code(guard: Guard) -> u8 {
    match guard {
        Guard::Open => 1,
        Guard::Locked => 2,
        Guard::Private => 3,
    }
}

impl Epoch {
    pub const fn new() -> Epoch {
        Epoch { n: AtomicU64::new(0), last: AtomicU8::new(NONE) }
    }

    /// The number now: kept with what is kept.
    pub fn now(&self) -> u64 {
        self.n.load(Ordering::SeqCst)
    }

    /// A lock, an unlock, or a change of Private mode happened: whatever was kept before is not for what comes after.
    pub fn rise(&self) {
        self.n.fetch_add(1, Ordering::SeqCst);
    }

    /// The shell's look at the state: a state that is not the one seen last is a change (the first look is none).
    pub fn observe(&self, guard: Guard) {
        let was = self.last.swap(code(guard), Ordering::SeqCst);
        if was != NONE && was != code(guard) {
            self.rise();
        }
    }

    /// Whether nothing has risen since `then`.
    pub fn is_current(&self, then: u64) -> bool {
        self.now() == then
    }
}

impl Default for Epoch {
    fn default() -> Self {
        Epoch::new()
    }
}
