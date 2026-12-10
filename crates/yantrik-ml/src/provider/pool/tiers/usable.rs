//! When a free tier is usable: the one rule every place that offers a free tier asks (the pool,
//! the account list the picker and the gateway's spent card are built from, Settings' free rows,
//! the "Start free" qualifier). A tier whose published limit cannot carry a conversation is not
//! offered, however free it is (#1588: OVHcloud's keyless tier is one request a year).

use super::{Counts, FreeTier, Reset, FREE_TIERS};

/// The fewest requests an hour a tier must be able to take to be offered. A turn with tools is
/// several requests; below this a person gets one answer and then waits.
pub const MIN_REQUESTS_PER_HOUR: u64 = 10;

impl FreeTier {
    /// The most requests this tier will take within one hour, when it publishes a request limit:
    /// the smallest of its limits, each read as what fits in an hour. A window shorter than an
    /// hour is scaled up to it; a longer one (a day, a year) can be spent inside one hour, so its
    /// whole amount counts. `None` when no request limit is published (the pool learns it from
    /// refusals).
    pub fn requests_per_hour(&self) -> Option<u64> {
        self.limits
            .iter()
            .filter(|l| l.counts == Counts::Requests)
            .map(|l| match l.reset {
                Reset::Rolling(secs) if secs > 0 && secs < 3600 => l.amount.saturating_mul(3600 / secs),
                _ => l.amount,
            })
            .min()
    }

    /// Whether this tier is offered at all: its request limit allows at least
    /// [`MIN_REQUESTS_PER_HOUR`]. A tier with no published request limit is usable.
    pub fn is_usable(&self) -> bool {
        self.requests_per_hour().is_none_or(|n| n >= MIN_REQUESTS_PER_HOUR)
    }
}

/// The free tiers that are usable, in the catalogue's order.
pub fn usable_tiers() -> impl Iterator<Item = &'static FreeTier> {
    FREE_TIERS.iter().filter(|t| t.is_usable())
}

/// The tier "Start free, no account" would lead with (#1274): one that needs no key and does not
/// train on prompts, and is usable. `None` today: there is none, so that card is not shown.
pub fn start_free_tier() -> Option<&'static FreeTier> {
    usable_tiers().find(|t| !t.needs_key && !t.trains_on_prompts)
}
