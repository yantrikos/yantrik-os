//! The name in light (#1989): grains of the river come to rest in the letters of a name, from left to right, as far as the
//! share handed in. See `docs/become/name_light.py`, whose numbers these are.

use crate::look::{hash, Frame, Want};
use crate::Grain;
use std::sync::Arc;

/// A picture of a word: one byte of cover to a pixel (the same as `yantrik_written::Cover`, which this crate does not need
/// to know).
#[derive(Clone, Debug, PartialEq)]
pub struct Cover<'a> {
    pub w: usize,
    pub h: usize,
    pub data: &'a [u8],
    /// How many pixels of the cover are as wide as the whole picture it stands in.
    pub per_width: f32,
}

/// How many points the word has: the grains of a river of 20,000 are one to a point, as in the sketch.
pub const POINTS: usize = 20_000;
/// How much of the share a grain takes to leave the band and settle.
pub const FRONT: f32 = 0.075;
/// The back to dust, seconds.
pub const DUST: f32 = 1.2;
/// How much of the grains are dust that is not in the letters at the end: they stand a little off them, and sink into the water
/// while the name comes up.
const SPRAY: f32 = 0.03;
/// Where the water begins, as a part of the picture's height (the river's own).
const WATER: f32 = 0.60;
/// How tall the mirror is to the name: the sketch's, squashed to 0.42 about the waterline.
const SQUASH: f32 = 0.42;
/// How much of the grains are drawn again in the water (the load: the river far from the pen is not drawn twice).
const MIRRORED: f32 = 0.55;
/// How bright a grain in the water is to the same grain in the name, before it fades with the depth.
const MIRROR_LIGHT: f32 = 0.3;

/// How much brighter the whole name is, `since` seconds after the last grain: it comes up once by about a third, early, and
/// settles a little above what it was (1 before the end, and for ever after [`DUST`]).
pub fn bloom(since: f32) -> f32 {
    if !since.is_finite() || since <= 0.0 {
        return 1.0;
    }
    let t = since.min(DUST);
    1.0 + 0.34 * smooth(t / 0.35) - 0.26 * smooth((t - 0.35) / (DUST - 0.35))
}

/// Where the name stands and the water begins, as a part of the picture's height.
const BASE: f32 = 0.37;
/// What one grain carries, so that the name is as bright as the sketch's for the grains there are to a pixel.
const LIGHT: f32 = 0.24;

const BLUE: [f32; 3] = [92.0 / 255.0, 150.0 / 255.0, 214.0 / 255.0];
const PALE: [f32; 3] = [190.0 / 255.0, 222.0 / 255.0, 246.0 / 255.0];
const GOLD: [f32; 3] = [1.0, 196.0 / 255.0, 116.0 / 255.0];
const WARM: [f32; 3] = [1.0, 232.0 / 255.0, 196.0 / 255.0];

/// Where one grain is on a picture `w` by `h` pixels at time `t`, and how it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    /// 0 on the band of dust, 1 at rest in the letters.
    pub settled: f32,
    /// Warm for a moment after it has settled, 0 to 1.
    pub fresh: f32,
    /// 0 to 1: how much of its light a grain shows (Reduce motion fades the letters in with it).
    pub shown: f32,
    pub tone: f32,
}

/// One grain's own numbers, fixed by the word and the seed: its place in the letters in picture widths from the middle of
/// the word, its turn along the way, and what it is on the band.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    dx: f32,
    dy: f32,
    turn: f32,
    u: f32,
    lane: f32,
    ph: f32,
    tone: f32,
    /// Dust that is not in the letters at the end.
    spray: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    points: Arc<Vec<Point>>,
    share: f32,
    undone: f32,
    reduce: bool,
    /// How much brighter the whole name is than it was ([`bloom`]).
    lift: f32,
    /// 0 to 1: the dust that is not in the letters sinking into the water.
    sunk: f32,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A blurred copy of the cover, 0 to 1, with a gaussian of `sigma` pixels.
