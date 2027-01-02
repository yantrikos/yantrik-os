//! How well one colour reads on another, by the WCAG's measure.

use crate::deck::Rgb;

/// A colour's light, 0 (black) to 1 (white).
pub fn light((r, g, b): Rgb) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// One channel as light, worked out once for each of its 256 values: a picture asks by the million.
fn linear(channel: u8) -> f64 {
    static TABLE: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|c| {
            let x = c as f64 / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        })
    })[usize::from(channel)]
}

/// The contrast of two colours, 1 to 21.
#[cfg(test)]
pub fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}
