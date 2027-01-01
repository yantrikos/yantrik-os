//! Which turn of a chat is running, for the voice (#2179): a count per mind, so that a read can be stamped with the turn it was made in
//! (`voice_marks`) and the answer asks for what its own turn read. Kept in memory only: a read stamped before a restart is old by then.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Default)]
struct Turns {
    number: u64,
    /// A turn that was begun by voice is being answered now: a read made then is of that turn, and no other.
    spoken_running: bool,
}

fn all() -> MutexGuard<'static, HashMap<String, Turns>> {
    static TURNS: OnceLock<Mutex<HashMap<String, Turns>>> = OnceLock::new();
    TURNS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
}

/// A turn begins in `mind`'s chat, whoever began it (the person's typing, a program): its number.
pub(crate) fn begin(mind: &str) -> u64 {
    let mut all = all();
    let turns = all.entry(mind.to_string()).or_default();
    turns.number += 1;
    turns.spoken_running = false;
    turns.number
}

/// The turn just begun is a spoken one, answered until [`end`].
pub(crate) fn spoken(mind: &str) {
    all().entry(mind.to_string()).or_default().spoken_running = true;
}

/// The spoken turn is answered.
pub(crate) fn end(mind: &str, number: u64) {
    if let Some(turns) = all().get_mut(mind).filter(|t| t.number == number) {
        turns.spoken_running = false;
    }
}

/// The turn a read made now belongs to, and whether that cannot be told: only while a spoken turn is answered is it known to be that one.
/// Otherwise it counts for the last turn and the next (`Heard::loose`).
pub(crate) fn stamp(mind: &str) -> (u64, bool) {
    let all = all();
    all.get(mind).map_or((0, true), |t| (t.number, !t.spoken_running))
}

/// Is a turn that was begun by voice being answered in `mind`'s chat?
pub(crate) fn answers_a_spoken_one(mind: &str) -> bool {
    all().get(mind).is_some_and(|t| t.spoken_running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_is_of_the_spoken_turn_that_is_answered_and_loose_otherwise() {
        assert_eq!(stamp("turns-a"), (0, true));
        let n = begin("turns-a");
        assert_eq!(stamp("turns-a"), (n, true), "a typed turn, or between turns: this one and the next");
        spoken("turns-a");
        assert_eq!(stamp("turns-a"), (n, false));
        assert!(answers_a_spoken_one("turns-a") && !answers_a_spoken_one("turns-b"));
        end("turns-a", n);
        assert!(!answers_a_spoken_one("turns-a"));
        assert_eq!(stamp("turns-a"), (n, true));
        let m = begin("turns-a");
        assert_eq!(m, n + 1);
        end("turns-a", n);
        spoken("turns-a");
        end("turns-a", n);
        assert_eq!(stamp("turns-a"), (m, false), "the end of an older turn does not end this one");
    }
}
