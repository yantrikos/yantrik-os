//! What the shell remembers of one agent's turn on the web (#2049, web 2).
//!
//! The results a mind was really shown by its last search, and the pages it has read from them. In
//! memory only, by the agent **as verified** (never a name the caller gives), the taint scope's id and
//! the number of the person's turn: an entry that is not for exactly this agent, scope and turn is not
//! there. So it is gone when the turn ends, at a new chat (a new scope), at a stop, at a lock
//! ([`Turns::forget_all`]) and at a new search, and a mind cannot use another agent's results or an
//! earlier turn's.
//!
//! Pure: the clock and the turn's number are handed in, and nothing here knows the network, a card or
//! the shell. Addresses are the parsed form (`Url::to_string()`), compared as text.
//!
//! The rule it holds is the issue's: no second card for at most [`FREE_PAGES`] different results of the
//! last search, each asked of the site once, while the person's turn is open. Anything else is a card
//! ([`Plan::Card`]), and a page already read is read on from the kept text ([`Plan::Kept`]).
//!
//! **Every request counts, whatever comes back.** [`Turns::claim`] takes the place a free page uses under the
//! caller's lock, before the request leaves, and the place is never given back: a page that failed (a 404, a
//! timeout, "needs a browser") is not asked again without a card, and a fourth is a card whichever of the
//! three failed, so the order of failures carries nothing out.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

/// At most this many different results of one search are read with no card of their own.
pub const FREE_PAGES: usize = 3;
/// At most this many agents are remembered; when full the oldest goes.
pub const MOST_AGENTS: usize = 8;
/// At most this many bytes of page text in all; when over, the oldest agents go.
pub const MOST_BYTES: usize = 2_000_000;
/// At most this many pages are kept for one agent's turn (the free ones and those read after a card).
pub const MOST_KEPT: usize = 8;

/// Whose turn: the agent as the shell verified it, the taint scope it is in, and the number of the
/// person's turn that is open for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whose {
    agent: String,
    scope: String,
    turn: u64,
}

impl Whose {
    /// `None` for an agent that was not verified, or no turn of the person's open: nothing is
    /// remembered for them, and every fetch asks.
    pub fn new(agent: &str, scope: &str, turn: Option<u64>) -> Option<Whose> {
        Some(Whose { agent: agent.to_string(), scope: scope.to_string(), turn: turn? }).filter(|w| !w.agent.is_empty())
    }
}

/// A page that was read, kept so that `from` reads on without a second request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The address it really came from, after redirects.
    pub address: String,
    pub text: String,
    pub cut: bool,
}

/// What the shell does with a request to read `address`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Read already: answer from the kept text, ask the site nothing.
    Kept,
    /// A result of this turn's last search, among the first [`FREE_PAGES`] different ones: no card.
    Free,
    /// A card, for this reason.
    Card(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No verified agent, or no turn of the person's open for it.
    NoTurn,
    /// Nothing was searched in this turn and chat by this agent (an earlier turn's search, another
    /// chat's, or none).
    NoSearch,
    /// Not one of the results the mind was shown.
    NotShown,
    /// The fourth different page of one search.
    FourthPage,
    /// "Only places I approve", or the proxy's mode could not be read: every page asks.
    OnlyApproved,
    /// This address was already asked of its site in this search, and nothing was kept (it failed, timed out, or needed a
    /// browser): the place it took is not given back, and asking again is a card.
    AskedBefore,
}

struct Held {
    whose: Whose,
    used: Instant,
    shown: Vec<String>,
    /// The results whose free place was taken, read or not. Never given back.
    asked: Vec<String>,
    /// The pages read, by any address, so that `from` reads on with no card and no request.
    kept: Vec<(String, Kept)>,
}

impl Held {
    fn bytes(&self) -> usize {
        self.kept.iter().map(|(_, k)| k.text.len()).sum()
    }
}

pub struct Turns {
    held: Vec<Held>,
}

impl Turns {
    pub const fn new() -> Turns {
        Turns { held: Vec::new() }
    }

    fn of(&self, whose: &Whose) -> Option<&Held> {
        self.held.iter().find(|h| &h.whose == whose)
    }

    /// A search was answered: these results (parsed addresses, in the order the mind was shown them) are
    /// the only ones its numbers and addresses mean now. Everything remembered for the agent before goes,
    /// whatever scope or turn it was for.
    pub fn searched(&mut self, whose: &Whose, shown: Vec<String>, now: Instant) {
        self.held.retain(|h| h.whose.agent != whose.agent);
        self.held.push(Held { whose: whose.clone(), used: now, shown, asked: Vec::new(), kept: Vec::new() });
        while self.held.len() > MOST_AGENTS {
            self.drop_oldest();
        }
    }

    fn drop_oldest(&mut self) {
        if let Some(at) = self.held.iter().enumerate().min_by_key(|(_, h)| h.used).map(|(at, _)| at) {
            self.held.remove(at);
        }
    }

    /// The address of result `number` (from 1), if the mind was shown that many.
    pub fn address_of(&self, whose: &Whose, number: usize) -> Option<&str> {
        number.checked_sub(1).and_then(|at| self.of(whose)?.shown.get(at)).map(String::as_str)
    }

