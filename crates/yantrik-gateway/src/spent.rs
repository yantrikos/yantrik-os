//! The options offered when an account's day is spent (#1532): which of the person's other models
//! can carry on the same answer, in what order, and which of them may be switched to without
//! asking. Pure: the gateway ([`crate::switch`]) decides what can take the call and hands the
//! candidates in; the order, the privacy rule and the words are decided here.
//!
//! The order is the person's: their own models (on this computer or network, free and private)
//! first, then free accounts with room left today (the most room first), then paid accounts. The
//! words never name a key, an address or a status code.

use serde::Serialize;
use serde_json::{json, Value};

use crate::budget::short;

/// What an option costs the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// On this computer or network.
    Own,
    /// An account whose tier publishes a day limit (a free tier), so it has room to count.
    Free,
    /// Any other account of the person's.
    Paid,
}

/// One model the same answer could carry on with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpentOption {
    /// `<account>/<model>`: what [`crate::cards::Choice::Switch`] names.
    pub id: String,
    /// The account as the person reads it ("OVHcloud (free)").
    pub provider: String,
    pub kind: Kind,
    /// On this computer or network: nothing leaves.
    pub local: bool,
    /// Tokens still to be had today, where the account publishes a limit.
    pub room: Option<u64>,
    /// Where the person's list puts it: the tie-break.
    pub order: usize,
}

impl SpentOption {
    /// The line on the card: where it runs, whether it leaves this computer, and its room.
    pub fn words(&self, need: u64) -> String {
        let place = if self.local { "stays on this computer or network" } else { "leaves this computer" };
        let more = match (self.kind, self.room) {
            (Kind::Paid, _) => " · uses your paid account".to_string(),
            (_, Some(left)) if need > 0 => format!(" · room for about {} more like this", (left / need).max(1)),
            _ => String::new(),
        };
        format!("{} · {place}{more}", self.provider)
    }
}

/// The options in the order they are offered.
pub fn rank(mut options: Vec<SpentOption>) -> Vec<SpentOption> {
    options.sort_by_key(|o| (o.kind, std::cmp::Reverse(if o.kind == Kind::Free { o.room.unwrap_or(u64::MAX) } else { 0 }), o.order));
    options
}

/// Whether the gateway may switch from a model on `from_local` to one on `to_local` without asking.
/// Only between accounts that are both off this computer: a switch never takes a conversation off
/// this computer, and one onto it is a choice the person makes, so it is asked each time. (The
/// destination is always one policy lets the call go to: never an account set to Don't share.)
pub fn auto_allowed(from_local: bool, to_local: bool) -> bool {
    !from_local && !to_local
}

/// Whether `o` may be switched to without asking: off this computer like the account it leaves,
/// and a free account with a known daily limit. A paid account, or one whose day is not known, is
/// never switched to by itself: it costs money or may, so the person chooses it on the card.
pub fn auto_option(from_local: bool, o: &SpentOption) -> bool {
    auto_allowed(from_local, o.local) && o.kind == Kind::Free
}

/// The first option the gateway may switch to without asking, when there is one.
pub fn first_auto(from_local: bool, options: &[SpentOption]) -> Option<&SpentOption> {
    options.iter().find(|o| auto_option(from_local, o))
}

/// The structured part of a refusal the person was not there to answer: what the card showed, so a
/// harness (or a test) can read the options. Names and words only.
pub fn detail(options: &[SpentOption], need: u64, resets_in_secs: u64) -> Value {
    let listed: Vec<Value> = options
        .iter()
        .map(|o| json!({ "model": o.id, "words": o.words(need), "leaves_computer": !o.local, "kind": o.kind }))
        .collect();
    json!({ "quota_spent": { "resets_in_seconds": resets_in_secs, "options": listed } })
}

/// "about 12 questions left today" for the model chip once the day is mostly used (the quiet line,
/// #1532). `None` below four fifths of the day's tokens or requests.
pub fn quiet_line(provider: &str, tokens: Option<(u64, u64)>, requests: Option<(u64, u64)>, used_requests: u64) -> Option<String> {
    let nearly = |(used, limit): (u64, u64)| limit > 0 && used.saturating_mul(5) >= limit.saturating_mul(4) && used < limit;
    if !tokens.is_some_and(nearly) && !requests.is_some_and(nearly) {
        return None;
    }
    // A question is what the day's calls have averaged; before any, a few thousand tokens.
    let each = tokens.filter(|_| used_requests > 0).map_or(3_000, |(used, _)| (used / used_requests).max(1));
    let by_tokens = tokens.map(|(used, limit)| limit.saturating_sub(used) / each);
    let by_requests = requests.map(|(used, limit)| limit.saturating_sub(used));
    let left = [by_tokens, by_requests].into_iter().flatten().min()?;
    Some(format!("{provider}: about {} left today", match left { 1 => "1 question".to_string(), n => format!("{} questions", short(n)) }))
}
