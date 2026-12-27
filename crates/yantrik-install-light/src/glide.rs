//! The name glides (#2010): when the Installed screen's words come, the title and the picture go up (`arrange`), by about 30 px
//! at 1280 by 800. They did it in one step, with the swell; now they take the time the swell takes to come in, eased. With
//! Reduce motion a plain change, no glide. The screen animates its own properties with these numbers; this is what they are.

/// How long the glide takes, as the swell's first half does: seconds.
pub const SECONDS: f32 = 0.6;

/// The milliseconds the screen's animation takes: none with Reduce motion.
pub fn millis(reduce_motion: bool) -> i32 {
    if reduce_motion {
        0
    } else {
        (SECONDS * 1000.0).round() as i32
    }
}

/// Where a glide has got to, 0 to 1, `t` seconds after it began: eased in and out (the screen's `ease-in-out`, the bezier
/// (0.42, 0, 0.58, 1)).
pub fn eased(t: f32) -> f32 {
    if !t.is_finite() {
        return 1.0;
    }
    let x = (t / SECONDS).clamp(0.0, 1.0);
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    // The curve is (3(1-s)²s·0.42 + 3(1-s)s²·0.58 + s³, 3(1-s)s² + s³) in s: find the s at which it is at x, bisecting (x only grows).
    let at = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * 0.42 + 3.0 * (1.0 - s) * s * s * 0.58 + s * s * s;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let s = (lo + hi) / 2.0;
    (3.0 * (1.0 - s) * s * s + s * s * s).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
