//! Where the two lines under the light stand when the Installed screen has words of its own under them (#1989, rounds 4 and 5): the
//! title stands at 0.80 of the height, below the end of the name's reflection (lit down to 0.77, a test measures it for five
//! names), as long as the words do not come up to it; when they do (800 px, 768 px, large text) the title goes up above them
//! and the picture goes up with it, so that the lines stay under the name and the reflection stays above them. Pure.

/// Where the title is when nothing is in its way, as a part of the height: everything written on the light begins here or below.
pub const TITLE_AT: f32 = 0.80;
/// What stays clear between the title's lines and the words under them, pixels.
pub const GAP: f32 = 12.0;
/// The most the picture goes up, as a part of the height: the name stays in the picture (it is lit from 0.24 of the height).
pub const MOST_UP: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrangement {
    /// The top of the title and the line under it.
    pub title_y: f32,
    /// How far the picture is moved up, 0 or more.
    pub shift: f32,
}

/// `h` is the height of the screen, `title_h` the height of the two lines and `words_top` where the words of the Installed screen
/// begin (the height when there are none). What cannot be measured leaves everything where it was.
pub fn arrange(h: f32, title_h: f32, words_top: f32) -> Arrangement {
    let rest = Arrangement { title_y: h.max(0.0) * TITLE_AT, shift: 0.0 };
    if !(h.is_finite() && h > 0.0 && title_h.is_finite() && title_h >= 0.0 && words_top.is_finite() && words_top >= 0.0) {
        return rest;
    }
    if rest.title_y + title_h + GAP <= words_top {
        return rest;
    }
    // The lines go up as far as the words need; the picture goes up with them, but never so far that the name leaves it (a
    // small window with a note: the lines then stand over the faint end of the reflection, never over the words).
    let title_y = (words_top - GAP - title_h).max(0.0).min(rest.title_y);
    Arrangement { title_y, shift: (rest.title_y - title_y).clamp(0.0, h * MOST_UP) }
}

#[cfg(test)]
mod tests;
