//! The wait a person's call is in, as `now` shows it (#2066): until when, whose account, and why.
//! Numbers and the provider's name only, set before a wait and taken away by a guard when it
//! ends in whatever way.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::hold::Holds;
use crate::log::Call;
use crate::now::Now;

/// Why a call waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// For a minute's token allowance of this many to fill.
    Minute(u64),
    /// For the wait a 429 named.
    Named,
}

/// A wait as it is shown now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub left: Duration,
    pub provider: String,
    pub why: Why,
}

/// A wait shorter than this is not shown: nothing flashes.
pub const SHOWN_FROM: Duration = Duration::from_secs(3);
/// The longest a provider's name is shown.
const NAME_LONGEST: usize = 40;

/// One wait: its guard's id, when it ends, whose account, why.
type Row = (u64, Duration, String, Why);

/// The waits of open turns, by harness, each with the moment it ends and an id for its guard.
#[derive(Default)]
pub(crate) struct Waits {
    next: AtomicU64,
    by_harness: Mutex<HashMap<String, Vec<Row>>>,
}

/// Ends the wait it was made for when it drops, however the wait ends.
#[must_use = "the wait is shown until this is dropped"]
pub struct WaitGuard {
    now: Arc<Now>,
    harness: String,
    id: u64,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        let mut all = self.now.waits.by_harness.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = all.get_mut(&self.harness) {
            list.retain(|(id, ..)| *id != self.id);
            if list.is_empty() {
                all.remove(&self.harness);
            }
        }
    }
}

impl Now {
    /// `harness`'s open turn waits until `until` (on the holds' clock) for `why`, at `provider`.
    pub(crate) fn begin_wait(self: &Arc<Now>, harness: &str, until: Duration, provider: &str, why: Why) -> WaitGuard {
        let id = self.waits.next.fetch_add(1, Ordering::SeqCst);
        self.waits.by_harness.lock().unwrap_or_else(|e| e.into_inner()).entry(harness.to_string()).or_default().push((id, until, provider.to_string(), why));
        WaitGuard { now: self.clone(), harness: harness.to_string(), id }
    }

    /// The wait of `harness` that ends last, and when it ends, while any is on.
    fn latest_wait(&self, harness: &str) -> Option<(Duration, String, Why)> {
        let all = self.waits.by_harness.lock().unwrap_or_else(|e| e.into_inner());
        all.get(harness)?.iter().max_by_key(|(_, until, ..)| *until).map(|(_, until, provider, why)| (*until, provider.clone(), *why))
    }
}

impl Holds {
    /// The wait `harness`'s open turn is in, with how long is left of it; `None` when it is in none.
    pub fn waiting(&self, harness: &str) -> Option<Shown> {
        let (until, provider, why) = self.now.latest_wait(harness)?;
        let left = until.checked_sub(self.now())?;
        (!left.is_zero()).then_some(Shown { left, provider, why })
    }

    /// Show a wait of `d` for `call`, until the guard drops: only a call of an open turn
    /// (`interactive`), and only from [`SHOWN_FROM`] on.
    pub(crate) fn show_wait(&self, call: &Call, provider: &str, d: Duration, why: Why) -> Option<WaitGuard> {
        let interactive = call.class.as_deref() == Some(crate::now::Class::Interactive.as_str());
        (interactive && d >= SHOWN_FROM).then(|| self.now.begin_wait(&call.harness, self.now() + d, &shown_name(provider), why))
    }
}

/// A name as every shown name is: one line, nothing invisible, [`NAME_LONGEST`] characters at most.
fn shown_name(name: &str) -> String {
    let visible: String = name.chars().filter(|c| !c.is_control() || c.is_whitespace()).filter(|c| !invisible(*c)).collect();
    let line = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(NAME_LONGEST).collect::<String>().trim_end().to_string()
}

/// Format and joining characters that draw nothing, and the ones that reorder what is drawn.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{feff}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}')
}
