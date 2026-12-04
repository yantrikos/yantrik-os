//! `ask_about_window_cancel`: the bubble closed, or its ask went stale (review of #1513, N1).
//!
//! `yantrik-y` calls it when the person closes the bubble or asks again. The turn's thread
//! reads the window, may put up the online card, and then calls the model, none of which has
//! anyone to read it once the bubble is gone: a card pressed afterwards must not send the
//! window's words to a provider for nobody. A cancelled turn:
//!
//! - has its card taken back (`approvals::stored::withdraw`, which reads as `Withdrawn`, so the
//!   waiting turn gets `Answer::Unanswered` and answers from the title);
//! - is skipped by `control_ask_window_turn::start` before the audit line and again before the
//!   model, as is a turn whose record has been forgotten ([`alive`]);
//! - is never evicted while it runs (`control_ask_window::begin`).
//!
//! The action answers only the installed `yantrik-y`, judged as the ask is (`caller_ok`). It only
//! ever makes the desktop less permissive: it can stop a turn and take back a card, never allow one.

use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use crate::control_ask_window::{caller_ok, with_turns};

pub(crate) const CANCEL: &str = "ask_about_window_cancel";

/// How long a turn is wanted without a poll. `yantrik-y` polls every 150 ms, so a turn nobody has
/// asked about for this long has lost its reader (a failed read, a crash, a kill): review of #1513, R1.
pub(crate) const POLL_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether the turn `id` is still wanted: its record exists, has not been cancelled, and has been
/// polled within [`POLL_WITHIN`].
pub(crate) fn alive(id: &str) -> bool {
    with_turns(|t| t.get(id).is_some_and(|t| wanted(t)))
}

fn wanted(t: &crate::control_ask_window::Turn) -> bool {
    !t.cancelled && t.last_polled.elapsed() < POLL_WITHIN
}

/// The turn `id` has put up the card `card`, or (with an empty `card`) is asking whether it is
/// still wanted, as its card's wait does on every tick. Whether the turn is still wanted: a `false`
/// means the caller must take the card back at once.
pub(crate) fn card_up(id: &str, card: &str) -> bool {
    with_turns(|t| match t.get_mut(id) {
        Some(turn) if wanted(turn) => {
            if !card.is_empty() {
                turn.card = Some(card.to_string());
            }
            true
        }
        _ => false,
    })
}

/// Cancel the turn `id` and withdraw its card. Whether there was a turn to cancel.
pub(crate) fn cancel(id: &str) -> bool {
    let (found, card) = with_turns(|t| match t.get_mut(id) {
        Some(turn) => {
            turn.cancelled = true;
            // Finished as far as the caller can tell, so the record can be forgotten in its time.
            turn.done = true;
            turn.pending.clear();
            turn.note.clear();
            (true, turn.card.take())
        }
        None => (false, None),
    });
    if let Some(card) = card {
        crate::approvals::stored::withdraw(&card);
    }
    found
}

pub(crate) fn actions(surface: ControlSurface) -> ControlSurface {
    surface.action(
        Action::new(
            CANCEL,
            "Y Anywhere: the bubble closed, or its ask went stale; stop the turn and take back its card. Answers only the installed yantrik-y",
        )
        .arg(Param::text("turn").describe("The turn ask_about_window began")),
        |args| {
            caller_ok()?;
            Ok(serde_json::json!({ "cancelled": cancel(args["turn"].as_str().unwrap_or("")) }))
        },
    )
}

#[cfg(test)]
#[path = "control_ask_window_cancel_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "control_ask_window_poll_tests.rs"]
mod poll_tests;
