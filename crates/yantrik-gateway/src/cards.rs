//! The spent-quota card, from the gateway's side (#1532): a call whose account's day is spent is
//! held, bounded, while the shell asks the person; the answer is the choice made on the card, and
//! the same request goes on from where it stopped. In memory, bounded, and content-free: a card is
//! the options, the wait and the mind it is for, never a word of the request.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::spent::{auto_option, SpentOption};

/// How long a held request waits for the person. A couple of minutes: a harness's own client gives
/// up on a silent connection soon after.
pub const HOLD_FOR: Duration = Duration::from_secs(120);
/// The most cards open at once.
pub const MAX_OPEN: usize = 16;

/// What happened to the account, for the card's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Why {
    /// Our own free row's day is spent.
    #[default]
    FreeDay,
    /// The day of an account on a key the person typed in is spent.
    Day,
    /// The account has no credit left.
    NoCredit,
}

/// A question waiting on the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: u64,
    /// The mind whose call is held.
    pub harness: String,
    /// The account whose day is spent, as the person reads it.
    pub provider: String,
    /// The account is on this computer or network.
    pub from_local: bool,
    /// How long until the day ends.
    pub resets_in: Duration,
    /// What happened to the account.
    pub why: Why,
    /// The account named a time (`resets_in` is its own); without one "wait" is not offered with a clock.
    pub named: bool,
    /// Ranked: what [`crate::spent::rank`] made of the candidates.
    pub options: Vec<SpentOption>,
    /// About how many tokens the held call needs, for "room for about N more like this".
    pub need: u64,
}

/// What the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Carry on with `model` (`<account>/<model>`, one the card offered). `auto`: and switch by
    /// itself next time, which only a switch [`auto_allowed`] may be.
    Switch { model: String, auto: bool },
    /// Wait for the day to end: the held request is let go, and the harness is told when.
    Wait,
}

struct Slot {
    card: Card,
    choice: Option<Choice>,
}

#[derive(Default)]
struct State {
    next: u64,
    open: Vec<Slot>,
}

pub struct Cards {
    hold_for: Duration,
    state: Mutex<State>,
    changed: Condvar,
}

impl Default for Cards {
    fn default() -> Self {
        Cards::holding(HOLD_FOR)
    }
}

impl Cards {
    pub(crate) fn wake_cancelled(&self) {
        // Pair with the cancellation check under the same lock in ask.
        let _state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.changed.notify_all();
    }

    pub fn holding(hold_for: Duration) -> Cards {
        Cards { hold_for, state: Mutex::new(State::default()), changed: Condvar::new() }
    }

    /// The cards waiting on the person now, oldest first.
    pub fn pending(&self) -> Vec<Card> {
        self.state.lock().map(|s| s.open.iter().filter(|o| o.choice.is_none()).map(|o| o.card.clone()).collect()).unwrap_or_default()
    }

    /// The person's answer to card `id`. Refused, with the reason in words, when the card is gone
    /// (it was answered or let go), the model is not one it offered, or an automatic switch is
    /// asked for one that may not be automatic.
    pub fn choose(&self, id: u64, choice: Choice) -> Result<(), &'static str> {
        let mut state = self.state.lock().map_err(|_| "the card could not be answered")?;
        let slot = state.open.iter_mut().find(|o| o.card.id == id && o.choice.is_none()).ok_or("that question is no longer waiting")?;
        if let Choice::Switch { model, auto } = &choice {
            let option = slot.card.options.iter().find(|o| &o.id == model).ok_or("that model was not offered")?;
            if *auto && !auto_option(slot.card.from_local, option) {
                return Err("a switch onto this computer, or to an account that may cost money, is asked each time");
            }
        }
        slot.choice = Some(choice);
        self.changed.notify_all();
        Ok(())
    }

    /// Hold the call until the person answers or [`HOLD_FOR`] is over. The card is open meanwhile;
    /// `None` when it was let go (waiting, no answer in time, or too many cards open).
    pub(crate) fn ask(&self, mut card: Card) -> Option<Choice> {
        let until = Instant::now() + self.hold_for;
        let mut state = self.state.lock().ok()?;
        if state.open.len() >= MAX_OPEN {
            return None;
        }
        state.next += 1;
        card.id = state.next;
        let id = card.id;
        state.open.push(Slot { card, choice: None });
        let answer = loop {
            if crate::interrupt::cancelled() { break None; }
            if let Some(c) = state.open.iter().find(|o| o.card.id == id).and_then(|o| o.choice.clone()) {
                break Some(c);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break None;
            }
            state = match self.changed.wait_timeout(state, left) {
                Ok((s, _)) => s,
                Err(_) => return None,
            };
        };
        state.open.retain(|o| o.card.id != id);
        answer.filter(|c| *c != Choice::Wait)
    }
}
