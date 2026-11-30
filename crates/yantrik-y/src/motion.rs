//! The landing: where the Y goes after the drop, and how. Pure arithmetic, so it is a test.
//!
//! One decisive motion (design/y-anywhere-2026-11-22.md, "Colour and motion"): the Y flies from
//! where it was let go to where it lands in one 420 ms arc that overshoots its mark once and
//! settles; a small gold ripple follows when it is a window it lands on.

use std::time::Duration;

/// The arc.
pub const ARC: Duration = Duration::from_millis(420);
/// The gold ripple after the landing on a window.
pub const RIPPLE: Duration = Duration::from_millis(240);
/// How often the landing is redrawn.
pub const FRAME: Duration = Duration::from_millis(16);
/// The side of the landing surface: the Y's tile and room for the ripple.
pub const LAND: u32 = 96;

/// Where the Y is `t` of the way (0..=1) along the arc from `from` to `to`, in layout coordinates.
/// Eased out with one overshoot past `to`, and lifted off the straight line in the middle.
pub fn arc(from: (f32, f32), to: (f32, f32), t: f32) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let (c1, c3) = (1.701_58_f32, 2.701_58_f32);
    let u = t - 1.0;
    let eased = 1.0 + c3 * u * u * u + c1 * u * u;
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let lift = (dx.hypot(dy) * 0.2).min(80.0) * (std::f32::consts::PI * t).sin();
    (from.0 + dx * eased, from.1 + dy * eased - lift)
}

/// How far into the ripple `elapsed` is, 0..=1, or `None` before the Y has landed or after.
pub fn ripple(elapsed: Duration) -> Option<f32> {
    let after = elapsed.checked_sub(ARC)?;
    (after < RIPPLE).then(|| after.as_secs_f32() / RIPPLE.as_secs_f32())
}

/// Whether the landing is over.
pub fn finished(elapsed: Duration, with_ripple: bool) -> bool {
    elapsed >= if with_ripple { ARC + RIPPLE } else { ARC }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arc_starts_where_the_y_was_let_go_and_ends_on_its_mark() {
        let (a, b) = ((600.0, 400.0), (1200.0, 90.0));
        assert_eq!(arc(a, b, 0.0), a);
        let end = arc(a, b, 1.0);
        assert!((end.0 - b.0).abs() < 0.01 && (end.1 - b.1).abs() < 0.01);
    }

    #[test]
    fn it_overshoots_once_and_settles() {
        let (a, b) = ((0.0, 0.0), (500.0, 0.0));
        let xs: Vec<f32> = (0..=100).map(|i| arc(a, b, i as f32 / 100.0).0).collect();
        let peak = xs.iter().cloned().fold(f32::MIN, f32::max);
        assert!(peak > 500.0 && peak < 560.0, "one small overshoot: {peak}");
        // Up to the peak it only climbs, after it only comes back: one overshoot, not a wobble.
        let at = xs.iter().position(|x| *x == peak).unwrap();
        assert!(xs[..=at].windows(2).all(|w| w[1] >= w[0]));
        assert!(xs[at..].windows(2).all(|w| w[1] <= w[0] + 0.001));
    }

    #[test]
    fn the_ripple_follows_the_landing_and_the_whole_takes_about_two_thirds_of_a_second() {
        assert_eq!(ripple(Duration::from_millis(100)), None);
        assert_eq!(ripple(ARC), Some(0.0));
        assert!(ripple(ARC + Duration::from_millis(120)).unwrap() > 0.4);
        assert_eq!(ripple(ARC + RIPPLE), None);
        assert!(!finished(Duration::from_millis(419), false));
        assert!(finished(ARC, false));
        assert!(!finished(ARC, true) && finished(ARC + RIPPLE, true));
        assert_eq!(ARC, Duration::from_millis(420));
    }
}