fn blur(c: &Cover, sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as i32;
    let k: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    let (w, h) = (c.w as i32, c.h as i32);
    let src: Vec<f32> = c.data.iter().map(|&b| b as f32 / 255.0).collect();
    let mut mid = vec![0.0f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let xx = (x + j as i32 - r).clamp(0, w - 1);
                a += src[(y * w + xx) as usize] * kv;
            }
            mid[(y * w + x) as usize] = a / sum;
        }
    }
    let mut out = vec![0.0f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let yy = (y + j as i32 - r).clamp(0, h - 1);
                a += mid[(yy * w + x) as usize] * kv;
            }
            out[(y * w + x) as usize] = a / sum;
        }
    }
    out
}

impl Written {
    /// The points of a word, from a picture of it: most on the edge of the letters (a drawn line of light), some inside,
    /// each with its place along the way. `None` when the picture has no ink.
    pub fn new(cover: &Cover, seed: u32) -> Option<Written> {
        Written::new_in(cover, seed, false)
    }

    /// The same, written from the right when `rtl` (Hebrew, Arabic): the first grains to leave the band are the word's
    /// rightmost, and the front of the writing, with Reduce motion too, goes from right to left. With `false` it is [`Written::new`]
    /// to the grain.
    pub fn new_in(cover: &Cover, seed: u32, rtl: bool) -> Option<Written> {
        let (w, h) = (cover.w, cover.h);
        if w == 0 || h == 0 || cover.data.len() != w * h || !(cover.per_width > 0.0) || !cover.data.iter().any(|&b| b > 127) {
            return None;
        }
        let soft = blur(cover, 1.2);
        let at = |x: i32, y: i32| soft[(y.clamp(0, h as i32 - 1) as usize) * w + x.clamp(0, w as i32 - 1) as usize];
        let mut weight = vec![0.0f32; w * h];
        let mut top = 0.0f32;
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (gx, gy) = ((at(x + 1, y) - at(x - 1, y)) * 0.5, (at(x, y + 1) - at(x, y - 1)) * 0.5);
                let e = gx.hypot(gy);
                weight[y as usize * w + x as usize] = e;
                top = top.max(e);
            }
        }
        // A thin stroke is one line along its middle, not two edges with nothing between.
        let thin = thin::middles(cover);
        for (wt, t) in weight.iter_mut().zip(&thin) {
            if let Some(m) = t {
                *wt = *m * top;
            }
        }
        let mut sum = 0.0f64;
        let cdf: Vec<f64> = weight
            .iter()
            .zip(cover.data)
            .map(|(&e, &b)| {
                let p = if top > 0.0 { (e / top).powf(1.8) } else { 0.0 } + b as f32 / 255.0 * 0.05;
                sum += p as f64;
                sum
            })
            .collect();
        let pick = |u: f32| cdf.partition_point(|&c| c < u as f64 * sum).min(w * h - 1);
        let s = seed.wrapping_mul(0x9e37_79b9);
        let mut raw: Vec<(f32, f32, usize)> = (0..POINTS)
            .map(|k| {
                let at = pick(hash(k, s ^ 1));
                // On a thin stroke a grain stays near the middle of its pixel: two rows of ink are one line.
                let near = if thin[at].is_some() { 0.5 } else { 1.0 };
                let (x, y) = ((at % w) as f32 + 0.5 + (hash(k, s ^ 2) - 0.5) * near, (at / w) as f32 + 0.5 + (hash(k, s ^ 3) - 0.5) * near);
                ((x - w as f32 / 2.0) / cover.per_width, (y - h as f32 / 2.0) / cover.per_width, k)
            })
            .collect();
        let (x0, x1) = raw.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let span = (x1 - x0).max(1e-6);
        let points = raw
            .drain(..)
            .map(|(dx, dy, k)| {
                // About a normal number: the sum of four.
                let bell = (hash(k, s ^ 4) + hash(k, s ^ 5) + hash(k, s ^ 6) + hash(k, s ^ 7) - 2.0) * 1.732;
                let spread = hash(k, s ^ 8).powi(6) * 0.12;
                // A turn is over a [`FRONT`] before the end, so that the last grain is in its place when the share is 1.
                let along = if rtl { x1 - dx } else { dx - x0 };
                let turn = (along / span * 0.86 + bell * 0.035 + 0.07 + spread).clamp(0.01, 0.985) * (1.0 - FRONT);
                let spray = hash(k, s ^ 16) < SPRAY;
                // Dust stands a little off the letters, loosely, and is not on them at the end.
                let (dx, dy) = if spray { (dx + (hash(k, s ^ 17) - 0.5) * 0.012, dy + (hash(k, s ^ 18) - 0.5) * 0.012) } else { (dx, dy) };
                Point { spray, dx, dy, turn, u: hash(k, s ^ 9), lane: (hash(k, s ^ 10) + hash(k, s ^ 11) + hash(k, s ^ 12) + hash(k, s ^ 13) - 2.0) * 1.732, ph: hash(k, s ^ 14) * std::f32::consts::TAU, tone: hash(k, s ^ 15) }
            })
            .collect();
        Some(Written { points: Arc::new(points), share: 0.0, undone: 0.0, reduce: false, lift: 1.0, sunk: 0.0 })
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Where along the share the grain `i` leaves the band: 0 to 1.
    pub fn turn(&self, i: usize) -> f32 {
        self.points[i % self.points.len()].turn
    }

    /// 0 before the first letter, 1 when it has come: the line at the water's edge is drawn by it.
    pub fn appeared(&self) -> f32 {
        smooth(self.share / 0.03)
    }

    /// Grain `i` in the water: where the name is mirrored about the waterline and squashed, a wave bending each row a little
    /// sideways (they stand still), dimmer than the name, fainter the deeper, and gone before the text. `None` for dust and
    /// for what has not come yet.
    pub(crate) fn mirror(&self, i: usize, f: &Frame) -> Option<Want> {
        let p = &self.points[i % self.points.len()];
        if p.spray || hash(i, 0x51) >= MIRRORED {
            return None;
        }
        let s = self.spot(i, f.w, f.h, f.t);
        if s.settled < 0.3 || s.shown <= 0.0 {
            return None;
        }
        let (kx, wy) = (f.w / 1280.0, f.h * WATER);
        let dep = wy + (wy - s.y) * SQUASH;
        let down = (dep - wy) / (f.h * 0.175);
        let fade = (1.0 - 1.0 * down).max(0.1) * (1.0 - smooth((dep - f.h * 0.77) / (f.h * 0.04)));
        if fade <= 0.0 {
            return None;
        }
        let x = s.x + kx * (4.2 * (dep * 0.21).sin() + 2.0 * (dep * 0.083 + 1.3).sin());
        let t = s.tone;
        let mut colour = [0.0f32; 3];
        for k in 0..3 {
            let rest = WARM[k] * (0.75 + 0.25 * t) * 0.9 + GOLD[k] * 0.1;
            colour[k] = rest * (1.0 - 0.3) + BLUE[k] * 0.3;
        }
        let amp = (0.42 + 0.30 * t) * 1.5 * MIRROR_LIGHT * fade * smooth((s.settled - 0.3) / 0.7);
        Some(Want { at: f.world(x, dep, 0.0), colour, light: amp * LIGHT * f.share * s.shown * self.lift, halo: -0.5 })
    }

    /// How far the install is, 0 to 1.
    pub fn share(&self) -> f32 {
        self.share
    }

    /// The same word at `share` (0 to 1; anything else is brought into that).
    pub fn with_share(&self, share: f32) -> Written {
        Written { share: if share.is_finite() { share.clamp(0.0, 1.0) } else { self.share }, ..self.clone() }
    }

    /// The same word on its way back to dust, `undone` 0 (as it was) to 1 (all dust).
    pub fn with_undone(&self, undone: f32) -> Written {
        Written { undone: if undone.is_finite() { undone.clamp(0.0, 1.0) } else { self.undone }, ..self.clone() }
    }

    /// The whole name `lift` times as bright (1 as it was).
    pub fn with_lift(&self, lift: f32) -> Written {
        Written { lift: if lift.is_finite() { lift.clamp(0.0, 2.0) } else { self.lift }, ..self.clone() }
    }

    /// The dust that is not in the letters is `sunk` (0 to 1) of the way into the water.
    pub fn with_sunk(&self, sunk: f32) -> Written {
        Written { sunk: if sunk.is_finite() { sunk.clamp(0.0, 1.0) } else { self.sunk }, ..self.clone() }
    }

    /// The letters fade in from left to right, and nothing flies.
    pub fn with_reduce_motion(&self, on: bool) -> Written {
        Written { reduce: on, ..self.clone() }
    }

    /// Where grain `i` is on a picture `w` by `h` at time `t`. A pure function of the word, the share and the time: a grain
    /// that has settled does not depend on the time at all.
    pub fn spot(&self, i: usize, w: f32, h: f32, t: f32) -> Spot {
        let p = &self.points[i % self.points.len()];
        let (kx, ky) = (w / 1280.0, h / 800.0);
        let (tx, mut ty) = (w * 0.5 + p.dx * w, h * BASE + p.dy * w);
        // Dust sinks: straight down to the water, and out of sight when it is there.
        let down = if p.spray { smooth(self.sunk) } else { 0.0 };
        ty += (h * WATER - ty) * down;
        let gone = 1.0 - smooth(self.undone);
        let e = smooth((self.share - p.turn) / FRONT) * gone;
        if self.reduce {
            return Spot { x: tx, y: ty, settled: 1.0, fresh: 0.0, shown: e * (1.0 - smooth((down - 0.4) / 0.6)), tone: p.tone };
        }
        // Where a grain travels before its turn: a wide band that flows and breathes.
        let s = (p.u + t * 0.012).rem_euclid(1.0);
        let xs = (-60.0 + s * 1400.0) * kx;
        let mid = h * BASE + ky * (118.0 * (s * 5.2 + 0.7 + t * 0.05).sin() * (0.35 + 0.65 * (s - 0.5).abs() * 2.0) + 30.0 * (s * 13.0 - t * 0.11).sin());
        let wide = 26.0 + 46.0 * ((s * 7.1 + 1.3).sin() * 0.5 + 0.5);
        let ys = mid + ky * (p.lane * wide + 5.0 * (p.ph + t * 0.6).sin());
        // The way in: an arc, not a straight line.
        let bow = if e >= 1.0 { 0.0 } else { (std::f32::consts::PI * e).sin() * (34.0 + 60.0 * p.tone) * ky * if p.lane > 0.0 { 1.0 } else { -1.0 } };
        let (x, y) = if e >= 1.0 { (tx, ty) } else { (xs * (1.0 - e) + tx * e + bow * 0.5, ys * (1.0 - e) + ty * e + bow) };
        // Warm for a moment after the turn; not at the very end, where the name is simply lit.
        let near = ((self.share - p.turn - 0.05) / 0.05).powi(2);
        let fresh = (-near).exp() * smooth((e - 0.2) / 0.2) * (1.0 - smooth((self.share - 0.97) / 0.03)) * gone;
        // Where the band comes round to its start a grain on its way in would jump: it is dark for those moments (the grain at the end
        // of its way is no longer on the band and does not come round), and a grain on the band itself is out of the picture there.
        let rim = smooth(s.min(1.0 - s) / 0.03);
        let shown = (rim + (1.0 - rim) * smooth((e - 0.98) / 0.02)) * (1.0 - smooth((down - 0.4) / 0.6));
        Spot { x, y, settled: e, fresh, shown, tone: p.tone }
    }

    /// What grain `i` wants: its spot, its colour and its light, as the river's lens takes them.
    pub(crate) fn want(&self, i: usize, _g: &Grain, f: &Frame) -> Want {
        let s = self.spot(i, f.w, f.h, f.t);
        let t = s.tone;
        let mut colour = [0.0f32; 3];
        for k in 0..3 {
            let loose = BLUE[k] * (1.0 - t * 0.40) + PALE[k] * t * 0.40;
            let rest = WARM[k] * (0.75 + 0.25 * t) * 0.9 + GOLD[k] * 0.1;
            colour[k] = loose * (1.0 - s.settled) + rest * s.settled + GOLD[k] * s.fresh * 0.7;
        }
        let amp = (0.20 + 0.32 * t) * (1.7 + 1.6 * t.powi(12)) * (1.0 - s.settled) + (0.42 + 0.30 * t) * 1.5 * s.settled + s.fresh * 0.3;
        Want { at: f.world(s.x, s.y, 0.0), colour, light: amp * LIGHT * f.share * s.shown * self.lift, halo: -0.06 * (1.0 - s.settled) - 0.12 * s.settled + 0.05 * s.fresh }
    }
}

