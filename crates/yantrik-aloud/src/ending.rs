//! Ending the programs of the voice (Piper, `aplay`) off the thread that asks, and waiting for the endings that are under way.
//!
//! A stop is asked from the thread that draws, so `kill` and `wait` run on a thread of their own. The end of the shell must still
//! wait for them (a program that is not reaped is left to the init), so every ending is counted while it runs.

use std::process::Child;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The endings that have begun and are not done.
static UNDER_WAY: AtomicUsize = AtomicUsize::new(0);

/// Ends these programs and reaps them, on a thread of their own, and counts the ending until it is done.
pub fn end_in_background(children: Vec<Child>) {
    if children.is_empty() {
        return;
    }
    // Counted before the thread starts, so that a wait that follows at once cannot miss it.
    UNDER_WAY.fetch_add(1, Ordering::SeqCst);
    let work = std::thread::Builder::new().name("yos-aloud-end".into()).spawn(move || {
        for mut child in children {
            let _ = child.kill();
            let _ = child.wait();
        }
        UNDER_WAY.fetch_sub(1, Ordering::SeqCst);
    });
    if work.is_err() {
        UNDER_WAY.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Wait until no ending is under way, but for `limit` at most. True when none is.
pub fn wait_for_endings(limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while UNDER_WAY.load(Ordering::SeqCst) > 0 {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}
