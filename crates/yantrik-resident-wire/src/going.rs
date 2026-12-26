//! The person's words for a trip, while the Resident they are for is being started (#1985).
//!
//! The words are kept in memory only, for at most [`WAITS_SECONDS`], and given out once: never on a command line, in a file or in a
//! log (`Debug` says nothing of them). Private mode and the lock forget them.

/// A Resident that has not come up by then is not waited for.
pub const WAITS_SECONDS: u64 = 15;

#[derive(Default)]
pub struct Going {
    words: Option<(u64, String)>,
}

impl Going {
    pub const fn new() -> Going {
        Going { words: None }
    }

    /// The words wait from `now` (seconds on any steady clock). A newer sentence replaces one that waits.
    pub fn ask(&mut self, now: u64, words: &str) {
        self.words = Some((now, words.to_string()));
    }

    /// The words, once, if they have waited no longer than [`WAITS_SECONDS`] at `now`.
    pub fn take(&mut self, now: u64) -> Option<String> {
        let (since, words) = self.words.take()?;
        (now.saturating_sub(since) <= WAITS_SECONDS).then_some(words)
    }

    /// Nothing waits any more.
    pub fn forget(&mut self) {
        self.words = None;
    }
}

impl std::fmt::Debug for Going {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Going({})", if self.words.is_some() { "waiting" } else { "none" })
    }
}
