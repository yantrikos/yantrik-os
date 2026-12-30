//! What the calendar said of an event when a move was asked, kept with the card (#2166).
//!
//! The calendar is asked once, off the thread that draws, when the request comes in. The card is drawn many times: until the answer is
//! there the old card stands, and if the answer comes after the card was first drawn the old card stays, so the question never
//! changes under the person's finger. At the press the calendar is asked again and compared; if the event is not what the question
//! said, the press does nothing and the card says so.
use crate::plain_move::Was;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct Slot {
    event: String,
    /// `None` until the calendar has answered; then what it said of the event, `None` again when it did not know it.
    answer: Option<Option<Was>>,
    /// Decided the first time the card is drawn: whether the question may be the plain one for this card, for good.
    plain: Option<bool>,
    changed: bool,
}

static KEPT: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<String, Slot>) -> R) -> R {
    let mut held = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(held.get_or_insert_with(HashMap::new))
}

/// A card for a move of this event is raised: it will be asked of the calendar by `settle`.
pub(super) fn expect(card: &str, event: &str) {
    with(|all| {
        // Cards are few and short-lived; a store that only grows is bounded by dropping the oldest when it is large.
        if all.len() > 200 {
            all.clear();
        }
        all.insert(card.to_string(), Slot { event: event.to_string(), ..Slot::default() });
    });
}

/// The calendar's answer for the card (`None`: it did not know the event, or did not answer).
pub(super) fn settle(card: &str, answer: Option<Was>) {
    with(|all| {
        if let Some(slot) = all.get_mut(card) {
            slot.answer.get_or_insert(answer);
        }
    });
}

/// What the plain question may say of the card's event: the answer, if it was there when the card was first drawn; never later.
pub(super) fn kept(card: &str) -> Option<Was> {
    with(|all| {
        let slot = all.get_mut(card)?;
        let plain = *slot.plain.get_or_insert(slot.answer.as_ref().is_some_and(Option::is_some) && !slot.changed);
        match (&slot.answer, plain && !slot.changed) {
            (Some(Some(was)), true) => Some(was.clone()),
            _ => None,
        }
    })
}

/// The event to ask the calendar about at the press, when the card was drawn with a plain question.
pub(super) fn to_compare(card: &str) -> Option<String> {
    with(|all| {
        let slot = all.get(card)?;
        (slot.plain == Some(true) && !slot.changed).then(|| slot.event.clone())
    })
}

/// The press, with what the calendar says now: whether the event is what the question said. If not, the card is marked, and says so.
pub(super) fn same_at_press(card: &str, now: Option<Was>) -> bool {
    with(|all| {
        let Some(slot) = all.get_mut(card) else { return true };
        let same = matches!((&slot.answer, &now), (Some(Some(was)), Some(now)) if was == now);
        if !same {
            slot.changed = true;
        }
        same
    })
}

/// Whether the press found the event changed since the question was asked.
pub(super) fn changed(card: &str) -> bool {
    with(|all| all.get(card).is_some_and(|slot| slot.changed))
}

/// What the card says when it found the event changed.
pub(super) const CHANGED: &str = "The event changed in the calendar after this was asked, so Allow did nothing. Its changes are in the rows below.";

#[cfg(test)]
#[path = "plain_event_tests.rs"]
mod tests;
