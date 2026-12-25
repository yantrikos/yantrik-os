//! What the voice key's two events mean (#1952): a pure function over the key going down, coming up, the
//! short wait after the down, and the loss of the hold. Nothing here touches the UI or a clock, so every
//! sequence is a test below. Times are labwc's `monotonic_ms` (low 32 bits), so a hold is measured by the
//! compositor's clock, not by when a message reached this thread.
//!
//! Without a way to hear the key, the press starts listening at the release (`Voice` of version 2). With one,
//! a press that is let go within [`TAP_MS`] starts at the release as before, and a hold starts at the key
//! going down (after [`TAP_MS`], when it is known not to be a tap) and ends at the release.

/// A key let go within this long is a press ("press, then talk"); held longer, it is held.
pub const TAP_MS: u32 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Idle,
    /// `since` is the compositor time of the down; `listening` whether the wait ran out and listening began.
    Down { since: u32, listening: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Down { at: u32 },
    /// Always reaches this function, however late: an up that was stale still ends a hold.
    Up { at: u32 },
    /// The wait after the down of `since` ran out with the key still down as far as this thread knows.
    Waited { since: u32 },
    /// The hold cannot go on (the session locked, privacy came on): nothing more of it counts.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Wait [`TAP_MS`], then say `Waited` for this down.
    Wait,
    Start,
    End,
    /// The up showed a hold of [`TAP_MS`] or more before the wait said so: start, then end.
    StartThenEnd,
}

pub fn step(hold: Hold, input: Input) -> (Hold, Do) {
    match (hold, input) {
        (Hold::Idle, Input::Down { at }) => (Hold::Down { since: at, listening: false }, Do::Wait),
        // Never two downs without an up between: a second one changes nothing.
        (Hold::Down { .. }, Input::Down { .. }) => (hold, Do::Nothing),
        (Hold::Down { since, listening: false }, Input::Waited { since: waited }) if waited == since => {
            (Hold::Down { since, listening: true }, Do::Start)
        }
        (Hold::Down { since, listening: false }, Input::Up { at }) => {
            if at.wrapping_sub(since) < TAP_MS {
                (Hold::Idle, Do::Start)
            } else {
                (Hold::Idle, Do::StartThenEnd)
            }
        }
        (Hold::Down { since, listening: true }, Input::Up { at }) => {
            if at.wrapping_sub(since) >= TAP_MS {
                (Hold::Idle, Do::End)
            } else {
                // The wait ran out a little before the compositor's clock did: a press, which listens until it hears quiet.
                (Hold::Idle, Do::Nothing)
            }
        }
        (Hold::Down { listening, .. }, Input::Lost) => (Hold::Idle, if listening { Do::End } else { Do::Nothing }),
        (Hold::Idle, _) => (Hold::Idle, Do::Nothing),
        (Hold::Down { .. }, Input::Waited { .. }) => (hold, Do::Nothing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(inputs: &[Input]) -> (Hold, Vec<Do>) {
        let mut hold = Hold::Idle;
        let mut done = Vec::new();
        for input in inputs {
            let (next, act) = step(hold, *input);
            hold = next;
            done.push(act);
        }
        (hold, done)
    }

    #[test]
    fn a_tap_starts_at_the_up() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, Input::Up { at: 1200 }]);
        assert_eq!(done, [Do::Wait, Do::Start]);
        assert_eq!(hold, Hold::Idle);
        // The edge: 299 ms is a tap, 300 ms is a hold.
        assert_eq!(run(&[Input::Down { at: 0 }, Input::Up { at: 299 }]).1[1], Do::Start);
        assert_eq!(run(&[Input::Down { at: 0 }, Input::Up { at: 300 }]).1[1], Do::StartThenEnd);
    }

    #[test]
    fn a_hold_starts_at_the_down_and_ends_at_the_up() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, Input::Waited { since: 1000 }, Input::Up { at: 3000 }]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::End]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn an_up_that_comes_before_the_wait_reports_still_ends_a_long_hold() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, Input::Up { at: 1400 }, Input::Waited { since: 1000 }]);
        assert_eq!(done, [Do::Wait, Do::StartThenEnd, Do::Nothing]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn a_wait_that_ran_a_little_early_does_not_make_a_tap_a_hold() {
        let (_, done) = run(&[Input::Down { at: 0 }, Input::Waited { since: 0 }, Input::Up { at: 290 }]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Nothing]);
    }

    #[test]
    fn two_downs_never_start_twice() {
        let (hold, done) = run(&[Input::Down { at: 0 }, Input::Down { at: 50 }, Input::Waited { since: 0 }]);
        assert_eq!(done, [Do::Wait, Do::Nothing, Do::Start]);
        assert_eq!(hold, Hold::Down { since: 0, listening: true });
        let (_, done) = run(&[Input::Down { at: 0 }, Input::Waited { since: 0 }, Input::Waited { since: 0 }]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Nothing]);
    }

    #[test]
    fn a_wait_of_an_earlier_hold_does_nothing_to_a_later_one() {
        let (hold, done) = run(&[
            Input::Down { at: 0 },
            Input::Up { at: 100 },
            Input::Down { at: 5000 },
            Input::Waited { since: 0 },
        ]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Wait, Do::Nothing]);
        assert_eq!(hold, Hold::Down { since: 5000, listening: false });
    }

    #[test]
    fn an_up_with_no_down_is_nothing() {
        assert_eq!(run(&[Input::Up { at: 10 }]), (Hold::Idle, vec![Do::Nothing]));
        assert_eq!(run(&[Input::Waited { since: 10 }]), (Hold::Idle, vec![Do::Nothing]));
        // A stale down was dropped before it got here, so its up finds nothing to end.
        assert_eq!(run(&[Input::Up { at: 9000 }, Input::Up { at: 9001 }]).1, [Do::Nothing, Do::Nothing]);
    }

    #[test]
    fn a_lost_hold_ends_only_what_began() {
        assert_eq!(run(&[Input::Down { at: 0 }, Input::Lost]), (Hold::Idle, vec![Do::Wait, Do::Nothing]));
        let (hold, done) = run(&[Input::Down { at: 0 }, Input::Waited { since: 0 }, Input::Lost, Input::Up { at: 4000 }]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::End, Do::Nothing]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn the_clock_may_wrap() {
        let near = u32::MAX - 100;
        assert_eq!(run(&[Input::Down { at: near }, Input::Up { at: 50 }]).1[1], Do::Start);
        assert_eq!(run(&[Input::Down { at: near }, Input::Up { at: 500 }]).1[1], Do::StartThenEnd);
    }
}
