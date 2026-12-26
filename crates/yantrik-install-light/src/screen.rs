//! What the UI thread says about a picture (#2010). No notifier is needed: Slint's software renderer, which the installer's disc
//! uses, refuses the rendering notifier, so the 54 ms a picture costs the UI thread were never counted. Instead the UI thread
//! reads its own processor clock each time it takes a picture; the difference since the last picture is what that one cost
//! ([`Meter`]). And a picture is handed over one at a time: the light waits, without a limit, until the last one is taken
//! ([`Handover`]). Pure: the clock is passed in.

use std::sync::atomic::{AtomicBool, Ordering};

/// What the UI thread's own processor time says about each picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meter {
    last: Option<f64>,
}

impl Meter {
    pub fn new() -> Meter {
        Meter::default()
    }

    /// The UI thread takes a picture, and its own processor clock (`CLOCK_THREAD_CPUTIME_ID`) reads `cpu` seconds: what it used
    /// since the last picture, `None` for the first (there is nothing to take it from) and for a clock that makes no sense.
    pub fn taken(&mut self, cpu: f64) -> Option<f32> {
        if !cpu.is_finite() {
            return None;
        }
        let before = self.last.replace(cpu)?;
        Some((cpu - before).max(0.0) as f32)
    }
}

/// One picture at a time between the light's thread and the UI thread.
#[derive(Debug, Default)]
pub struct Handover {
    waiting: AtomicBool,
}

impl Handover {
    pub fn new() -> Handover {
        Handover::default()
    }

    /// A picture was handed over.
    pub fn sent(&self) {
        self.waiting.store(true, Ordering::Release);
    }

    /// The UI thread has taken it.
    pub fn taken(&self) {
        self.waiting.store(false, Ordering::Release);
    }

    /// The last picture has not been taken yet. Nothing but taking it ends this: not the time, however long the UI thread is stuck.
    pub fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests;