/// What the install keeps of the writing between pictures: how far it has got, never back, and the way back to dust.
#[derive(Clone, Debug, PartialEq)]
pub struct Writing {
    written: Written,
    /// Seconds since the error, while the light goes back to dust.
    failed: Option<f32>,
    /// Seconds since the last grain came to rest.
    whole: f32,
}

impl Writing {
    pub fn new(written: Written) -> Writing {
        Writing { written, failed: None, whole: 0.0 }
    }

    /// The install is at `share`. A smaller share than before is ignored, so is one that is not a number; more than 1 is 1.
    /// After an error nothing is taken until [`Writing::restart`].
    pub fn set_share(&mut self, share: f32) {
        if self.failed.is_none() && share.is_finite() && share.clamp(0.0, 1.0) > self.written.share {
            self.written = self.written.with_share(share);
        }
    }

    pub fn share(&self) -> f32 {
        self.written.share
    }

    /// An error: from any share the letters go back to the band in [`DUST`] seconds.
    pub fn fail(&mut self) {
        if self.failed.is_none() {
            self.failed = Some(0.0);
        }
    }

    /// Begin again, from dust.
    pub fn restart(&mut self) {
        self.failed = None;
        self.written = self.written.with_share(0.0).with_undone(0.0);
        self.written.share = 0.0;
        self.whole = 0.0;
        self.written = self.written.with_lift(1.0).with_sunk(0.0);
    }

