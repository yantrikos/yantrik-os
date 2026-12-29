//! What the shell knows of the account's search without asking for it (#2121). Finding the account reads the key from the vault, which can
//! wait on a screen that is locked or a prompt: the desktop's drawing thread never does it. It reads what was last found
//! ([`Known::peek`]); a worker finds it again ([`Known::refresh`]).

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long what was found is taken as it is, before a worker is asked to find it again.
pub const FRESH: Duration = Duration::from_secs(20);

/// The most reads one refresh makes while the accounts keep changing under it.
const READS: usize = 3;

#[derive(Default)]
struct Found {
    at: Option<Instant>,
    name: Option<String>,
    reading: bool,
    /// Counted up by every [`Known::forget`]: a read that began before one does not keep what it found.
    forgotten: u64,
}

/// Ends a read, also when the read panics: nobody is then left reading for good.
struct Reading<'a>(&'a Known);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.found().reading = false;
    }
}

/// The name of the account that would be searched, as last found.
#[derive(Default)]
pub struct Known(Mutex<Found>);

impl Known {
    fn found(&self) -> std::sync::MutexGuard<'_, Found> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What was last found, and whether a worker should find it again now. Reads nothing, and never waits on a read.
    pub fn peek(&self, now: Instant) -> (Option<String>, bool) {
        let f = self.found();
        let stale = f.at.is_none_or(|at| now.duration_since(at) >= FRESH);
        (f.name.clone(), stale && !f.reading)
    }

    /// Find it again with `read` (which may wait on the vault) and keep it. When [`Known::forget`] came while it read (the accounts changed),
    /// what it found is thrown away and it is read once more when it ends, so that the change is not lost to a second look-up that was refused
    /// while this one read: at most [`READS`] times, and then nothing wrong is kept. What stands is returned. `None` when another is reading
    /// already: nothing is read twice at once. A read that panics ends the reading too.
    pub fn refresh(&self, mut read: impl FnMut() -> Option<String>) -> Option<Option<String>> {
        {
            let mut f = self.found();
            if f.reading {
                return None;
            }
            f.reading = true;
        }
        let _reading = Reading(self);
        for _ in 0..READS {
            let began = self.found().forgotten;
            let name = read();
            let mut f = self.found();
            if f.forgotten == began {
                f.at = Some(Instant::now());
                f.name = name;
                break;
            }
        }
        let name = self.found().name.clone();
        Some(name)
    }

    /// Forget what was found: a rest, a Private mode or a changed account makes it wrong at once.
    pub fn forget(&self) {
        let mut f = self.found();
        f.at = None;
        f.name = None;
        f.forgotten += 1;
    }
}
