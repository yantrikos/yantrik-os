//! The one worker of the looks, and what it takes next (#1985): the newest look replaces one that is waiting, and each look carries
//! what it is answered with. The worker used to keep the host and pipe of the Resident that started it, so a Resident opened again
//! during a look was answered nowhere and waited 25 s; and a panic in it left "running" true for good, so no look was ever found again.

use std::sync::Mutex;

/// The look that waits, and whether a worker is running for it.
pub struct Slot<J> {
    pending: Option<J>,
    running: bool,
}

impl<J> Slot<J> {
    pub const fn new() -> Slot<J> {
        Slot { pending: None, running: false }
    }
}

impl<J> Default for Slot<J> {
    fn default() -> Self {
        Slot::new()
    }
}

/// A look is offered. It replaces one that is waiting. `true` when no worker is running: the caller starts one.
pub fn offer<J>(slot: &Mutex<Slot<J>>, job: J) -> bool {
    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
    s.pending = Some(job);
    if s.running {
        return false;
    }
    s.running = true;
    true
}

/// The caller could not start the worker it was told to: nothing runs, and nothing waits.
pub fn not_started<J>(slot: &Mutex<Slot<J>>) {
    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
    s.running = false;
    s.pending = None;
}

/// The worker's side. It takes looks until none waits; if it ends any other way (a panic), dropping it says nobody runs.
pub struct Worker<'a, J> {
    slot: &'a Mutex<Slot<J>>,
    ended: bool,
}

impl<'a, J> Worker<'a, J> {
    pub fn new(slot: &'a Mutex<Slot<J>>) -> Worker<'a, J> {
        Worker { slot, ended: false }
    }

    /// The next look, or `None` when none waits (then nobody runs, in the same hold, so a look offered a moment later starts a worker).
    pub fn take(&mut self) -> Option<J> {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let job = s.pending.take();
        if job.is_none() {
            s.running = false;
            self.ended = true;
        }
        job
    }
}

impl<J> Drop for Worker<'_, J> {
    /// Ended any way but by finding nothing more (a panic): nobody runs. A worker that ended properly has said so already, and a
    /// worker started since is not undone.
    fn drop(&mut self) {
        if !self.ended {
            self.slot.lock().unwrap_or_else(|e| e.into_inner()).running = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Job = (u64, &'static str, &'static str);

    /// The first look starts a worker; a look offered while it runs only replaces the one that waits.
    #[test]
    fn one_worker_at_a_time_and_the_newest_look_waits() {
        let slot: Mutex<Slot<Job>> = Mutex::new(Slot::new());
        assert!(offer(&slot, (1, "old resident", "old pipe")));
        assert!(!offer(&slot, (2, "old resident", "old pipe")));
        assert!(!offer(&slot, (3, "old resident", "old pipe")));
        let mut w = Worker::new(&slot);
        assert_eq!(w.take(), Some((3, "old resident", "old pipe")), "the newest, not the first");
        assert_eq!(w.take(), None);
        assert!(offer(&slot, (4, "x", "y")), "nobody runs now: a new look starts a worker");
    }

    /// Each look carries its own host and pipe: a Resident opened again during a look is answered, not the one that is gone.
    #[test]
    fn a_look_is_answered_where_it_came_from() {
        let slot: Mutex<Slot<Job>> = Mutex::new(Slot::new());
        assert!(offer(&slot, (1, "first resident", "first pipe")));
        let mut w = Worker::new(&slot);
        assert_eq!(w.take(), Some((1, "first resident", "first pipe")));
        // Resident is closed and opened again while the first look is being done.
        assert!(!offer(&slot, (1, "second resident", "second pipe")), "the worker is still running");
        assert_eq!(w.take(), Some((1, "second resident", "second pipe")), "its own host and pipe, with the same look number");
    }

    /// A worker that panics does not leave "running" true: the next look starts another.
    #[test]
    fn a_panic_in_the_worker_does_not_stop_the_looks() {
        let slot: Mutex<Slot<Job>> = Mutex::new(Slot::new());
        assert!(offer(&slot, (1, "a", "b")));
        let died = std::thread::scope(|s| {
            s.spawn(|| {
                let mut w = Worker::new(&slot);
                let _job = w.take();
                panic!("the find fell over");
            })
            .join()
        });
        assert!(died.is_err());
        assert!(offer(&slot, (2, "a", "b")), "a worker is started again");
        // The panic poisoned nothing that matters.
        let mut w = Worker::new(&slot);
        assert_eq!(w.take(), Some((2, "a", "b")));
    }

    /// A worker that could not be started leaves nothing running and nothing waiting.
    #[test]
    fn a_worker_that_could_not_start_leaves_nothing_behind() {
        let slot: Mutex<Slot<Job>> = Mutex::new(Slot::new());
        assert!(offer(&slot, (1, "a", "b")));
        not_started(&slot);
        let mut w = Worker::new(&slot);
        assert_eq!(w.take(), None);
        assert!(offer(&slot, (2, "a", "b")));
    }

    /// A worker that ends by finding nothing more must not undo a worker started after it (its drop is not a second "nobody runs").
    #[test]
    fn a_finished_worker_does_not_stop_the_next_one() {
        let slot: Mutex<Slot<Job>> = Mutex::new(Slot::new());
        assert!(offer(&slot, (1, "a", "b")));
        let mut w = Worker::new(&slot);
        let _ = w.take();
        assert_eq!(w.take(), None);
        assert!(offer(&slot, (2, "a", "b")), "a new worker starts before the old one has left");
        drop(w);
        assert!(!offer(&slot, (3, "a", "b")), "and is still the one running");
    }
}
