//! What a card raised on an agent's behalf shares, whatever it is about (mail, a web search): leaving
//! an agent alone after a no or a card nobody answered, one card waiting at a time for each agent, and
//! the wait itself off the UI thread.
//!
//! Each kind of ask ([`Kind`]) has its own record, so a no to a mail does not silence a search. The
//! sentences say what the ask is ([`Kind::THING`]).

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::approvals;

/// Why an agent is being left alone, and for how long.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quiet {
    /// The person said no: [`approvals::DENIAL_QUIET`].
    Declined,
    /// The card expired with no answer: [`UNANSWERED_QUIET`].
    Unanswered,
}

/// After a card nobody answered, the same agent puts up no new card of that kind for this long: the person is away or
/// busy, and asking again is how a stack of cards and critical notifications builds up.
pub const UNANSWERED_QUIET: Duration = Duration::from_secs(300);

impl Quiet {
    fn lasts(self) -> Duration {
        match self {
            Quiet::Declined => approvals::DENIAL_QUIET,
            Quiet::Unanswered => UNANSWERED_QUIET,
        }
    }
}

/// One kind of ask: its own records, and what it is called in a sentence.
pub trait Kind {
    /// "mail", "search": `a {THING} from you`.
    const THING: &'static str;
    fn state() -> &'static State;
}

/// A kind's records: who is being left alone, and who has a card waiting.
pub struct State {
    left_alone: Mutex<Option<HashMap<String, (Instant, Quiet, Option<u64>)>>>,
    waiting: Mutex<Option<HashSet<String>>>,
}

impl State {
    pub const fn new() -> State {
        State { left_alone: Mutex::new(None), waiting: Mutex::new(None) }
    }
}

/// `agent` was told no, or got no answer, at `at`, in the person's turn number `turn` (`None` for a call that had no turn of the
/// person). After either, nothing of that kind from that agent is put up
/// for the time that kind lasts, whatever it says: the store's own quiet is for the identical request, and one
/// changed character would otherwise be a new card, a new screen grab and a new critical notification (#1672 review). The quiet
/// is of that turn: a later turn of the person starts afresh (see [`quiet_left`]).
pub fn left_alone<K: Kind>(agent: &str, at: Instant, why: Quiet, turn: Option<u64>) {
    K::state().left_alone.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(agent.to_string(), (at, why, turn));
}

/// How long `agent` is still left alone at `now`, and why, for a call in the person's turn number `turn` (`None`: a call that has
/// no turn of the person). Within the turn the no was given in, and for a call with no turn, it holds, so an agent does not nag; a
/// later turn of the person is a new asking and is not held by it.
pub fn quiet_left<K: Kind>(agent: &str, now: Instant, turn: Option<u64>) -> Option<(u64, Quiet)> {
    let held = K::state().left_alone.lock().unwrap_or_else(|e| e.into_inner());
    let (at, why, of) = *held.as_ref()?.get(agent)?;
    if turn.is_some() && turn != of {
        return None;
    }
    let over = now.checked_duration_since(at)?;
    why.lasts().checked_sub(over).map(|left| (left.as_secs() + 1, why))
}

/// The sentence for an agent that is being left alone.
pub fn quiet_sentence<K: Kind>(left: u64, why: Quiet) -> String {
    let thing = K::THING;
    match why {
        Quiet::Declined => format!(
            "the person said no to a {thing} from you a moment ago, so no {thing} from you is put in front of them for {left} more seconds, \
             whatever it says. Do not ask again unless they bring it up. Nothing was sent."
        ),
        Quiet::Unanswered => format!(
            "the last card for a {thing} from you was not answered, so no {thing} from you is put in front of the person for {left} more seconds, \
             whatever it says. They are away or busy; do not ask again until they are back. Nothing was sent."
        ),
    }
}

/// An agent with a card of this kind waiting on the person: one card at a time each, so an agent cannot stack
/// cards or put a declined one up again while an earlier one is still on screen.
pub struct Waiting<K: Kind>(String, PhantomData<K>);

impl<K: Kind> Waiting<K> {
    pub fn enter(agent: &str) -> Result<Waiting<K>, String> {
        let mut held = K::state().waiting.lock().unwrap_or_else(|e| e.into_inner());
        if !held.get_or_insert_with(HashSet::new).insert(agent.to_string()) {
            return Err(format!(
                "a {} from this agent is already waiting for the person's answer, and only one card is put up at a time. \
                 Wait for that answer; do not ask again. Nothing was sent.",
                K::THING
            ));
        }
        Ok(Waiting(agent.to_string(), PhantomData))
    }
}

impl<K: Kind> Drop for Waiting<K> {
    fn drop(&mut self) {
        if let Some(held) = K::state().waiting.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            held.remove(&self.0);
        }
    }
}

/// How the person's answer is waited for: until it comes or `wait` is over, polling the card.
pub fn answer_of(id: &str, wait: Duration) -> Option<approvals::Status> {
    let until = Instant::now() + wait;
    while approvals::status(id) == Some(approvals::Status::Pending) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    approvals::status(id)
}

/// Waits are long (a card's whole life), so the work goes off the UI thread: `answering` for a caller that can be
/// told later, or done here for one that cannot.
pub fn off_the_ui_thread(work: impl FnOnce() -> Result<serde_json::Value, String> + Send + 'static) -> Result<serde_json::Value, String> {
    yantrik_app_runtime::control::answer_later(work).map(|()| serde_json::json!({ "answering": "off the UI thread" })).or_else(|work| work())
}

#[cfg(test)]
#[path = "agent_asks_tests.rs"]
mod tests;
