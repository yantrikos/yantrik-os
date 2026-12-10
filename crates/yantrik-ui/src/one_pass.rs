//! One background pass at a time, that cannot be wedged and never drops a request (#1615).
//!
//! The picker's gatherer and the Harnesses page's row builder each run on a worker, one at a
//! time. Two things used to go wrong with a bare `AtomicBool`: a pass that panicked left the flag
//! set, so no pass ever ran again and the page froze on its last answer; and a request that
//! arrived while a pass was running was dropped, so a button pressed just then showed nothing
//! until the next tick. [`OnePass`] clears itself when a pass panics, and a request made while a
//! pass runs makes that pass go round once more.

use std::sync::atomic::{AtomicBool, Ordering};

pub struct OnePass {
    running: AtomicBool,
    dirty: AtomicBool,
}

/// Clears the running flag if the pass panics, and only then.
struct Armed<'a>(&'a AtomicBool, bool);

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        if self.1 {
            self.0.store(false, Ordering::Release);
        }
    }
}

impl OnePass {
    pub const fn new() -> Self {
        Self { running: AtomicBool::new(false), dirty: AtomicBool::new(false) }
    }

    /// Take the right to run a pass. `false` when one is running: the request is kept (the running
    /// pass goes round again), so it is never dropped.
    pub fn claim(&self) -> bool {
        if self.running.swap(true, Ordering::AcqRel) {
            self.dirty.store(true, Ordering::Release);
            false
        } else {
            true
        }
    }

    /// [`claim`](Self::claim) for a request that is not worth a second pass (a periodic one): a
    /// running pass is not asked to go round again.
    pub fn claim_quietly(&self) -> bool {
        !self.running.swap(true, Ordering::AcqRel)
    }

    /// Give back a claim that no pass will be run for (the thread could not be started).
    pub fn release(&self) {
        self.running.store(false, Ordering::Release);
    }

    /// Run `pass` for a successful claim, again for each request made while it ran, then release.
    /// A panic in `pass` releases the claim on the way out.
    pub fn run(&self, mut pass: impl FnMut()) {
        let mut armed = Armed(&self.running, true);
        loop {
            self.dirty.store(false, Ordering::Release);
            pass();
            if self.dirty.load(Ordering::Acquire) {
                continue;
            }
            self.running.store(false, Ordering::Release);
            // A request that arrived between the check and the release saw `running` and left a
            // mark: take the claim back for it, unless another pass already has.
            if self.dirty.load(Ordering::Acquire) && !self.running.swap(true, Ordering::AcqRel) {
                continue;
            }
            armed.1 = false;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_pass_that_panics_does_not_stop_the_next_pass() {
        let gate = OnePass::new();
        assert!(gate.claim());
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gate.run(|| panic!("a pass that panicked"))));
        assert!(gate.claim(), "the claim was released on the way out");
        let ran = Cell::new(0);
        gate.run(|| ran.set(ran.get() + 1));
        assert_eq!(ran.get(), 1);
        assert!(gate.claim(), "and released again after a pass that finished");
    }

    #[test]
    fn a_request_made_while_a_pass_runs_makes_it_go_round_once_more() {
        let gate = OnePass::new();
        assert!(gate.claim());
        let passes = Cell::new(0);
        gate.run(|| {
            passes.set(passes.get() + 1);
            if passes.get() == 1 {
                assert!(!gate.claim(), "a pass is running");
            }
        });
        assert_eq!(passes.get(), 2, "the press that came in mid-pass is not dropped");
    }

    #[test]
    fn a_periodic_request_does_not_ask_for_another_pass() {
        let gate = OnePass::new();
        assert!(gate.claim_quietly());
        let passes = Cell::new(0);
        gate.run(|| {
            passes.set(passes.get() + 1);
            assert!(!gate.claim_quietly());
        });
        assert_eq!(passes.get(), 1);
    }
}
