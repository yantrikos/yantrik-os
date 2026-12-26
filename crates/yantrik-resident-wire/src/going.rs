//! The person's words for a trip, while the Resident they are for is being started (#1985).
//!
//! The words are kept in memory only, for at most [`WAITS_SECONDS`], and given out once: never on a command line, in a file or in a
//! log (`Debug` says nothing of them). Private mode and the lock forget them: a lock or a change of Private mode, however quick, is a new epoch.

/// A Resident that has not come up by then is not waited for.
pub const WAITS_SECONDS: u64 = 15;

#[derive(Default)]
pub struct Going {
    words: Option<(u64, u64, String)>,
}

impl Going {
    pub const fn new() -> Going {
        Going { words: None }
    }

    /// The words wait from `now` (seconds on any steady clock), with the `epoch` they were said in (`crate::epoch`). A newer
    /// sentence replaces one that waits.
    pub fn ask(&mut self, now: u64, words: &str, epoch: u64) {
        self.words = Some((now, epoch, words.to_string()));
    }

    /// The words, once, if they have waited no longer than [`WAITS_SECONDS`] at `now` and no lock and no change of Private mode
    /// has come since (`epoch` is the number now).
    pub fn take(&mut self, now: u64, epoch: u64) -> Option<String> {
        let (since, said_in, words) = self.words.take()?;
        (now.saturating_sub(since) <= WAITS_SECONDS && said_in == epoch).then_some(words)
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
