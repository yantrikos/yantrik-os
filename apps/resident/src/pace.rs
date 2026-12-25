//! How fast the picture moves: a pure rule of (is the person travelling, seconds since the last touch). The timer follows
//! it, and nothing runs when it says still.

/// How often a picture is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// 24 pictures a second: only while the person travels or a knot comes closer.
    Moving,
    /// 10 a second: the river drifting by itself.
    Drifting,
    /// One picture, and then nothing: after a minute without a touch, covered, with no pipe, or with Reduce motion.
    Still,
}

/// Seconds without a touch after which the picture is still.
pub const STILL_AFTER: f32 = 60.0;
/// The person is still "travelling" this long after the last step, so the picture does not stutter between steps.
pub const TRAVEL_HOLD: f32 = 1.0;

impl Pace {
    pub fn period_ms(self) -> Option<u64> {
        match self {
            Pace::Moving => Some(1000 / 24),
            Pace::Drifting => Some(100),
            Pace::Still => None,
        }
    }
}

/// The rule. `moving`: the person is travelling, or a knot is coming closer. `idle`: seconds since the last touch.
pub fn pace_for(moving: bool, idle: f32) -> Pace {
    if idle >= STILL_AFTER {
        Pace::Still
    } else if moving {
        Pace::Moving
    } else {
        Pace::Drifting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_four_a_second_only_while_travelling_ten_while_it_drifts_none_after_a_minute() {
        assert_eq!(pace_for(true, 0.0), Pace::Moving);
        assert_eq!(pace_for(true, 59.9), Pace::Moving);
        assert_eq!(pace_for(false, 0.0), Pace::Drifting);
        assert_eq!(pace_for(false, 59.9), Pace::Drifting);
        assert_eq!(pace_for(false, 60.0), Pace::Still);
        assert_eq!(pace_for(true, 60.0), Pace::Still, "a minute without a touch ends everything");
        assert_eq!(Pace::Moving.period_ms(), Some(41));
        assert_eq!(Pace::Drifting.period_ms(), Some(100));
        assert_eq!(Pace::Still.period_ms(), None, "no timer at all");
    }

    #[test]
    fn the_rule_is_pure_and_total() {
        for idle in [0.0, 1.0, 59.99, 60.0, 1e9] {
            for moving in [false, true] {
                assert_eq!(pace_for(moving, idle), pace_for(moving, idle));
            }
        }
    }
}
