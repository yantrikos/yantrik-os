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
    /// Always reaches this function, however late: an up that was stale still ends a hold. It starts nothing
    /// unless `may_start`: a microphone that opens seconds after the key was let go hears what nobody meant.
    Up { at: u32, may_start: bool },
    /// The wait after the down of `since` ran out with the key still down as far as this thread knows.
    /// Without `may_start` it ran out far too late (this thread stood still) and the hold is over.
    Waited { since: u32, may_start: bool },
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
        (Hold::Down { since, listening: false }, Input::Waited { since: waited, may_start }) if waited == since => {
            if may_start {
                (Hold::Down { since, listening: true }, Do::Start)
            } else {
                (Hold::Idle, Do::Nothing)
            }
        }
        (Hold::Down { listening: false, .. }, Input::Up { may_start: false, .. }) => (Hold::Idle, Do::Nothing),
        (Hold::Down { since, listening: false }, Input::Up { at, .. }) => {
            if at.wrapping_sub(since) < TAP_MS {
                (Hold::Idle, Do::Start)
            } else {
                (Hold::Idle, Do::StartThenEnd)
            }
        }
        (Hold::Down { since, listening: true }, Input::Up { at, .. }) => {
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

    fn up(at: u32) -> Input {
        Input::Up { at, may_start: true }
    }

    fn waited(since: u32) -> Input {
        Input::Waited { since, may_start: true }
    }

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
        let (hold, done) = run(&[Input::Down { at: 1000 }, up(1200)]);
        assert_eq!(done, [Do::Wait, Do::Start]);
        assert_eq!(hold, Hold::Idle);
        // The edge: 299 ms is a tap, 300 ms is a hold.
        assert_eq!(run(&[Input::Down { at: 0 }, up(299)]).1[1], Do::Start);
        assert_eq!(run(&[Input::Down { at: 0 }, up(300)]).1[1], Do::StartThenEnd);
    }

    #[test]
    fn a_hold_starts_at_the_down_and_ends_at_the_up() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, waited(1000), up(3000)]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::End]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn an_up_that_comes_before_the_wait_reports_still_ends_a_long_hold() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, up(1400), waited(1000)]);
        assert_eq!(done, [Do::Wait, Do::StartThenEnd, Do::Nothing]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn a_wait_that_ran_a_little_early_does_not_make_a_tap_a_hold() {
        let (_, done) = run(&[Input::Down { at: 0 }, waited(0), up(290)]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Nothing]);
    }

    #[test]
    fn two_downs_never_start_twice() {
        let (hold, done) = run(&[Input::Down { at: 0 }, Input::Down { at: 50 }, waited(0)]);
        assert_eq!(done, [Do::Wait, Do::Nothing, Do::Start]);
        assert_eq!(hold, Hold::Down { since: 0, listening: true });
        let (_, done) = run(&[Input::Down { at: 0 }, waited(0), waited(0)]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Nothing]);
    }

    #[test]
    fn a_wait_of_an_earlier_hold_does_nothing_to_a_later_one() {
        let (hold, done) = run(&[
            Input::Down { at: 0 },
            up(100),
            Input::Down { at: 5000 },
            waited(0),
        ]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::Wait, Do::Nothing]);
        assert_eq!(hold, Hold::Down { since: 5000, listening: false });
    }

    #[test]
    fn an_up_with_no_down_is_nothing() {
        assert_eq!(run(&[up(10)]), (Hold::Idle, vec![Do::Nothing]));
        assert_eq!(run(&[waited(10)]), (Hold::Idle, vec![Do::Nothing]));
        // A stale down was dropped before it got here, so its up finds nothing to end.
        assert_eq!(run(&[up(9000), up(9001)]).1, [Do::Nothing, Do::Nothing]);
    }

    #[test]
    fn a_lost_hold_ends_only_what_began() {
        assert_eq!(run(&[Input::Down { at: 0 }, Input::Lost]), (Hold::Idle, vec![Do::Wait, Do::Nothing]));
        let (hold, done) = run(&[Input::Down { at: 0 }, waited(0), Input::Lost, up(4000)]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::End, Do::Nothing]);
        assert_eq!(hold, Hold::Idle);
    }

    /// The UI thread stood still after the down: neither the late up nor the late wait opens the microphone.
    #[test]
    fn nothing_starts_late() {
        let late_up = |at| Input::Up { at, may_start: false };
        let late_wait = Input::Waited { since: 0, may_start: false };
        for at in [150, 2000] {
            assert_eq!(run(&[Input::Down { at: 0 }, late_up(at)]), (Hold::Idle, vec![Do::Wait, Do::Nothing]));
        }
        assert_eq!(run(&[Input::Down { at: 0 }, late_wait, up(5000)]), (Hold::Idle, vec![Do::Wait, Do::Nothing, Do::Nothing]));
    }

    #[test]
    fn a_late_up_still_ends_what_began() {
        let (hold, done) = run(&[Input::Down { at: 0 }, waited(0), Input::Up { at: 3000, may_start: false }]);
        assert_eq!(done, [Do::Wait, Do::Start, Do::End]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn the_clock_may_wrap() {
        let near = u32::MAX - 100;
        assert_eq!(run(&[Input::Down { at: near }, up(50)]).1[1], Do::Start);
        assert_eq!(run(&[Input::Down { at: near }, up(500)]).1[1], Do::StartThenEnd);
    }
}
