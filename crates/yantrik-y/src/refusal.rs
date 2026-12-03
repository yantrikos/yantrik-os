//! Which line Super+Y's refusal gets, and when. Pure, so it is tested without a compositor.

use crate::drag::NOT_PHYSICAL_LINE;

/// What to do with a refusal the compositor sent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Say this line now.
    Say(&'static str),
    /// A drag or a landing is under way: log it, and say this line once the landing is over.
    After(&'static str),
    /// Nothing is said (a reason with no line of its own).
    Nothing,
}

/// The decision for one refusal. `virtual_keyboard` is whether the reason was a virtual keyboard
/// (the only one with a line); `busy` is whether a drag or a landing is alive.
pub(crate) fn decide(virtual_keyboard: bool, busy: bool) -> Refusal {
    match (virtual_keyboard, busy) {
        (false, _) => Refusal::Nothing,
        (true, false) => Refusal::Say(NOT_PHYSICAL_LINE),
        (true, true) => Refusal::After(NOT_PHYSICAL_LINE),
    }
}

/// The line said when a landing ends: the landing's own, else a refusal held back during it, unless
/// the Y landed on a window. That window's bubble is coming, and the line would read beside it.
pub(crate) fn after_landing(
    own: Option<&'static str>,
    held: Option<&'static str>,
    on_a_window: bool,
) -> Option<&'static str> {
    own.or(held.filter(|_| !on_a_window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_keyboard_is_told_at_once_when_nothing_else_is_going_on() {
        assert_eq!(decide(true, false), Refusal::Say(NOT_PHYSICAL_LINE));
    }

    #[test]
    fn a_refusal_during_a_drag_or_landing_waits_for_it() {
        assert_eq!(decide(true, true), Refusal::After(NOT_PHYSICAL_LINE));
    }

    #[test]
    fn any_other_reason_says_nothing() {
        assert_eq!(decide(false, false), Refusal::Nothing);
        assert_eq!(decide(false, true), Refusal::Nothing);
    }

    #[test]
    fn a_held_refusal_is_said_after_a_landing_but_not_beside_a_bubble() {
        assert_eq!(
            after_landing(None, Some(NOT_PHYSICAL_LINE), false),
            Some(NOT_PHYSICAL_LINE)
        );
        assert_eq!(after_landing(None, Some(NOT_PHYSICAL_LINE), true), None);
        assert_eq!(
            after_landing(Some("own"), Some(NOT_PHYSICAL_LINE), false),
            Some("own")
        );
        assert_eq!(after_landing(None, None, false), None);
    }
}
