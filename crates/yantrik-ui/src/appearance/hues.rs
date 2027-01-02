//! Colours made from a hue: the two a wallpaper gives, and the rows one's own colour is picked
//! from. Each is pushed lighter or darker until the look's text and lettering can be read.

use yantrik_app_runtime::theme::looks::{Look, Rgb};

/// The hues offered for a colour of one's own.
pub const HUES: [(f64, &str); 8] = [
    (0.0, "Red"),
    (30.0, "Orange"),
    (55.0, "Yellow"),
    (130.0, "Green"),
    (175.0, "Turquoise"),
    (215.0, "Blue"),
    (265.0, "Violet"),
    (325.0, "Pink"),
];

const BINS: usize = 36;
/// Less colour than this in a pixel is grey.
const GREY: f64 = 0.10;
/// Two hues nearer than this are one to the eye.
const APART: f64 = 35.0;

pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn rgb_of(hue: f64, saturation: f64, lightness: f64) -> Rgb {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let h = hue.rem_euclid(360.0) / 60.0;
    let x = chroma * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u8 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let base = lightness - chroma / 2.0;
    [r, g, b].map(|c| ((c + base) * 255.0).round() as u8)
}

/// Hue in degrees and how much colour there is, 0 to 1.
fn hue_of(pixel: [u8; 3]) -> (f64, f64) {
    let [r, g, b] = pixel.map(|c| f64::from(c) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let chroma = most - least;
    if chroma == 0.0 {
        return (0.0, 0.0);
    }
    let sixth = if most == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if most == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    (sixth * 60.0, chroma)
}

fn apart(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// The strongest hue of a picture (packed RGB) and the strongest one clearly different from it.
/// None for a grey picture; the second is the first again where there is no other.
pub fn strongest(pixels: &[u8]) -> Option<(f64, f64)> {
    let mut weight = [0.0f64; BINS];
    let mut total = 0.0;
    for p in pixels.chunks_exact(3) {
        let (hue, chroma) = hue_of([p[0], p[1], p[2]]);
        if chroma >= GREY {
            weight[(hue / 360.0 * BINS as f64) as usize % BINS] += chroma;
            total += chroma;
        }
    }
    if total < pixels.len() as f64 / 3.0 * 0.01 {
        return None;
    }
    // A hue is a bin with its two neighbours: a colour that falls on an edge is not halved.
    let mut peaks: Vec<(f64, f64)> = (0..BINS)
        .map(|i| {
            let sides = [weight[(i + BINS - 1) % BINS], weight[i], weight[(i + 1) % BINS]];
            let sum: f64 = sides.iter().sum();
            let lean = if sum > 0.0 { (sides[2] - sides[0]) / sum } else { 0.0 };
            ((i as f64 + 0.5 + lean) * 360.0 / BINS as f64, sum)
        })
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let first = peaks[0];
    let second = peaks.iter().find(|p| apart(p.0, first.0) >= APART && p.1 >= first.1 * 0.01).unwrap_or(&first);
    Some((first.0, second.0))
}

/// A window colour of this hue: deep in the dark, pale in the light.
pub fn window_of(hue: f64, dark: bool) -> Rgb {
    if dark {
        rgb_of(hue, 0.45, 0.17)
    } else {
        rgb_of(hue, 0.35, 0.93)
    }
}

/// An accent of this hue that can be read as lettering on every surface of a window of `window`.
pub fn accent_of(hue: f64, window: &str, dark: bool) -> Rgb {
    let look = Look::resolve("", dark, window, "");
    (0..=30)
        .map(|step| {
            let light = if look.is_dark() { 0.70 + f64::from(step) * 0.01 } else { 0.36 - f64::from(step) * 0.01 };
            rgb_of(hue, 0.85, light.clamp(0.0, 1.0))
        })
        .find(|accent| look.readable(*accent))
        .unwrap_or(look.text)
}

/// The window colour and the accent of a wallpaper, for a light or a dark desktop.
pub fn from_wallpaper(pixels: &[u8], dark: bool) -> (Rgb, Rgb) {
    match strongest(pixels) {
        Some((most, other)) => {
            let window = window_of(most, dark);
            (window, accent_of(other, &hex(window), dark))
        }
        // A picture without colour asks for the looks without colour.
        None => {
            let plain = Look::resolve(if dark { "graphite" } else { "silver" }, dark, "", "");
            (plain.window, plain.accent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_app_runtime::theme::looks::contrast;

    fn picture(parts: &[(Rgb, usize)]) -> Vec<u8> {
        parts.iter().flat_map(|(c, n)| std::iter::repeat_n(*c, *n).flatten()).collect()
    }

    fn checked(pixels: &[u8], what: &str) {
        for dark in [true, false] {
            let (window, accent) = from_wallpaper(pixels, dark);
            let look = Look::resolve("dusk", dark, &hex(window), &hex(accent));
            assert_eq!(look.is_dark(), dark, "{what}");
            assert!(look.readable(look.text) && look.readable(look.second_text) && look.readable(accent), "{what} {dark}: {look:?}");
            assert!(contrast(look.accent, look.on_accent) >= 4.5, "{what} {dark}");
            assert!(look.least_solid() <= 95, "{what} {dark}: {}", look.least_solid());
        }
    }

    #[test]
    fn the_most_of_a_picture_tints_the_window_and_the_other_hue_is_the_accent() {
        let sea = [20, 60, 140];
        let sun = [240, 150, 60];
        let pixels = picture(&[(sea, 900), (sun, 60), ([120, 120, 120], 400)]);
        let (first, second) = strongest(&pixels).unwrap();
        assert!(apart(first, 220.0) < 10.0, "{first}");
        assert!(apart(second, 30.0) < 10.0, "{second}");
        checked(&pixels, "sea and sun");
    }

    #[test]
    fn one_hue_and_no_hue_give_something_that_can_be_read() {
        checked(&picture(&[([30, 120, 40], 500)]), "green");
        let grey = picture(&[([90, 90, 92], 500)]);
        assert_eq!(strongest(&grey), None);
        checked(&grey, "grey");
    }

    #[test]
    fn every_wallpaper_that_ships_gives_a_look_within_the_rules() {
        for id in crate::wire::settings::WALLPAPER_PRESETS {
            let (pixels, _, _) = crate::lock_wallpaper::small(id).unwrap();
            checked(&pixels, id);
        }
    }

    #[test]
    fn every_hue_offered_can_be_read_in_the_light_and_in_the_dark() {
        for (hue, name) in HUES {
            for dark in [true, false] {
                let window = hex(window_of(hue, dark));
                let look = Look::resolve("dusk", dark, &window, "");
                assert_eq!(look.is_dark(), dark, "{name}");
                assert!(look.readable(look.second_text), "{name} {dark}");
                for own in ["", window.as_str()] {
                    let accent = accent_of(hue, own, dark);
                    assert!(Look::resolve("", dark, own, "").readable(accent), "{name} {dark} on {own:?}");
                }
            }
        }
    }
}
