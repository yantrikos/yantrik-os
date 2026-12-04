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
use crate::control_ask_window::{finish, note, scoped, with_turns};
use crate::control_ask_window_cancel::{alive, cancel, card_up};

/// What the turn's note says while the person's card is up.
pub(crate) const WAITING: &str = "Waiting for your answer on the card\u{2026}";

/// Whatever way the turn's thread ends, even a panic, the turn is finished: its slot is not held
/// until the shell restarts (review of #1513, R2). A turn already finished is left as it is.
struct Ends(String);

impl Drop for Ends {
    fn drop(&mut self) {
        let open = with_turns(|t| t.get(&self.0).is_some_and(|t| !t.done));
        if open {
            finish(
                &self.0,
                Err(AskError::Failed("the answer stopped unexpectedly".into())),
            );
        }
    }
}

/// Begin the turn `id` on a thread of its own and answer the caller at once.
///
/// The turn is skipped, with nothing audited and nothing sent, before the audit line and again
/// before the model, once it is cancelled or its record is gone (review of #1513, N1). `private`
/// is asked just before the model: Private mode switched on while the card was up stops the turn
/// there (N5).
pub(crate) fn start<R, A, M, P>(
    id: &str,
    read: R,
    private: P,
    audit: A,
    run: M,
) -> serde_json::Value
where
    R: FnOnce(&dyn Fn(), &dyn Fn(&str) -> bool) -> Reading + Send + 'static,
    P: FnOnce() -> bool + Send + 'static,
    A: FnOnce(&Reading) -> Result<(), String> + Send + 'static,
    M: FnOnce(&Reading) -> Result<String, AskError> + Send + 'static,
{
    let turn = id.to_string();
    std::thread::spawn(move || {
        let _ends = Ends(turn.clone());
        let reading = read(&|| note(&turn, WAITING), &|card| card_up(&turn, card));
        if !alive(&turn) {
            cancel(&turn);
            return;
        }
        note(&turn, "");
        if let Err(why) = audit(&reading) {
            // The turn does not start without its audit line.
            finish(
                &turn,
                Err(AskError::Failed(format!("nothing was looked at: {why}"))),
            );
            return;
        }
        scoped(&turn, &reading);
        if !alive(&turn) {
            cancel(&turn);
            return;
        }
        if private() {
            finish(
                &turn,
                Err(AskError::Failed(crate::private_mode::PAUSED.into())),
            );
            return;
        }
        let result = run(&reading);
        finish(&turn, result);
    });
    serde_json::json!({ "turn": id, "sees": "pending" })
}

#[cfg(test)]
#[path = "control_ask_window_turn_tests.rs"]
mod tests;
