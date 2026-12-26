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
/// The ink is no taller than this part of the picture's height: height is limited like width.
pub const TALLEST: f32 = 0.5;
pub const FINE: f32 = 2.0;

/// The stroke of a letter, as a part of the height of a capital: the lightest face the design tokens have is Inter Regular,
/// which is too heavy to be a line of light, so the cover is thinned to this (the sketch's letters are about as thin).
pub const STROKE: f32 = 0.07;
/// How high a capital is, as a part of the size of the letters (Inter's, near enough for the others).
pub const CAPITAL: f32 = 0.73;

/// The picture of a word: one byte of cover to a pixel, as tight as the ink is.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
    /// How many pixels of the cover are as wide as the whole picture it will stand in.
    pub per_width: f32,
    /// Written from right to left (Hebrew, Arabic): the writing begins at the right.
    pub rtl: bool,
}

/// `data` (`w` by `h`, one byte a pixel) with `radius` pixels taken from every edge: a stroke is `2 x radius` thinner, the
/// ends of strokes stay round, and nothing is ever added. The new edge is soft over a pixel.
pub fn thin(data: &[u8], w: usize, h: usize, radius: f32) -> Vec<u8> {
    if radius <= 0.0 || data.len() != w * h {
        return data.to_vec();
    }
    let d = depth(data, w, h);
    data.iter().zip(&d).map(|(&b, &d)| b.min((255.0 * (d - radius).clamp(0.0, 1.0)) as u8)).collect()
}

/// How far each pixel is from the nearest pixel that is not ink (under half): 0 outside, 1 on the edge, half a stroke in the
/// middle of one. Exact (Felzenszwalb and Huttenlocher), a pass along the rows and one along the columns.
pub fn depth(data: &[u8], w: usize, h: usize) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut sq: Vec<f32> = data.iter().map(|&b| if b < 128 { 0.0 } else { FAR }).collect();
    let pass = |line: &mut Vec<f32>| {
        let n = line.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0f32; n + 1]);
        let (mut k, f) = (0usize, line.clone());
        z[0] = f32::MIN;
        z[1] = f32::MAX;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
                if s <= z[k] && k > 0 {
                    k -= 1;
                } else {
                    if s > z[k] {
                        k += 1;
                        v[k] = q;
                        z[k] = s;
                        z[k + 1] = f32::MAX;
                    } else {
                        v[k] = q;
                        z[k] = f32::MIN;
                        z[k + 1] = f32::MAX;
                    }
                    break;
                }
            }
        }
        k = 0;
        for q in 0..n {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let dq = q as f32 - v[k] as f32;
            line[q] = dq * dq + f[v[k]];
        }
    };
    let mut col = vec![0f32; h];
    for x in 0..w {
        for y in 0..h {
            col[y] = sq[y * w + x];
        }
        pass(&mut col);
        for y in 0..h {
            sq[y * w + x] = col[y];
        }
    }
    let mut row = vec![0f32; w];
    for y in 0..h {
        row.copy_from_slice(&sq[y * w..(y + 1) * w]);
        pass(&mut row);
        sq[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    sq.iter().map(|&s| if s >= FAR { (w + h) as f32 } else { s.sqrt() }).collect()
}

/// The half of a stroke that is typical for these letters: the median depth along the ridges of the ink.
fn half_stroke(data: &[u8], w: usize, h: usize) -> f32 {
    let d = depth(data, w, h);
    let mut ridge = vec![];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let v = d[y * w + x];
            if v < 1.5 {
                continue;
            }
            let along_x = v >= d[y * w + x - 1] && v >= d[y * w + x + 1];
            let along_y = v >= d[(y - 1) * w + x] && v >= d[(y + 1) * w + x];
            // The middle of a stroke is a top across it, not along it.
            if (along_x && v > d[(y - 1) * w + x] && v > d[(y + 1) * w + x]) || (along_y && v > d[y * w + x - 1] && v > d[y * w + x + 1]) {
                ridge.push(v);
            }
        }
    }
    if ridge.is_empty() {
        return 0.0;
    }
    ridge.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ridge[ridge.len() / 2]
}

