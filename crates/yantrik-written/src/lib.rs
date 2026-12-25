//! A person's name as a picture of its letters (#1989): the cover the light of the install comes to rest in.
//!
//! The name is shaped by parley, the text engine Slint itself uses (fontique finds the fonts, swash draws them), never glyph
//! by glyph by hand: "प्रणव" written letter by letter has its letters unjoined, which is a wrong name. The design tokens'
//! own font (Inter) is asked for first and the system's fonts come after it, for the scripts it does not have. When any
//! letter has no glyph in any font there is no picture ([`None`]) and the screen shows the river and the line only.
//!
//! What is to be written and how big is decided by plain functions ([`words`], [`choose`]) that need no font.

mod shape;

pub use shape::Shaper;

/// The word nothing was typed for.
pub const FALLBACK: &str = "Yantrik";
/// At most this many characters of a name are looked at.
pub const MOST_CHARS: usize = 40;
/// The longest side of the word, as a part of the picture's width.
pub const WIDEST: f32 = 0.62;
/// Letters under this height (picture pixels) are not worth the light: the first word alone is tried.
pub const LEAST_HEIGHT: f32 = 60.0;
/// The biggest letters, as a part of the picture's height (300 on 800, the sketch's).
pub const BIGGEST: f32 = 0.375;
/// The cover is drawn this many times finer than the picture, so that the edge of a letter is a line.
pub const FINE: f32 = 2.0;

/// The picture of a word: one byte of cover to a pixel, as tight as the ink is.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
    /// How many pixels of the cover are as wide as the whole picture it will stand in.
    pub per_width: f32,
}

/// What is looked at of what was typed: trimmed, spaces made single, at most [`MOST_CHARS`] characters; nothing typed is
/// [`FALLBACK`].
pub fn clean(typed: &str) -> String {
    let one: String = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = one.chars().take(MOST_CHARS).collect();
    let cut = cut.trim().to_string();
    if cut.is_empty() {
        FALLBACK.to_string()
    } else {
        cut
    }
}

/// The words to try, in order: the whole name, then the first name alone (when there is one).
pub fn words(typed: &str) -> Vec<String> {
    let all = clean(typed);
    let first = all.split(' ').next().unwrap_or(&all).to_string();
    if first == all {
        vec![all]
    } else {
        vec![all, first]
    }
}

/// How the letters were measured: the ink's width and height in picture pixels at a size, or `None` when a glyph is missing.
pub type Measure<'a> = dyn FnMut(&str, f32) -> Option<(f32, f32)> + 'a;

/// The word and the size to draw it at, for a picture `w` by `h`: the biggest size up to [`BIGGEST`] of the height whose
/// ink is no wider than [`WIDEST`] of the width, smaller by a twentieth at a time. A name whose letters come down under
/// [`LEAST_HEIGHT`] gives way to the first name alone. `None` when a letter is missing (no light for a wrong name).
pub fn choose(typed: &str, w: f32, h: f32, measure: &mut Measure) -> Option<(String, f32)> {
    let tries = words(typed);
    let last = tries.len() - 1;
    for (k, word) in tries.iter().enumerate() {
        let mut size = h * BIGGEST;
        loop {
            let (ink_w, ink_h) = measure(word, size)?;
            if ink_w <= w * WIDEST {
                // Too small to read as light: the first name is tried, unless this is all there is.
                if ink_h >= LEAST_HEIGHT || k == last {
                    return Some((word.clone(), size));
                }
                break;
            }
            size *= 0.95;
            if size < 8.0 {
                return Some((word.clone(), size)).filter(|_| k == last);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