    /// How a request for `address` goes. `ask_always` is the reason every page asks regardless
    /// ("Only places I approve"): nothing is free then. A text already read, for this agent, scope and turn, is looked at before it:
    /// the next part of it sends nothing, so it asks nothing.
    pub fn plan(&self, whose: Option<&Whose>, address: &str, ask_always: Option<Why>) -> Plan {
        if whose.and_then(|w| self.of(w)).is_some_and(|held| held.kept.iter().any(|(a, _)| a == address)) {
            return Plan::Kept;
        }
        if let Some(why) = ask_always {
            return Plan::Card(why);
        }
        let Some(whose) = whose else { return Plan::Card(Why::NoTurn) };
        let Some(held) = self.of(whose) else { return Plan::Card(Why::NoSearch) };
        if held.kept.iter().any(|(a, _)| a == address) {
            return Plan::Kept;
        }
        if !held.shown.iter().any(|a| a == address) {
            return Plan::Card(Why::NotShown);
        }
        if held.asked.iter().any(|a| a == address) {
            return Plan::Card(Why::AskedBefore);
        }
        if held.asked.len() >= FREE_PAGES {
            return Plan::Card(Why::FourthPage);
        }
        Plan::Free
    }

    /// [`Turns::plan`], and for a [`Plan::Free`] the place it uses is taken, in one step: the caller holds its lock across the call,
    /// and does it before the request leaves. A card takes no place.
    pub fn claim(&mut self, whose: Option<&Whose>, address: &str, ask_always: Option<Why>) -> Plan {
        let plan = self.plan(whose, address, ask_always);
        if let (Plan::Free, Some(whose)) = (&plan, whose) {
            if let Some(held) = self.held.iter_mut().find(|h| &h.whose == whose) {
                held.asked.push(address.to_string());
            }
        }
        plan
    }

    /// The page read at `address`, if it was.
    pub fn kept(&self, whose: &Whose, address: &str) -> Option<&Kept> {
        self.of(whose)?.kept.iter().find(|(a, _)| a == address).map(|(_, k)| k)
    }

    /// `address` was read, free or after a card, by a result's number or by its address: keep the text, once, so that the next
    /// part of it asks nothing. When the agent has nothing yet (a page read by its address with no search) it gets an entry with no
    /// results. When the text of all agents is over [`MOST_BYTES`] the oldest go (this agent's own entry last), and the next fetch asks.
    pub fn remember(&mut self, whose: &Whose, address: &str, page: Kept, now: Instant) {
        if !self.held.iter().any(|h| &h.whose == whose) {
            self.held.retain(|h| h.whose.agent != whose.agent);
            self.held.push(Held { whose: whose.clone(), used: now, shown: Vec::new(), asked: Vec::new(), kept: Vec::new() });
            while self.held.len() > MOST_AGENTS {
                self.drop_oldest();
            }
        }
        let Some(held) = self.held.iter_mut().find(|h| &h.whose == whose) else { return };
        held.used = now;
        if held.kept.iter().any(|(a, _)| a == address) || held.kept.len() >= MOST_KEPT {
            return;
        }
        held.kept.push((address.to_string(), page));
        while self.held.iter().map(Held::bytes).sum::<usize>() > MOST_BYTES {
            let mine = self.held.iter().position(|h| &h.whose == whose);
            // The oldest of the others first; only when nothing else is left, this one.
            let victim = self.held.iter().enumerate().filter(|(at, _)| Some(*at) != mine).min_by_key(|(_, h)| h.used).map(|(at, _)| at).or(mine);
            match victim {
                Some(at) => {
                    self.held.remove(at);
                }
                None => break,
            }
        }
    }

    /// One agent's turn ended, was stopped, or it began a new chat.
    pub fn forget(&mut self, agent: &str) {
        self.held.retain(|h| h.whose.agent != agent);
    }

    /// A lock, or a stop of everything.
    pub fn forget_all(&mut self) {
        self.held.clear();
    }

    #[cfg(test)]
    pub fn agents(&self) -> usize {
        self.held.len()
    }
}

/// Whether every page asks because of what the egress proxy answered to `status`: under "Only places I approve" (`enforce`), and
/// whenever there is no answer (not read, not ok, no mode, a mode this program does not know). Only `audit` and `guarded` let the
/// free pages go: the proxy holds the `yantrik-mind` account only, and the shell reads pages as the person.
pub fn egress_asks(answer: Option<&serde_json::Value>) -> bool {
    let known_open = answer.filter(|a| a["ok"] == true).and_then(|a| a["mode"].as_str()).is_some_and(|m| m == "audit" || m == "guarded");
    !known_open
}

/// One search at a time for the whole desktop, the person's own first. A mind's search is refused while any
/// other is on (its card up, or being sent) and while the person has one of their own; the person's is never
/// refused, and holds the mind's off for as long as it lasts.
#[derive(Default)]
pub struct Desk {
    mind: AtomicBool,
    person: AtomicUsize,
}

/// Held while a search is the desktop's one.
pub struct Search<'a>(&'a Desk, bool);

impl Desk {
    pub const fn new() -> Desk {
        Desk { mind: AtomicBool::new(false), person: AtomicUsize::new(0) }
    }

    /// A mind's search, or the sentence for why not now.
    pub fn mind(&self) -> Result<Search<'_>, &'static str> {
        if self.person.load(Ordering::SeqCst) > 0 {
            return Err("the person is searching the web themselves right now, and theirs goes first. Try again in a minute. Nothing was sent.");
        }
        if self.mind.swap(true, Ordering::SeqCst) {
            return Err("another web search is waiting for the person's answer, and the desktop does one at a time. Try again in a minute. Nothing was sent.");
        }
        Ok(Search(self, true))
    }

    /// The person's own search (the companion's, for them). Nothing calls it yet: the companion's search runs in its own tools,
    /// and the shell does not see it start.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn person(&self) -> Search<'_> {
        self.person.fetch_add(1, Ordering::SeqCst);
        Search(self, false)
    }
}

impl Drop for Search<'_> {
    fn drop(&mut self) {
        if self.1 {
            self.0.mind.store(false, Ordering::SeqCst);
        } else {
            self.0.person.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
#[path = "web_turn_tests.rs"]
mod tests;
