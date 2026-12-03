//! How an ask becomes a turn without making the caller wait (review of #1513, H2).
//!
//! `ask_about_window` is answered at once, `{turn, sees: "pending"}`: `yantrik-y` gives that call
//! eight seconds, and the read of the window can take far longer (the surface 2 s, the tree's
//! lookups, the person's card up to `CARD_WITHIN`, then the tree itself). Everything slow runs on the
//! turn's own thread:
//!
//! 1. the read (while the card is up the turn's note says "Waiting for your answer on the card…"),
//! 2. the audit line, which the turn does not start without,
//! 3. the scope line, from the reading: it comes with the turn's first progress,
//! 4. the model.

use crate::ask_window_reading::Reading;
use crate::bridge::AskError;
use crate::control_ask_window::{finish, note, scoped};

/// What the turn's note says while the person's card is up.
pub(crate) const WAITING: &str = "Waiting for your answer on the card\u{2026}";

/// Begin the turn `id` on a thread of its own and answer the caller at once.
pub(crate) fn start<R, A, M>(id: &str, read: R, audit: A, run: M) -> serde_json::Value
where
    R: FnOnce(&dyn Fn()) -> Reading + Send + 'static,
    A: FnOnce(&Reading) -> Result<(), String> + Send + 'static,
    M: FnOnce(&Reading) -> Result<String, AskError> + Send + 'static,
{
    let turn = id.to_string();
    std::thread::spawn(move || {
        let reading = read(&|| note(&turn, WAITING));
        note(&turn, "");
        if let Err(why) = audit(&reading) {
            // The turn does not start without its audit line.
            finish(&turn, Err(AskError::Failed(format!("nothing was looked at: {why}"))));
            return;
        }
        scoped(&turn, &reading);
        let result = run(&reading);
        finish(&turn, result);
    });
    serde_json::json!({ "turn": id, "sees": "pending" })
}

#[cfg(test)]
#[path = "control_ask_window_turn_tests.rs"]
mod tests;
