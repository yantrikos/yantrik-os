//! What the UI thread says about a picture (#2010). No notifier is needed: Slint's software renderer, which the installer's disc
//! uses, refuses the rendering notifier, so what a picture costs the UI thread was never counted. Instead the UI thread
//! reads its own processor clock each time it takes a picture, and the least it ever used between two of them is what one costs
//! ([`Meter`]). And a picture is handed over one at a time: the light waits, without a limit, until the last one is taken
//! ([`Handover`]). Pure: the clock is passed in.

use std::sync::atomic::{AtomicBool, Ordering};

/// What a picture costs the UI thread, from its own processor clock.
///
/// Between two pictures that thread does other work too, and the longer the light rests, the more of it. Counted as the light's
/// it made each rest longer than the one before: during the copying a picture came every ten seconds (26 Dec, three installs).
/// So a picture costs the least that was ever used between two of them; the window's size does not change while it installs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meter {
    /// The clock when the last one was taken, and whether there was a picture to paint in it.
    last: Option<(f64, bool)>,
    least: Option<f32>,
}

/// Less than this, seconds, and nothing was painted between the two: the UI thread took both in one go.
const PAINTED: f32 = 0.001;

impl Meter {
    pub fn new() -> Meter {
        Meter::default()
    }

    /// The UI thread takes what the light hands over, `picture` when there is a new one in it, and its own processor clock
    /// (`CLOCK_THREAD_CPUTIME_ID`) reads `cpu` seconds. What a picture costs, as far as is known by now.
    pub fn taken(&mut self, cpu: f64, picture: bool) -> Option<f32> {
        if cpu.is_finite() {
            if let Some((then, true)) = self.last.replace((cpu, picture)) {
                let used = (cpu - then) as f32;
                if used >= PAINTED {
                    self.least = Some(self.least.map_or(used, |least| least.min(used)));
                }
            }
        }
        self.least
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
