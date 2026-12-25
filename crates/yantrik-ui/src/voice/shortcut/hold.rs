//! What the voice key's two events mean (#1952): a pure function over the key going down, coming up, the
//! short wait after the down, and the loss of the hold. Nothing here touches the UI or a clock, so every
//! sequence is a test below. Times are labwc's `monotonic_ms` (low 32 bits), so a hold is measured by the
//! compositor's clock, not by when a message reached this thread.
//!
//! Without a way to hear the key, the press starts listening at the release (`Voice` of version 2). With one,
//! a press that is let go within [`TAP_MS`] starts at the release as before, and a hold starts at the key
//! going down (after [`TAP_MS`], when it is known not to be a tap) and ends at the release.

/// A key still down after this long opens the microphone; one let go before opens it at the release.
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
    /// The hold that went down at `since` cannot go on (the session locked, privacy came on, or another listening
    /// began): nothing more of it counts.
    Lost { since: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Wait [`TAP_MS`], then say `Waited` for this down.
    Wait,
    /// Listen: `held`, until the key comes up; else until quiet.
    Start { held: bool },
    /// The key came up after a listening began with it down. Under `heard::SHORT_PRESS_MS` it was a slow press, "press,
    /// then talk", and `heard::step` lets the listening go on until quiet.
    End { held_ms: u32 },
}

pub fn step(hold: Hold, input: Input) -> (Hold, Do) {
    match (hold, input) {
        (Hold::Idle, Input::Down { at }) => (Hold::Down { since: at, listening: false }, Do::Wait),
        // Never two downs without an up between: a second one changes nothing.
        (Hold::Down { .. }, Input::Down { .. }) => (hold, Do::Nothing),
        (Hold::Down { since, listening: false }, Input::Waited { since: waited, may_start }) if waited == since => {
            if may_start {
                (Hold::Down { since, listening: true }, Do::Start { held: true })
            } else {
                (Hold::Idle, Do::Nothing)
            }
        }
        (Hold::Down { listening: false, .. }, Input::Up { may_start: false, .. }) => (Hold::Idle, Do::Nothing),
        // A tap; or a hold whose up came before its wait did. It is over, so there is no key to wait for: until quiet.
        (Hold::Down { listening: false, .. }, Input::Up { .. }) => (Hold::Idle, Do::Start { held: false }),
        (Hold::Down { since, listening: true }, Input::Up { at, .. }) => (Hold::Idle, Do::End { held_ms: at.wrapping_sub(since) }),
        // Another down's loss says nothing of this one. A listening that began ends through its own ticket.
        (Hold::Down { since, .. }, Input::Lost { since: lost }) if lost == since => (Hold::Idle, Do::Nothing),
        (Hold::Idle, _) => (Hold::Idle, Do::Nothing),
        (Hold::Down { .. }, Input::Waited { .. } | Input::Lost { .. }) => (hold, Do::Nothing),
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

    const TAP: Do = Do::Start { held: false };
    const HELD: Do = Do::Start { held: true };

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
        assert_eq!(done, [Do::Wait, TAP]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn a_hold_starts_at_the_down_and_ends_at_the_up() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, waited(1000), up(3000)]);
        assert_eq!(done, [Do::Wait, HELD, Do::End { held_ms: 2000 }]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn an_up_that_comes_before_the_wait_leaves_no_key_to_wait_for() {
        let (hold, done) = run(&[Input::Down { at: 1000 }, up(1400), waited(1000)]);
        assert_eq!(done, [Do::Wait, TAP, Do::Nothing]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn a_wait_that_ran_a_little_early_does_not_make_a_tap_a_hold() {
        let (_, done) = run(&[Input::Down { at: 0 }, waited(0), up(290)]);
        assert_eq!(done, [Do::Wait, HELD, Do::End { held_ms: 290 }]);
        // Under the length `heard` calls a hold, so the listening goes on until quiet.
        use yantrik_say::heard::{step as listen, Key, Listen};
        assert_eq!(listen(Listen::Held, Key::Up { held_ms: 290 }, false), (Listen::UntilQuiet, None));
        // The microphone opens before it is known whether this is a sentence or a slow press.
        assert!(TAP_MS < yantrik_say::heard::SHORT_PRESS_MS);
    }

    #[test]
    fn two_downs_never_start_twice() {
        let (hold, done) = run(&[Input::Down { at: 0 }, Input::Down { at: 50 }, waited(0)]);
        assert_eq!(done, [Do::Wait, Do::Nothing, HELD]);
        assert_eq!(hold, Hold::Down { since: 0, listening: true });
        let (_, done) = run(&[Input::Down { at: 0 }, waited(0), waited(0)]);
        assert_eq!(done, [Do::Wait, HELD, Do::Nothing]);
    }

    #[test]
    fn a_wait_of_an_earlier_hold_does_nothing_to_a_later_one() {
        let (hold, done) = run(&[
            Input::Down { at: 0 },
            up(100),
            Input::Down { at: 5000 },
            waited(0),
        ]);
        assert_eq!(done, [Do::Wait, TAP, Do::Wait, Do::Nothing]);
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
    fn a_lost_hold_starts_nothing_and_leaves_a_later_one_alone() {
        assert_eq!(run(&[Input::Down { at: 0 }, Input::Lost { since: 0 }, up(4000)]).1, [Do::Wait, Do::Nothing, Do::Nothing]);
        // Two quick taps: the first one's wait reports its loss while the second is down.
        let (hold, done) = run(&[Input::Down { at: 0 }, up(100), Input::Down { at: 200 }, Input::Lost { since: 0 }, waited(200), up(900)]);
        assert_eq!(done, [Do::Wait, TAP, Do::Wait, Do::Nothing, HELD, Do::End { held_ms: 700 }]);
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
        assert_eq!(done, [Do::Wait, HELD, Do::End { held_ms: 3000 }]);
        assert_eq!(hold, Hold::Idle);
    }

    #[test]
    fn the_clock_may_wrap() {
        let near = u32::MAX - 100;
        assert_eq!(run(&[Input::Down { at: near }, up(50)]).1[1], TAP);
        assert_eq!(run(&[Input::Down { at: near }, waited(near), up(500)]).1[2], Do::End { held_ms: 601 });
    }
}
