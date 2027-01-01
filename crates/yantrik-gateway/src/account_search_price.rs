//! What a search at a paid account costs, and what the person is asked before the first one (#2121, step 2). The price stands here and
//! nowhere else, with the date it was read.

/// What the maker charges for 1,000 searches, in dollars, besides the tokens. Read on [`PRICE_READ_ON`] from the maker's documentation
/// ("On the Claude API, web search costs $10 USD per 1,000 searches").
pub const DOLLARS_PER_1000_SEARCHES: u32 = 10;
/// The day the price above was read.
pub const PRICE_READ_ON: &str = "30 December 2026";

/// What one search costs, in cents, rounded up: the search itself, not the tokens.
pub const fn cents_per_search() -> u32 {
    (DOLLARS_PER_1000_SEARCHES * 100).div_ceil(1000)
}

/// What the person said to the question of a search that costs money, kept with the account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consent {
    /// Not asked yet.
    #[default]
    Unasked,
    /// "Yes, from now on".
    Always,
    /// "No, use the free engines".
    Never,
}

/// The question on the card, with the price in it.
pub fn question() -> String {
    let cents = cents_per_search();
    format!("Search with your Claude account? A search costs about {cents} cent{}. The words you search for go to Claude.", if cents == 1 { "" } else { "s" })
}

/// The three answers, in the order they are drawn.
pub const ANSWERS: [&str; 3] = ["Yes, from now on", "Only this time", "No, use the free engines"];

/// Whether the person is asked before a search at an account that has said `consent`: once, whatever the mode (it is about money).
pub fn question_due(consent: Consent) -> bool {
    consent == Consent::Unasked
}

/// The name of a place of a search as the card and the receipt say it: with what a search costs beside it, when it costs.
pub fn place_label(name: &str) -> String {
    if name == crate::account_search_claude::NAME {
        let cents = cents_per_search();
        format!("{name} (about {cents} cent{} a search)", if cents == 1 { "" } else { "s" })
    } else {
        name.to_string()
    }
}

// The shell and its gateway run in this process. A card's answer travels to
// loopback only as an id. The words never go in a grant file or the call log.
use std::sync::{Mutex, atomic::{AtomicU64, Ordering}};

struct Binding {
    id: u64,
    account: String,
    words: String,
    once: bool,
}

static OPEN: Mutex<Vec<Binding>> = Mutex::new(Vec::new());

/// A single pending press. Cancelling the operation also withdraws the press.
pub struct Press(u64);

impl Press {
    pub fn new(account: &str, words: &str, once: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).push(Binding {
            id, account: account.into(), words: words.into(), once,
        });
        Self(id)
    }

    pub fn id(&self) -> u64 {
        self.0
    }
}

impl Drop for Press {
    fn drop(&mut self) {
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|b| b.id != self.0);
    }
}

/// Only the shell route consumes an answer, after the normal harness check.
pub(crate) fn take(id: u64, words: &str) -> Option<(String, bool)> {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let i = open.iter().position(|b| b.id == id)?;
    let b = open.swap_remove(i);
    (b.words == words).then_some((b.account, b.once))
}
