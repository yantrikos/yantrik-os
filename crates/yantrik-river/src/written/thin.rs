//! Where the letters are thinner than about 3 pixels of the picture (a long name's, at 1280 wide): there the two edges of a stroke
//! are one pixel or two apart, the blurred edge has no weight between them, and the line comes out hollow. These pixels carry
//! the weight of the middle of the stroke instead, and the edge beside them carries none.

use super::Cover;

/// How thick a stroke is at most to be one line, in pixels of a picture 1280 wide.
const THIN: f32 = 3.0;

/// For each pixel of the cover: `Some(weight)` on the middle of a thin stroke (the weight an edge of the sharpest kind has, 1),
/// `Some(0.0)` beside it, where nothing is to be drawn, and `None` elsewhere.
pub(super) fn middles(c: &Cover) -> Vec<Option<f32>> {
    let (w, h) = (c.w as i32, c.h as i32);
    let depth = depth(c);
    // A stroke of `t` pixels has a middle at about `t / 2`; thin is under THIN, measured in the cover's own pixels.
    let limit = THIN * 0.5 * c.per_width / 1280.0;
    let reach = limit.ceil() as i32 + 1;
    let at = |x: i32, y: i32| depth[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let mut out = vec![None; c.w * c.h];
    for y in 0..h {
        for x in 0..w {
            if c.data[(y * w + x) as usize] <= 127 {
                continue;
            }
            let own = at(x, y);
            // The deepest ink round about: a thick part of a letter is near if this pixel is on the edge of one.
            let mut round = own;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    round = round.max(at(x + dx, y + dy));
                }
            }
            if round > limit {
                continue;
            }
            out[(y * w + x) as usize] = Some(if own >= round - 0.5 { 1.0 } else { 0.0 });
            // Nothing of the edge just outside it.
            for dy in -4..=4 {
                for dx in -4..=4 {
                    let (nx, ny) = ((x + dx).clamp(0, w - 1), (y + dy).clamp(0, h - 1));
                    let i = (ny * w + nx) as usize;
                    if c.data[i] <= 127 && out[i].is_none() {
                        out[i] = Some(0.0);
                    }
                }
            }
        }
    }
    out
}

/// How far each pixel of ink is from the nearest pixel that is not ink (a chamfer of 1 and 1.4); 0 outside the ink.
fn depth(c: &Cover) -> Vec<f32> {
    let (w, h) = (c.w as i32, c.h as i32);
    let mut d: Vec<f32> = c.data.iter().map(|&b| if b > 127 { f32::MAX / 4.0 } else { 0.0 }).collect();
    let get = |d: &Vec<f32>, x: i32, y: i32| if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { d[(y * w + x) as usize] };
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let v = d[i].min(get(&d, x - 1, y) + 1.0).min(get(&d, x, y - 1) + 1.0).min(get(&d, x - 1, y - 1) + 1.4).min(get(&d, x + 1, y - 1) + 1.4);
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = (y * w + x) as usize;
            let v = d[i].min(get(&d, x + 1, y) + 1.0).min(get(&d, x, y + 1) + 1.0).min(get(&d, x + 1, y + 1) + 1.4).min(get(&d, x - 1, y + 1) + 1.4);
            d[i] = v;
        }
    }
    d
}
