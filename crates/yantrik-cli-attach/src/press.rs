//! Positive evidence of a pointer press, for Give and Take back.
//!
//! `turn_source::typed()` says only that the call did not come over the control socket: the
//! absence of a program. This says that a pointer went down on the button, as the Slint backend
//! delivered it, a moment ago, and that this press is the one that uses it. The button's
//! `pointer-event` stamps [`PressGate::pointer_down`] (a global callback, so only the toolkit's
//! own event dispatch reaches it from a pointer); the press callback then calls
//! [`PressGate::admit`], which fails without a fresh stamp, spends it (one down admits one
//! press), and fails for anything that came over the control socket.
//!
//! The stamp names the control and the operation it was made on (`give:<account>` or
//! `back:<account>`): it admits that press and no other, so a down on another row, or on Take
//! back, cannot be spent on Give.
//!
//! What it cannot tell apart is a compositor-level synthetic pointer (a same-account `ydotool`,
//! `wlrctl`): that input is indistinguishable from a mouse to every pointer-only control the
//! desktop has, Allow included. That limit is stated in the PR; this closes the gap that
//! remained inside the shell: a bare callback invocation with no pointer behind it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a pointer-down may wait for its click to arrive. A click is down then up, normally
/// well under a second; this is generous for a slow press and short enough that a stale down is
/// not reused.
pub const FRESH: Duration = Duration::from_secs(3);

pub const REFUSED: &str =
    "Only a press on the desktop gives an agent its tools or takes them back; a program cannot.";

#[derive(Default)]
pub struct PressGate {
    /// When, and on which control and operation (`give:codex`, `back:codex`: the id the button
    /// carries), the pointer went down.
    down: Mutex<Option<(Instant, String)>>,
}

impl PressGate {
    pub const fn new() -> PressGate {
        PressGate {
            down: Mutex::new(None),
        }
    }

    /// A pointer went down on the button whose press is `target` (`give:<agent>` or
    /// `back:<agent>`). It is good for that control and that operation only.
    pub fn pointer_down(&self, now: Instant, target: &str) {
        *self.down.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, target.to_string()));
    }

    /// Whether this press may proceed. `from_socket` is the shell's own mark that the callback is
    /// being driven by a program on the control socket. A fresh pointer-down is spent either way
    /// the answer goes, so one down never admits two presses.
    pub fn admit(&self, now: Instant, from_socket: bool, target: &str) -> Result<(), &'static str> {
        let down = self.down.lock().unwrap_or_else(|e| e.into_inner()).take();
        if from_socket {
            return Err(REFUSED);
        }
        match down {
            Some((at, on))
                if on == target && now.checked_duration_since(at).is_some_and(|d| d <= FRESH) =>
            {
                Ok(())
            }
            _ => Err(REFUSED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "give:codex";

    #[test]
    fn a_down_on_another_row_or_for_another_operation_admits_nothing() {
        let g = PressGate::new();
        let t = Instant::now();
        g.pointer_down(t, "give:claude");
        assert_eq!(g.admit(t, false, T), Err(REFUSED), "wrong row");
        g.pointer_down(t, "back:codex");
        assert_eq!(
            g.admit(t, false, T),
            Err(REFUSED),
            "Take back's down is not Give's"
        );
        g.pointer_down(t, T);
        assert_eq!(
            g.admit(t, false, "back:codex"),
            Err(REFUSED),
            "Give's down is not Take back's"
        );
        assert_eq!(
            g.admit(t, false, T),
            Err(REFUSED),
            "and a refusal spends the down"
        );
        g.pointer_down(t, T);
        assert_eq!(g.admit(t, false, T), Ok(()));
    }

    #[test]
    fn a_press_needs_a_pointer_down_just_before_it_and_spends_it() {
        let g = PressGate::new();
        let t = Instant::now();
        assert_eq!(
            g.admit(t, false, T),
            Err(REFUSED),
            "a bare callback with no pointer behind it"
        );
        g.pointer_down(t, T);
        assert_eq!(g.admit(t + Duration::from_millis(200), false, T), Ok(()));
        assert_eq!(
            g.admit(t + Duration::from_millis(300), false, T),
            Err(REFUSED),
            "one down, one press"
        );
    }

    #[test]
    fn a_stale_down_and_a_program_on_the_socket_are_refused() {
        let g = PressGate::new();
        let t = Instant::now();
        g.pointer_down(t, T);
        assert_eq!(
            g.admit(t + FRESH + Duration::from_millis(1), false, T),
            Err(REFUSED)
        );
        g.pointer_down(t, T);
        assert_eq!(
            g.admit(t, true, T),
            Err(REFUSED),
            "even with a fresh down, a socket caller is refused"
        );
        assert_eq!(
            g.admit(t, false, T),
            Err(REFUSED),
            "and that down was spent by the refusal"
        );
    }
}