    pub fn advance(&mut self, dt: f32) {
        if let Some(s) = &mut self.failed {
            *s += dt.max(0.0);
            self.written = self.written.with_undone(*s / DUST);
        } else if self.written.share >= 1.0 {
            self.whole = (self.whole + dt.max(0.0)).min(DUST);
            self.written = self.written.with_lift(bloom(self.whole)).with_sunk(self.whole / DUST);
        }
    }

    /// The name is whole: the last grain is in its place, the swell is over and the dust has sunk. Nothing moves in it now.
    pub fn whole(&self) -> bool {
        self.failed.is_none() && self.written.share >= 1.0 && self.whole >= DUST
    }

    /// How far the swell at the end has got, 0 (the last grain is not in its place) to 1 ([`Writing::whole`]).
    pub fn settled(&self) -> f32 {
        if self.failed.is_none() && self.written.share >= 1.0 {
            self.whole / DUST
        } else {
            0.0
        }
    }

    /// How much brighter the whole name is now than the letters were ([`bloom`]).
    pub fn lift(&self) -> f32 {
        self.written.lift
    }

    pub fn set_reduce_motion(&mut self, on: bool) {
        self.written = self.written.with_reduce_motion(on);
    }

    pub fn written(&self) -> &Written {
        &self.written
    }
}

mod thin;
#[cfg(test)]
mod tests;
