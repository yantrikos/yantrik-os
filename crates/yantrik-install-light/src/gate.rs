//! When the light may be on, and for how long (#1989, round 4): the install comes first, so a light that cannot be had cheaply, or
//! that has stopped, is not there. Pure: the shell passes in what it read and the time it has.

use std::sync::atomic::{AtomicU64, Ordering};

/// The light is not started with less memory than this free: a picture that cannot be had ends the shell, and the install with it.
pub const MIN_AVAILABLE_KB: u64 = 600 * 1024;
/// With no new picture for this long the light is put out.
pub const STALE_AFTER: f32 = 3.0;
/// A light that has drawn nothing 20 s after it was begun is shaping a name that hangs: the shell's timer ends, and so does the
/// thread, and the plain progress it is.
pub const SHAPING_LIMIT: f32 = 20.0;

/// `MemAvailable` of `/proc/meminfo`, in kilobytes.
pub fn mem_available_kb(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// There is memory for the light: `meminfo` is the text of `/proc/meminfo`, `None` when it could not be read (then there is not).
pub fn enough_memory(meminfo: Option<&str>) -> bool {
    meminfo.and_then(mem_available_kb).is_some_and(|kb| kb >= MIN_AVAILABLE_KB)
}

/// Whether the light is on the screen, for one install. Off until its first picture is on the screen; put out when no new
/// picture comes for [`STALE_AFTER`] seconds (counted from the end of the thread's rest, and not while a picture waits to be
/// shown) or its thread ends, or the first picture has not come in [`SHAPING_LIMIT`]; and then out for good, because a light that
/// comes and goes is worse than none. `now` is seconds on any clock that does not go back, from the light's beginning.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lamp {
    on: bool,
    dead: bool,
    /// The thread ended with the name whole: the last picture is the one that stands, and none is to come.
    ended: bool,
    last: f32,
    /// The thread rests until this: a brake's rest is not a dead light.
    rest_until: f32,
    /// A picture was handed to the screen and has not been taken: the screen is behind, not the light.
    waiting: bool,
}

impl Lamp {
    pub fn new() -> Lamp {
        Lamp::default()
    }

    /// A picture is on the screen. Whether the light is on now.
    pub fn picture(&mut self, now: f32) -> bool {
        if !self.dead {
            self.on = true;
            self.waiting = false;
            self.last = now;
        }
        self.on
    }

    /// A picture was handed to the screen at `now`: until it is taken, the light is alive.
    pub fn posted(&mut self, now: f32) {
        if !self.dead {
            self.waiting = true;
            self.last = self.last.max(now);
        }
    }

    /// The thread rests until `until`: the three seconds are counted from there.
    pub fn resting(&mut self, until: f32) {
        if until.is_finite() {
            self.rest_until = self.rest_until.max(until);
        }
    }

    /// The shell's timer. Whether the light is on now.
    pub fn tick(&mut self, now: f32) -> bool {
        if self.on && !self.ended && !self.waiting && now - self.last.max(self.rest_until) > STALE_AFTER {
            self.put_out();
        } else if !self.on && !self.dead && now > SHAPING_LIMIT {
            self.put_out();
        }
        self.on
    }

    /// The thread ended because the name is whole: its last picture stays, and is not waited for any more.
    pub fn finish(&mut self) {
        self.ended = true;
    }

    pub fn is_finished(&self) -> bool {
        self.ended
    }

    /// The thread has ended some other way (it panicked, or the brake stopped it).
    pub fn put_out(&mut self) {
        self.on = false;
        self.dead = true;
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn is_dead(&self) -> bool {
        self.dead
    }
}

/// Which light is the newest. Each install begins one; everything an older one says on the screen is ignored, so that an old
/// thread cannot turn the new light off or change its number.
#[derive(Debug, Default)]
pub struct Epoch(AtomicU64);

impl Epoch {
    pub const fn new() -> Epoch {
        Epoch(AtomicU64::new(0))
    }

    /// A new light: its number, which makes every older one old.
    pub fn begin(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn is_current(&self, id: u64) -> bool {
        id != 0 && self.0.load(Ordering::Acquire) == id
    }
}

#[cfg(test)]
mod tests;
