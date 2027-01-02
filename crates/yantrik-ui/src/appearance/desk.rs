//! What lies between the wallpaper and what is written on it.
//!
//! The bar, the dock, cards and labels have plates in the look's own colours ([`plate`]). Words that
//! lie bare on the picture take their ink from the picture, white or dark, whichever it asks the
//! smaller tint for, and the tint is no more than these words need where they stand ([`Words`]).

use yantrik_app_runtime::theme::looks::{contrast, Look, Rgb};

/// A wallpaper in small, packed RGB.
#[derive(Clone, Copy)]
pub struct Small<'a> {
    pub pixels: &'a [u8],
    pub wide: usize,
}

/// Left, top, right and bottom, in parts of the picture.
type Place = (f64, f64, f64, f64);

/// The greeting, its line and what follows them.
const DESK: &[Place] = &[(0.04, 0.05, 0.6, 0.42)];
/// The timeline's line and its ticks.
const TIMELINE: &[Place] = &[(0.0, 0.52, 1.0, 0.62)];
/// The lock: what is in the corners, the clock down to the hours of its scale, the name.
const LOCK: &[Place] =
    &[(0.0, 0.0, 0.14, 0.08), (0.86, 0.0, 1.0, 0.08), (0.0, 0.84, 0.36, 1.0), (0.24, 0.08, 0.76, 0.42), (0.34, 0.6, 0.66, 0.67)];

/// A picture is looked at in squares this wide, about a letter's width on the screen.
const SQUARE: usize = 4;
const WHITE: Rgb = [255; 3];
const NEARLY_BLACK: Rgb = [0x14, 0x16, 0x1c];
const NEARLY_WHITE: Rgb = [0xf2, 0xf3, 0xf5];

/// Two tints this near in percent are as good as each other.
const NEAR: u32 = 10;

/// How bare words are drawn on a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Words {
    pub ink: Rgb,
    /// The ink's opposite, out of the look where the look has one.
    pub tint: Rgb,
    /// How much of it lies under the words, 0 to 1.
    pub veil: f32,
}

/// The bar's and the dock's ground, 0 to 1: as solid as the windows, and never less than their
/// words need over the worst picture.
pub fn plate(look: &Look, solid: i64) -> f32 {
    solid.max(look.least_solid()).min(100) as f32 / 100.0
}

/// The home screen's words. `None`: a picture nobody has looked at yet, so the worst.
pub fn words(look: &Look, picture: Option<Small>) -> Words {
    on(look, picture, DESK)
}

/// The lock's.
pub fn lock(look: &Look, picture: Option<Small>) -> Words {
    on(look, picture, LOCK)
}

/// The tint the timeline's line and ticks lie on. It is drawn along them and nowhere else.
pub fn timeline(words: &Words, picture: Option<Small>) -> f32 {
    picture.filter(Small::is_one).map_or(words.veil, |p| need(words.ink, words.tint, &p, TIMELINE) as f32 / 100.0)
}

fn on(look: &Look, picture: Option<Small>, places: &[Place]) -> Words {
    let kinds = inks(look);
    let asked = kinds.map(|(ink, tint)| match picture.filter(Small::is_one) {
        Some(p) => need(ink, tint, &p, places),
        // Any picture there can be: white ink over white, dark over black.
        None => least(ink, tint, if ink == WHITE { WHITE } else { [0; 3] }),
    });
    let i = if asked[0].abs_diff(asked[1]) <= NEAR {
        // About the same: the one the picture as a whole is read in, or a dark picture would be
        // painted light for the sake of a few points. The look's own kind where that is no answer.
        let suits = |i: usize| picture.filter(Small::is_one).map_or(0.0, |p| contrast(kinds[i].0, p.mean()));
        usize::from(suits(1) > suits(0))
    } else {
        usize::from(asked[1] < asked[0])
    };
    Words { ink: kinds[i].0, tint: kinds[i].1, veil: asked[i] as f32 / 100.0 }
}

/// White words and dark words with the tint each is read on, the look's own kind first.
fn inks(look: &Look) -> [(Rgb, Rgb); 2] {
    let far = |ink: Rgb, a: Rgb, b: Rgb, plain: Rgb| {
        let best = if contrast(ink, a) >= contrast(ink, b) { a } else { b };
        if contrast(ink, best) >= 12.0 {
            best
        } else {
            plain
        }
    };
    let dark_ink = if look.is_dark() { NEARLY_BLACK } else { look.text };
    let white = (WHITE, far(WHITE, look.window, look.text, NEARLY_BLACK));
    let dark = (dark_ink, far(dark_ink, look.window, look.text, NEARLY_WHITE));
    if look.is_dark() {
        [white, dark]
    } else {
        [dark, white]
    }
}

/// The least percent of `tint` under which `ink` is read over all of these places.
fn need(ink: Rgb, tint: Rgb, picture: &Small, places: &[Place]) -> u32 {
    picture.squares(places).into_iter().map(|behind| least(ink, tint, behind)).max().unwrap_or(0)
}

fn least(ink: Rgb, tint: Rgb, behind: Rgb) -> u32 {
    (0..100).find(|percent| contrast(ink, under(tint, behind, *percent)) >= 4.5).unwrap_or(100)
}

fn under(tint: Rgb, behind: Rgb, percent: u32) -> Rgb {
    std::array::from_fn(|i| ((u32::from(tint[i]) * percent + u32::from(behind[i]) * (100 - percent) + 50) / 100) as u8)
}

impl Small<'_> {
    fn is_one(&self) -> bool {
        self.wide > 0 && self.pixels.len() >= self.wide * 3
    }

    /// The mean colour of all of it.
    fn mean(&self) -> Rgb {
        let n = (self.pixels.len() / 3).max(1) as u64;
        std::array::from_fn(|i| (self.pixels.iter().skip(i).step_by(3).map(|v| u64::from(*v)).sum::<u64>() / n) as u8)
    }

    /// The mean colour of each square in these places.
    fn squares(&self, places: &[Place]) -> Vec<Rgb> {
        let (wide, high) = (self.wide, self.pixels.len() / 3 / self.wide);
        let at = |part: f64, of: usize| ((of as f64 * part) as usize).min(of - 1);
        let mut all = Vec::new();
        for &(left, top, right, bottom) in places {
            for y0 in (at(top, high)..=at(bottom, high)).step_by(SQUARE) {
                for x0 in (at(left, wide)..=at(right, wide)).step_by(SQUARE) {
                    let (mut sum, mut n) = ([0u32; 3], 0);
                    for y in y0..(y0 + SQUARE).min(high) {
                        for x in x0..(x0 + SQUARE).min(wide) {
                            let p = (y * wide + x) * 3;
                            for (s, v) in sum.iter_mut().zip(&self.pixels[p..p + 3]) {
                                *s += u32::from(*v);
                            }
                            n += 1;
                        }
                    }
                    all.push(sum.map(|s| ((s + n / 2) / n) as u8));
                }
            }
        }
        all
    }
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;
