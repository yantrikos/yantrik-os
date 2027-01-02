//! How much of the look lies between the wallpaper and what is written on it: the plates of the bar
//! and the dock, and the tint under the desk's words. No more than these words need over this
//! picture, so a picture that is dark already stays as it is.

use yantrik_app_runtime::theme::looks::{contrast, Look, Rgb};

/// A wallpaper in small, packed RGB.
pub struct Small<'a> {
    pub pixels: &'a [u8],
    pub wide: usize,
}

/// A picture is looked at in squares this wide, about a letter's width on the screen.
const SQUARE: usize = 4;
/// Where words lie bare on the picture, in parts of its width and height from the top left: the
/// greeting, its line and what follows them. Labels, hours and cards have plates of their own.
const WORDS: (f64, f64) = (0.76, 0.62);
const WHOLE: (f64, f64) = (1.0, 1.0);
/// A light desktop's picture is washed this far at the least, whatever is on it.
const LIGHT: u32 = 69;

/// The bar's and the dock's ground, 0 to 1: as solid as the windows, and never less than their
/// words need over the worst picture.
pub fn plate(look: &Look, solid: i64) -> f32 {
    solid.max(look.least_solid()).min(100) as f32 / 100.0
}

/// The tint under the desk's words, which are all in the text's ink, 0 to 1. `None`: a picture nobody has looked at yet, so the worst.
pub fn veil(look: &Look, picture: Option<Small>) -> f32 {
    let Some(picture) = picture.filter(|p| p.wide > 0 && p.pixels.len() >= p.wide * 3) else {
        return lock_veil(look);
    };
    let dark = look.is_dark();
    let mut percent = if dark { 0 } else { LIGHT };
    for behind in squares(&picture, if dark { WORDS } else { WHOLE }) {
        while percent < 100 && !reads(look, &[look.text], behind, percent) {
            percent += 1;
        }
    }
    percent as f32 / 100.0
}

/// The tint over the lock's picture, 0 to 1: its words, which are never in the accent, are read on
/// any picture. The lock draws a blurred one of its own, so none is measured.
pub fn lock_veil(look: &Look) -> f32 {
    let behind = if look.is_dark() { [255; 3] } else { [0; 3] };
    let least = (0..100).find(|percent| reads(look, &[look.text, look.second_text], behind, *percent));
    least.unwrap_or(100) as f32 / 100.0
}

/// Whether all of `inks` are read on `behind` under `percent` of the window's colour.
fn reads(look: &Look, inks: &[Rgb], behind: Rgb, percent: u32) -> bool {
    let ground = std::array::from_fn(|i| {
        ((u32::from(look.window[i]) * percent + u32::from(behind[i]) * (100 - percent) + 50) / 100) as u8
    });
    inks.iter().all(|ink| contrast(*ink, ground) >= 4.5)
}

/// The mean colour of each square in this much of the picture.
fn squares(picture: &Small, (across, down): (f64, f64)) -> Vec<Rgb> {
    let (wide, high) = (picture.wide, picture.pixels.len() / 3 / picture.wide);
    let to = ((wide as f64 * across) as usize).max(1);
    let bottom = ((high as f64 * down) as usize).max(1);
    let mut all = Vec::new();
    for top in (0..bottom).step_by(SQUARE) {
        for left in (0..to).step_by(SQUARE) {
            let (mut sum, mut n) = ([0u32; 3], 0);
            for y in top..(top + SQUARE).min(high) {
                for x in left..(left + SQUARE).min(wide) {
                    let at = (y * wide + x) * 3;
                    for (s, p) in sum.iter_mut().zip(&picture.pixels[at..at + 3]) {
                        *s += u32::from(*p);
                    }
                    n += 1;
                }
            }
            all.push(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_app_runtime::theme::looks;

    const SHIPPED: [&str; 8] = ["lake", "first-light", "nightfall", "serenity", "aurora", "sunset", "ocean", "nebula"];

    fn worst(dark: bool) -> Rgb {
        if dark {
            [255; 3]
        } else {
            [0; 3]
        }
    }

    /// Every look over every picture that ships, and over one nobody looked at.
    #[test]
    fn what_the_desk_says_can_be_read_over_every_wallpaper_in_every_look() {
        for theme in looks::all() {
            let look = Look::resolve(&theme.id, theme.dark, "", "");
            let part = if theme.dark { WORDS } else { WHOLE };
            for name in SHIPPED {
                let (pixels, wide, _) = crate::lock_wallpaper::small(name).unwrap();
                let small = || Small { pixels: &pixels, wide };
                let percent = (veil(&look, Some(small())) * 100.0).round() as u32;
                for behind in squares(&small(), part) {
                    assert!(reads(&look, &[look.text], behind, percent), "{} over {name} at {percent}", theme.id);
                }
                if theme.dark && percent > 0 {
                    assert!(squares(&small(), part).iter().any(|b| !reads(&look, &[look.text], *b, percent - 1)), "{} over {name}: more than it needs", theme.id);
                }
            }
            let percent = (veil(&look, None) * 100.0).round() as u32;
            assert!(reads(&look, &[look.text], worst(theme.dark), percent), "{} unseen", theme.id);
        }
    }

    #[test]
    fn a_dark_picture_stays_as_it_is_and_a_white_one_does_not() {
        let look = Look::resolve("dusk", true, "", "");
        let flat = |c: u8| vec![c; 48 * 30 * 3];
        assert_eq!(veil(&look, Some(Small { pixels: &flat(0), wide: 48 })), 0.0);
        assert!(veil(&look, Some(Small { pixels: &flat(255), wide: 48 })) > 0.5);
        assert!(veil(&look, Some(Small { pixels: &[], wide: 0 })) > 0.5, "no picture is the worst picture");
    }

    #[test]
    fn a_plate_follows_the_windows_and_never_lets_its_words_go() {
        for theme in looks::all() {
            let look = Look::resolve(&theme.id, theme.dark, "", "");
            assert_eq!(plate(&look, 100), 1.0);
            let lock = (lock_veil(&look) * 100.0).round() as u32;
            assert!(reads(&look, &[look.text, look.second_text], worst(theme.dark), lock), "{} locked", theme.id);
            let least = (plate(&look, 1) * 100.0).round() as u32;
            assert!(reads(&look, &[look.text, look.second_text, look.accent_ink], worst(theme.dark), least), "{}", theme.id);
        }
    }
}