/// The cover of letters of `size` pixels (the cover's own scale), thinned to [`STROKE`] of a capital; strokes that are thin
/// already (some fonts a name needs have light faces only) are taken from by at most a half, never to nothing.
pub fn lighten(data: &[u8], w: usize, h: usize, size: f32) -> Vec<u8> {
    let half = half_stroke(data, w, h);
    let want = STROKE * CAPITAL * size / 2.0;
    let radius = (half - want).clamp(0.0, half * 0.5);
    thin(data, w, h, radius)
}

/// What is looked at of what was typed: trimmed, spaces made single; nothing typed is [`FALLBACK`].
pub fn tidy(typed: &str) -> String {
    let one: String = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() {
        FALLBACK.to_string()
    } else {
        one
    }
}

/// [`tidy`], cut at [`MOST_CHARS`] characters.
pub fn clean(typed: &str) -> String {
    let cut: String = tidy(typed).chars().take(MOST_CHARS).collect();
    let cut = cut.trim().to_string();
    if cut.is_empty() {
        FALLBACK.to_string()
    } else {
        cut
    }
}

/// The most marks (accents and the like) a letter carries in a name: three are a language, a pile is not a name.
pub const MOST_MARKS: usize = 4;

/// A word that can be drawn as it is: no longer than [`MOST_CHARS`], no letter under a pile of marks.
fn drawable(word: &str) -> bool {
    let (mut run, mut worst) = (0usize, 0usize);
    for c in word.chars() {
        run = if is_mark(c) { run + 1 } else { 0 };
        worst = worst.max(run);
    }
    word.chars().count() <= MOST_CHARS && worst <= MOST_MARKS
}

/// Combining marks: the blocks the text engine stacks on the letter before.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED
        | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// The words to try, in order: the whole name, then the first word alone. A name that would be cut (too many letters, or a
/// letter under a pile of marks) is its first word; a first word that is itself too much leaves nothing to try, and the
/// screen shows the plain progress.
pub fn words(typed: &str) -> Vec<String> {
    let all = tidy(typed);
    let first = all.split(' ').next().unwrap_or(&all).to_string();
    match (drawable(&all), drawable(&first)) {
        (true, _) if first == all => vec![all],
        (true, _) => vec![all, first],
        (false, true) => vec![first],
        (false, false) => vec![],
    }
}

/// The name is written from right to left: its first letter that has a direction is Hebrew or Arabic (or Syriac, Thaana, N'Ko).
pub fn rtl(word: &str) -> bool {
    for c in word.chars() {
        match c as u32 {
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF => {
                // Marks, the direction marks and digits among them have none of their own.
                if c.is_alphabetic() && !is_mark(c) {
                    return true;
                }
            }
            _ if c.is_alphabetic() => return false,
            _ => {}
        }
    }
    false
}

/// How the letters were measured: the ink's width and height in picture pixels at a size, or `None` when a glyph is missing.
pub type Measure<'a> = dyn FnMut(&str, f32) -> Option<(f32, f32)> + 'a;

/// The word and the size to draw it at, for a picture `w` by `h`: the biggest size up to [`BIGGEST`] of the height whose
/// ink is no wider than [`WIDEST`] of the width, smaller by a twentieth at a time. A name whose letters come down under
/// [`LEAST_HEIGHT`] gives way to the first name alone. `None` when a letter is missing (no light for a wrong name).
pub fn choose(typed: &str, w: f32, h: f32, measure: &mut Measure) -> Option<(String, f32)> {
    let tries = words(typed);
    let last = tries.len().checked_sub(1)?;
    for (k, word) in tries.iter().enumerate() {
        let mut size = h * BIGGEST;
        loop {
            let (ink_w, ink_h) = measure(word, size)?;
            if ink_w <= w * WIDEST && ink_h <= h * TALLEST {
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
