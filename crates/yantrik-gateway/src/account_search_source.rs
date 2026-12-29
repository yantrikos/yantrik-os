//! What the shell knows of the account's search without asking for it (#2121). Finding the account reads the key from the vault, which can
//! wait on a screen that is locked or a prompt: the desktop's drawing thread never does it. It reads what was last found
//! ([`Known::peek`]); a worker finds it again ([`Known::refresh`]).

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long what was found is taken as it is, before a worker is asked to find it again.
pub const FRESH: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Found {
    at: Option<Instant>,
    name: Option<String>,
    reading: bool,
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

    /// Find it again with `read` (which may wait on the vault) and keep it. `None` when another is reading already: nothing is read twice at once.
    pub fn refresh(&self, read: impl FnOnce() -> Option<String>) -> Option<Option<String>> {
        {
            let mut f = self.found();
            if f.reading {
                return None;
            }
            f.reading = true;
        }
        let name = read();
        let mut f = self.found();
        *f = Found { at: Some(Instant::now()), name: name.clone(), reading: false };
        Some(name)
    }

    /// Forget what was found: a rest, a Private mode or a changed account makes it wrong at once.
    pub fn forget(&self) {
        let mut f = self.found();
        f.at = None;
        f.name = None;
    }
}
