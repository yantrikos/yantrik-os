//! The day as a river of light (#1931, the showcase's second step). A [`Day`] in, pixels out: no window, no clock and
//! no graphics card, so it is the same on every machine and can be tested.
//!
//! Nothing here is decoration that could be read as a fact: the river is as wide and as bright as the day was busy
//! ([`Day::flow`]), a knot is a thing that is in the record, and what lies ahead of now is faint.

const TAU: f32 = std::f32::consts::TAU;
pub mod change;
pub mod film;
pub mod form;
pub mod made;
pub mod record;
pub mod trip;
pub mod words;
pub mod glass;
pub mod written;
mod look;
use change::{between as change_between, local as change_local, Source};
use look::Frame;

pub use change::Stage;
pub use form::{Form, Part, Rect, Scene};
pub use trip::{moment_at, Looks, Spot, Thing, Trip};
pub use look::Want;

const STRANDS: f32 = 5.0;
/// The number of grains to a pixel the light is measured for: 60,000 on 1280 by 800.
const FULL: f32 = 60_000.0 / (1280.0 * 800.0);
/// Farther from the eye than this along the day, nothing is on the screen or bright enough to see.
pub(crate) const REACH: f32 = 7.5;
/// The day's length in the river's own measure: midnight is at -HALF, the next one at HALF.
pub(crate) const HALF: f32 = 10.0;
const DAY: f32 = 1440.0;

/// What a knot is. Each has its colour, and its words elsewhere: colour is never the only sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Meeting,
    Promise,
    Mail,
    /// Something a mind made or did.
    Made,
}

impl Kind {
    fn colour(self) -> [f32; 3] {
        match self {
            Kind::Meeting => [0.42, 0.78, 1.0],
            Kind::Promise => [1.0, 0.62, 0.30],
            Kind::Mail => [0.80, 0.62, 1.0],
            Kind::Made => [1.0, 0.80, 0.42],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Minutes from midnight.
    pub at: f32,
    pub kind: Kind,
    /// It waits for the person: it breathes. Nothing else does.
    pub waits: bool,
}

#[derive(Clone, Debug)]
pub struct Day {
    /// Minutes from midnight.
    pub now: f32,
    /// How much happened in each quarter of an hour, 0 to 1. Ahead of now it is what is planned.
    pub flow: [f32; 96],
    pub moments: Vec<Moment>,
}

/// Where the eye is.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// Minutes from midnight: the place in the day it looks at.
    pub at: f32,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Eye {
    pub fn on(at: f32) -> Eye {
        Eye { at, distance: 4.6, yaw: 0.62, pitch: 0.17 }
    }
}

pub(crate) struct Grain {
    pub(crate) x: f32,
    pub(crate) speed: f32,
    pub(crate) strand: f32,
    pub(crate) out: f32,
    pub(crate) light: f32,
    /// -1 to 1, its own place in a knot.
    pub(crate) lift: f32,
}

pub struct River {
    w: usize,
    h: usize,
    grains: Vec<Grain>,
    /// What each grain carries more when there are fewer of them to a pixel: a slow machine draws the same river, not
    /// dust, and a small picture is not a glare.
    share: f32,
    sharp: Vec<[f32; 4]>,
    /// A quarter of the width and height: what is out of focus, and the glow.
    soft: Vec<[f32; 4]>,
    spare: Vec<[f32; 4]>,
    /// Which squares of four by four hold a sharp grain: the others need no work of their own.
    busy: Vec<bool>,
    /// The glow, its reflection and the night, at the corners of those squares: as light, and as shown.
    lit: Vec<[f32; 4]>,
    shown: Vec<[i32; 4]>,
    shade: Vec<f32>,
    grit: Vec<i32>,
    /// The lower half of the picture is drawn on a thread of its own (the system may give none: [`River::without_helper`]).
    helper: bool,
    /// What the helper thread has used of its own processor time, nanoseconds, since it was last asked for.
    helper_ns: std::sync::atomic::AtomicU64,
}

/// The processor time this thread has used, nanoseconds (`CLOCK_THREAD_CPUTIME_ID`).
fn thread_cpu_ns() -> u64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the one timespec it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut at) };
    (at.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(at.tv_nsec as u64)
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn bell(&mut self) -> f32 {
        (self.next() + self.next() + self.next()) * 2.0 - 3.0
    }
}

pub(crate) fn place(minute: f32) -> f32 {
    minute / DAY * 2.0 * HALF - HALF
}

pub(crate) fn bed(x: f32) -> [f32; 3] {
    [x, (x * 0.55).sin() * 0.62 + (x * 1.3 + 1.0).sin() * 0.16, (x * 0.42).cos() * 1.1]
}

/// Where a minute of the day is on a picture `w` by `h` seen by `eye`: the screen's x and y, and how far in front of
/// the eye it is. The same lens `draw` uses, for the middle of the river's bed (what a knot is drawn around).
pub fn project(w: usize, h: usize, eye: Eye, minute: f32) -> (f32, f32, f32) {
    let (w, h) = (w as f32, h as f32);
    let (p, c) = (bed(place(minute)), bed(place(eye.at)));
    let (sy, cy) = eye.yaw.sin_cos();
    let (sp, cp) = eye.pitch.sin_cos();
    let (dx, dy, dz) = (p[0] - c[0], p[1] - c[1], p[2] - c[2]);
    let (rx, rz) = (dx * cy - dz * sy, dx * sy + dz * cy);
    let (ry, rz) = (dy * cp - rz * sp, dy * sp + rz * cp);
    let z = rz + eye.distance;
    let k = h * 1.05 / z.max(0.001);
    (w * 0.5 + rx * k, h * 0.42 - ry * k, z)
}

/// The knot of `day` a press at (`x`, `y`) lands on: the nearest one within a thumb's width (a twentieth of the
/// height) of where it is drawn. `None` when none is near, and always when there is no record.
pub fn knot_at(day: &Day, w: usize, h: usize, eye: Eye, x: f32, y: f32) -> Option<usize> {
    let reach = h as f32 * 0.05;
    let mut best: Option<(usize, f32)> = None;
    for (i, m) in day.moments.iter().enumerate() {
        let (px, py, z) = project(w, h, eye, m.at);
        if z < 0.7 {
            continue;
        }
        let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
        if d <= reach && best.map_or(true, |(_, b)| d < b) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// The day's flow at a place, between the quarters.
pub(crate) fn flow_at(flow: &[f32; 96], x: f32) -> f32 {
    let q = ((x + HALF) / (2.0 * HALF) * 96.0 - 0.5).clamp(0.0, 95.0);
    let (i, f) = (q as usize, q.fract());
    flow[i] + (flow[(i + 1).min(95)] - flow[i]) * f
}

/// How far down the picture the water begins.
const WATER: f32 = 0.60;
/// A step of brightness as it is counted here, and the side of the square of grain.
const ONE: i32 = 1 << 16;
const GRIT: usize = 64;
const LEVELS: usize = 1024;
/// Light above this is as bright as it gets.
const TOP: f32 = 4.0;

impl River {
    /// `w` and `h` are the picture's own size; `grains` how many points of light there are.
    pub fn new(w: usize, h: usize, grains: usize) -> River {
        let (w, h) = (w.max(16), h.max(16));
        let mut r = Rng(0x9e37_79b9);
        let share = (FULL * (w * h) as f32 / grains.max(1) as f32).clamp(0.2, 5.0).powf(0.85);
        let grains = (0..grains)
            .map(|_| Grain {
                x: (r.next() * 2.0 - 1.0) * HALF,
                speed: 0.05 + r.next() * 0.13,
                strand: (r.next() * STRANDS).floor() / STRANDS * TAU + r.bell() * 0.055,
                out: 0.10 + (r.next() * 3.0 + r.next() * 0.45).floor().min(3.0) * 0.26 + r.next() * r.next() * 0.20,
                light: 0.18 + r.next().powi(6) * 3.2,
                lift: r.next() * 2.0 - 1.0,
            })
            .collect();
        let quarter = (w / 4 + 1) * (h / 4 + 1);
        let shade = (0..=LEVELS).map(|i| {
            // By the root of the light: the dark end needs the steps.
            let v = (i as f32 / LEVELS as f32).powi(2) * TOP;
            (1.0 - (-v * 1.35).exp()).powf(1.0 / 2.0) * 254.0
        });
        let shade: Vec<f32> = shade.collect();
        // Up to one step of grain, always the same: no bands in the dark.
        let grit = (0..GRIT * GRIT).map(|_| (r.next() * ONE as f32) as i32).collect();
        River {
            w,
            h,
            grains,
            share,
            sharp: vec![[0.0; 4]; w * h],
            soft: vec![[0.0; 4]; quarter],
            spare: vec![[0.0; 4]; quarter],
            busy: vec![false; quarter],
            lit: vec![[0.0; 4]; quarter],
            shown: vec![[0; 4]; quarter],
            shade,
            grit,
            helper: true,
            helper_ns: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn frame<'a>(&self, stage: &Stage, reach: bool, day: &'a Day, eye: Eye, t: f32) -> Frame<'a> {
        Frame::new((self.w, self.h), self.share, reach, stage.flight().map(|f| t - f.elapsed), day, eye, t)
    }

    /// What each grain wants for this picture, one for each, even those not in sight: how the tests and the stills look at
    /// the light without a window.
    pub fn wants(&self, stage: &Stage, day: &Day, eye: Eye, t: f32) -> Vec<Want> {
        let f = self.frame(stage, false, day, eye, t);
        self.grains.iter().enumerate().map(|(i, g)| self.layers_of(stage, i, self.grains.len(), g, &f)[0].expect("nothing is hidden here")).collect()
    }

    /// The same, as it is drawn: one layer, or two while Reduce motion cross-fades.
    pub fn layers(&self, stage: &Stage, day: &Day, eye: Eye, t: f32) -> Vec<[Option<Want>; 2]> {
        let f = self.frame(stage, false, day, eye, t);
        self.grains.iter().enumerate().map(|(i, g)| self.layers_of(stage, i, self.grains.len(), g, &f)).collect()
    }

    /// Where each grain is on the picture and how much light it carries, or `None` when it is out of the picture or
    /// behind the eye.
    pub fn on_screen(&self, stage: &Stage, day: &Day, eye: Eye, t: f32) -> Vec<Option<[f32; 3]>> {
        let f = self.frame(stage, false, day, eye, t);
        let (w, h) = (self.w as f32, self.h as f32);
        let shown = |want: Want| {
            let (px, py, z) = f.lens(want.at);
            (z >= 0.7 && px >= 1.0 && py >= 1.0 && px < w - 2.0 && py < h - 2.0).then_some([px, py, want.light])
        };
        self.grains.iter().enumerate().map(|(i, g)| self.layers_of(stage, i, self.grains.len(), g, &f)[0].and_then(shown)).collect()
    }

    /// Begin the change to `to`, from wherever the grains are at this moment: at rest that is the scene, in flight it is
    /// each grain's own place. `seed` makes the flight its own: the same seed is the same flight.
    pub fn go(&mut self, stage: &mut Stage, to: Scene, day: &Day, eye: Eye, t: f32, seed: u32) {
        let from = self.source_now(stage, day, eye, t);
        stage.begin(to, from, seed, false);
    }

    /// Turn back, at any moment, from where the grains are, to where the last flight began.
    pub fn back(&mut self, stage: &mut Stage, day: &Day, eye: Eye, t: f32, seed: u32) {
        let from = self.source_now(stage, day, eye, t);
        let home = stage.home().clone();
        stage.begin(home, from, seed, true);
    }

    fn source_now(&self, stage: &Stage, day: &Day, eye: Eye, t: f32) -> Source {
        match stage.flight() {
            Some(_) => Source::Held(self.wants(stage, day, eye, t)),
            None => Source::Scene(stage.scene().clone()),
        }
    }

    /// What grain `i` shows now: its place in the scene, or on its way between two, or both of two while they cross-fade.
    fn layers_of(&self, stage: &Stage, i: usize, n: usize, g: &Grain, f: &Frame) -> [Option<Want>; 2] {
        let Some(flight) = stage.flight() else { return [stage.scene().want(i, n, g, f), None] };
        let held = match &flight.from {
            Source::Held(h) if h.len() != n => return [stage.scene().want(i, n, g, f), None],
            Source::Held(h) => Some(h[i]),
            Source::Scene(_) => None,
        };
        let from = || match &flight.from {
            Source::Scene(s) => s.want(i, n, g, f),
            Source::Held(_) => held,
        };
        let to = || stage.scene().want_in_order(i, n, g, f);
        let p = flight.progress();
        if stage.reduce_motion() {
            return [from().map(|w| w.lit(1.0 - p)), to().map(|(w, _)| w.lit(p)).filter(|_| p > 0.0)];
        }
        let Some((b, order)) = to() else { return [None, None] };
        // A land is laid out from the near end to the far end, and its grains rise and fall into place.
        let q = change_local(p, i, flight.seed, order);
        // A grain that has arrived is not worked out where it came from: that is most of them, for the last half of the flight.
        if q >= 1.0 {
            return [Some(b), None];
        }
        let Some(a) = from() else { return [None, None] };
        let rise = if order.is_some() { 1.0 } else { 0.0 };
        [Some(if q <= 0.0 { a } else { change_between(&a, &b, q, i, flight.seed, f.river_x(g), f, rise) }), None]
    }

    /// Draw on this thread alone, as when the system gives no other one: the same picture, to the pixel.
    pub fn without_helper(mut self) -> River {
        self.helper = false;
        self
    }

    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Draw the day at `seconds` into `out`, four bytes a pixel, red first, all of it opaque.
    pub fn draw(&mut self, day: &Day, eye: Eye, seconds: f32, out: &mut [u8]) {
        self.draw_scene(&Stage::new(Scene::river()), day, eye, seconds, out);
    }

    /// The same, for whatever shape the light has now, or is changing to or from: [`Stage`] says which.
    pub fn draw_scene(&mut self, stage: &Stage, day: &Day, eye: Eye, seconds: f32, out: &mut [u8]) {
        assert_eq!(out.len(), self.w * self.h * 4);
        self.wipe();
        self.scatter(stage, day, eye, seconds);
        let look = stage.look();
        self.glow(stage.land(), look);
        self.develop(out);
        if look.line > 0.0 {
            self.waterline(look.line, out);
        }
    }

    /// Only what the last picture touched.
    fn wipe(&mut self) {
        let qw = self.w / 4 + 1;
        for (y, row) in self.sharp.chunks_exact_mut(self.w).enumerate() {
            for (four, busy) in row.chunks_mut(4).zip(&self.busy[(y / 4) * qw..]) {
                if *busy {
                    four.fill([0.0; 4]);
                }
            }
        }
        self.busy.fill(false);
        self.soft.fill([0.0; 4]);
    }

    fn scatter(&mut self, stage: &Stage, day: &Day, eye: Eye, t: f32) {
        let frame = self.frame(stage, stage.is_river_at_rest(), day, eye, t);
        let grains = std::mem::take(&mut self.grains);
        for (i, g) in grains.iter().enumerate() {
            for want in self.layers_of(stage, i, grains.len(), g, &frame).into_iter().flatten() {
                self.plot(&want, &frame);
            }
            // The name's mirror: the same grain, upside down in the water, crisp.
            if let Some(want) = stage.scene().mirror(i, grains.len(), &frame) {
                self.plot(&want, &frame);
            }
        }
        self.grains = grains;
    }

    /// One grain's light on the picture: where the lens puts it, how far out of focus, and what it adds to the glow.
    fn plot(&mut self, want: &Want, f: &Frame) {
        let (w, h) = (self.w as f32, self.h as f32);
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        let (px, py, z) = f.lens(want.at);
        if z < 0.7 {
            return;
        }
        if px < 1.0 || py < 1.0 || px >= w - 2.0 || py >= h - 2.0 {
            return;
        }
        // How far out of focus, and the haze of distance.
        let off = z - f.eye.distance;
        let blur = (off.abs() * 0.52 - 0.25).clamp(0.0, 1.0);
        let l = want.light * (-off.max(0.0) * 0.10).exp() * (5.2 / z).min(2.4);
        let c = [want.colour[0] * l, want.colour[1] * l, want.colour[2] * l, 0.0];
        if blur < 1.0 {
            splat(&mut self.sharp, self.w, px, py, c, 1.0 - blur);
            let (x, y) = (px as usize, py as usize);
            for (x, y) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                self.busy[(y / 4) * qw + x / 4] = true;
            }
        }
        // The same light over sixteen times the area.
        let (qx, qy) = (px * 0.25, py * 0.25);
        if qx + 2.0 < qw as f32 && qy + 2.0 < qh as f32 {
            splat(&mut self.soft, qw, qx, qy, c, (0.15 + blur * 0.12 + want.halo).max(0.0));
        }
    }

    /// `land`: how much the picture is a trip's land, 0 to 1. The land has a night of its own with a horizon, and no water.
    fn glow(&mut self, land: f32, look: glass::Look) {
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        for (y, row) in self.sharp.chunks_exact(self.w).enumerate() {
            let at = (y / 4) * qw;
            for ((four, q), busy) in row.chunks(4).zip(&mut self.soft[at..at + qw]).zip(&self.busy[at..at + qw]) {
                if *busy {
                    for c in four {
                        for i in 0..4 {
                            q[i] += c[i] * look.near;
                        }
                    }
                }
            }
        }
        for _ in 0..2 {
            smooth(&self.soft, &mut self.spare, qw, qh);
            smooth(&self.spare, &mut self.soft, qw, qh);
        }
        if look.wide != [0.0, 0.0] {
            self.widen(look.wide);
        }
        let cols_sin: Vec<f32> = if look.wave > 0.0 { (0..qw).map(|x| (x as f32 * 0.55).sin()).collect() } else { vec![] };
        for y in 0..qh {
            let deep = (y * 4) as f32 / self.h as f32 - WATER;
            // The night behind it, a little lighter where the water begins.
            let lift = (-(deep * 4.2).powi(2)).exp();
            let mut sky = [0.0012 + 0.0046 * lift, 0.0022 + 0.0074 * lift, 0.0058 + 0.0150 * lift, 0.0];
            if look.ground != [[0.0; 3]; 2] {
                let at = (y * 4) as f32 / self.h as f32;
                for i in 0..3 {
                    sky[i] += look.ground[0][i] + (look.ground[1][i] - look.ground[0][i]) * at;
                }
            }
            if land > 0.0 {
                let night = trip::night((y * 4) as f32 / self.h as f32);
                for i in 0..3 {
                    sky[i] += (night[i] - sky[i]) * land;
                }
            }
            // Still, dark water: the glow again, upside down and fainter the deeper it is.
            let from = ((WATER - deep.max(0.0)) * self.h as f32 * 0.25).max(0.0);
            let (above, f) = ((from as usize).min(qh - 1), from.fract());
            let much = if deep > 0.0 { 0.42 * look.water * (1.0 - deep * look.fade).max(0.0) * (1.0 - land) } else { 0.0 };
            let (a, b) = (&self.soft[above * qw..][..qw], &self.soft[(above + 1).min(qh - 1) * qw..][..qw]);
            let own = &self.soft[y * qw..][..qw];
            // The waves: the reflection is taken from a little to one side, a different way on each row; they stand still, as the
            // water at the end does.
            let wave = if look.wave > 0.0 && much > 0.0 { look.wave * 0.25 } else { 0.0 };
            let (row_a, row_b) = ((y as f32 * 0.9).sin() * 0.6, (y as f32 * 1.7).cos() * 0.4);
            for (x, (lit, shown)) in self.lit[y * qw..][..qw].iter_mut().zip(&mut self.shown[y * qw..][..qw]).enumerate() {
                let (ax, bx) = if wave > 0.0 {
                    let at = x as f32 + wave * (row_a + row_b * cols_sin[x]);
                    let (i, fr) = (at.floor().clamp(0.0, (qw - 2) as f32) as usize, (at - at.floor()).clamp(0.0, 1.0));
                    let mut va = [0.0f32; 4];
                    let mut vb = [0.0f32; 4];
                    for c in 0..3 {
                        va[c] = a[i][c] + (a[i + 1][c] - a[i][c]) * fr;
                        vb[c] = b[i][c] + (b[i + 1][c] - b[i][c]) * fr;
                    }
                    (va, vb)
                } else {
                    (a[x], b[x])
                };
                for i in 0..4 {
                    lit[i] = own[x][i] + sky[i] + (ax[i] + (bx[i] - ax[i]) * f) * much;
                }
                for i in 0..3 {
                    shown[i] = (tone(&self.shade, lit[i]) * ONE as f32) as i32;
                }
            }
        }
    }

    /// The glow again, wider and fainter: the soft picture taken down to 16 pixels to a cell, and again to 64, smoothed there, and
    /// put back on it by the parts in `by` (the two coarse ones are joined first, so that the picture is only gone over once).
    fn widen(&mut self, by: [f32; 2]) {
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        let coarse = |src: &[[f32; 4]], sw: usize, sh: usize| -> (Vec<[f32; 4]>, usize, usize) {
            let (cw, ch) = (sw.div_ceil(4), sh.div_ceil(4));
            let mut cell = vec![[0.0f32; 4]; cw * ch];
            // Every other cell each way is enough for a glow this wide.
            for y in (0..sh).step_by(2) {
                for x in (0..sw).step_by(2) {
                    let to = &mut cell[(y / 4) * cw + x / 4];
                    for i in 0..3 {
                        to[i] += src[y * sw + x][i] * (1.0 / 4.0);
                    }
                }
            }
            let mut tmp = vec![[0.0f32; 4]; cw * ch];
            for _ in 0..2 {
                smooth(&cell, &mut tmp, cw, ch);
                smooth(&tmp, &mut cell, cw, ch);
            }
            (cell, cw, ch)
        };
        let (mut near, cw, ch) = coarse(&self.soft, qw, qh);
        let (far, fw, fh) = coarse(&near, cw, ch);
        // What each of the 16-pixel cells has of the two: the near one by its part, the far one put over it.
        for y in 0..ch {
            let fy = ((y as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (fh - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(fh - 1);
            for x in 0..cw {
                let fx = ((x as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (fw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(fw - 1);
                for i in 0..3 {
                    let top = far[y0 * fw + x0][i] * (1.0 - tx) + far[y0 * fw + x1][i] * tx;
                    let bot = far[y1 * fw + x0][i] * (1.0 - tx) + far[y1 * fw + x1][i] * tx;
                    near[y * cw + x][i] = near[y * cw + x][i] * by[0] + (top * (1.0 - ty) + bot * ty) * by[1] * 2.0;
                }
            }
        }
        // And over the soft picture, once: the columns' places and parts are the same for every row.
        let cols: Vec<(usize, usize, f32)> = (0..qw)
            .map(|x| {
                let fx = ((x as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (cw - 1) as f32);
                (fx as usize, (fx as usize + 1).min(cw - 1), fx.fract())
            })
            .collect();
        let mut line = vec![[0.0f32; 4]; cw];
        for y in 0..qh {
            let fy = ((y as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (ch - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(ch - 1);
            // The two coarse rows are blended once for the row, so that each cell has only the one blend along it.
            for x in 0..cw {
                for i in 0..3 {
                    line[x][i] = near[y0 * cw + x][i] * (1.0 - ty) + near[y1 * cw + x][i] * ty;
                }
            }
            let row = &mut self.soft[y * qw..(y + 1) * qw];
            for (to, &(x0, x1, tx)) in row.iter_mut().zip(&cols) {
                for i in 0..3 {
                    to[i] += (line[x0][i] + (line[x1][i] - line[x0][i]) * tx) * 2.0;
                }
            }
        }
    }

    /// The thin line where the water begins, `much` of it (0 to 1): one pixel and a little more, faint blue, brightest in the middle
    /// and gone at both ends. Laid over what is shown, only on the few rows it touches, so that it stays as thin as that.
    fn waterline(&self, much: f32, out: &mut [u8]) {
        let wy = self.h as f32 * WATER;
        let (first, last) = ((wy - 5.0).max(0.0) as usize, ((wy + 5.0) as usize).min(self.h - 1));
        for y in first..=last {
            let row = (-(y as f32 - wy).abs() / 1.6).exp() * much;
            if row < 0.01 {
                continue;
            }
            for (x, px) in out[y * self.w * 4..(y + 1) * self.w * 4].chunks_exact_mut(4).enumerate() {
                let along = ((x as f32 - self.w as f32 * 0.5) / (self.w as f32 * 0.336)).powi(2);
                let a = row * (-along).exp();
                for i in 0..3 {
                    let v = px[i] as f32;
                    px[i] = (v + glass::WATERLINE[i] * a * (1.0 - v / 255.0)).min(255.0) as u8;
                }
            }
        }
    }

    /// The processor time the helper thread used since this was last asked, seconds: its half of the drawing, which the thread
    /// that draws does not see on its own clock (#2010).
    pub fn helper_cpu(&self) -> f32 {
        self.helper_ns.swap(0, std::sync::atomic::Ordering::AcqRel) as f32 * 1e-9
    }

    /// In two halves, one on a thread of its own.
    fn develop(&self, out: &mut [u8]) {
        let top = self.h / 2;
        let (a, b) = out.split_at_mut(top * self.w * 4);
        // The upper half is taken by whoever gets to it first: the helper, or this thread when the system gives no helper
        // (a thread that cannot start is a slower picture, never a panic).
        let upper = std::sync::Mutex::new(Some(a));
        let draw_upper = || {
            if let Some(a) = upper.lock().ok().and_then(|mut a| a.take()) {
                self.rows(0, a);
            }
        };
        std::thread::scope(|s| {
            let on_helper = || {
                let began = thread_cpu_ns();
                draw_upper();
                self.helper_ns.fetch_add(thread_cpu_ns().saturating_sub(began), std::sync::atomic::Ordering::AcqRel);
            };
            let helped = self.helper && std::thread::Builder::new().spawn_scoped(s, on_helper).is_ok();
            self.rows(top, b);
            if !helped {
                draw_upper();
            }
        });
    }

    fn rows(&self, first: usize, out: &mut [u8]) {
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        let mut line = vec![[0i32; 4]; qw];
        for (row, to) in out.chunks_exact_mut(self.w * 4).enumerate() {
            let y = first + row;
            let (q, f) = (y / 4, (y % 4) as i32);
            let next = (q + 1).min(qh - 1);
            let (a, b) = (&self.shown[q * qw..][..qw], &self.shown[next * qw..][..qw]);
            for (l, (a, b)) in line.iter_mut().zip(a.iter().zip(b)) {
                for i in 0..4 {
                    l[i] = a[i] + (b[i] - a[i]) / 4 * f;
                }
            }
            let grit = &self.grit[(y % GRIT) * GRIT..][..GRIT];
            for (x, square) in to.chunks_mut(16).enumerate() {
                let right = (x + 1).min(qw - 1);
                let grit = &grit[(x * 4) % GRIT..][..4];
                if self.busy[q * qw + x] {
                    let (a, b) = (self.lit[q * qw + x], self.lit[q * qw + right]);
                    let (c, d) = (self.lit[next * qw + x], self.lit[next * qw + right]);
                    let fy = f as f32 * 0.25;
                    for (n, px) in square.chunks_exact_mut(4).enumerate() {
                        let fx = n as f32 * 0.25;
                        let own = self.sharp[y * self.w + x * 4 + n];
                        for i in 0..3 {
                            let (l, r) = (a[i] + (c[i] - a[i]) * fy, b[i] + (d[i] - b[i]) * fy);
                            let v = tone(&self.shade, own[i] + l + (r - l) * fx);
                            px[i] = ((v * ONE as f32) as i32 + grit[n] >> 16) as u8;
                        }
                        px[3] = 255;
                    }
                } else {
                    let mut v = line[x];
                    let r = line[right];
                    let step = [(r[0] - v[0]) / 4, (r[1] - v[1]) / 4, (r[2] - v[2]) / 4];
                    for (n, px) in square.chunks_exact_mut(4).enumerate() {
                        for i in 0..3 {
                            px[i] = (v[i] + grit[n] >> 16) as u8;
                            v[i] += step[i];
                        }
                        px[3] = 255;
                    }
                }
            }
        }
    }
}

/// How bright a light is shown, 0 to 254.
fn tone(shade: &[f32], v: f32) -> f32 {
    shade[((v * ((LEVELS * LEVELS) as f32 / TOP)).sqrt() as usize).min(LEVELS)]
}

pub(crate) fn mix(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

fn splat(to: &mut [[f32; 4]], w: usize, x: f32, y: f32, c: [f32; 4], much: f32) {
    let (ix, iy) = (x as usize, y as usize);
    let (fx, fy) = (x - ix as f32, y - iy as f32);
    for (at, f) in [(0, (1.0 - fx) * (1.0 - fy)), (1, fx * (1.0 - fy)), (w, (1.0 - fx) * fy), (w + 1, fx * fy)] {
        let p = &mut to[iy * w + ix + at];
        for i in 0..4 {
            p[i] += c[i] * f * much;
        }
    }
}

/// Each pixel with a little of its eight neighbours.
fn smooth(from: &[[f32; 4]], to: &mut [[f32; 4]], w: usize, h: usize) {
    for y in 0..h {
        let (up, here, down) = (y.saturating_sub(1) * w, y * w, (y + 1).min(h - 1) * w);
        for x in 0..w {
            let (l, r) = (x.saturating_sub(1), (x + 1).min(w - 1));
            for i in 0..4 {
                to[here + x][i] = from[here + x][i] * 0.28
                    + (from[here + l][i] + from[here + r][i] + from[up + x][i] + from[down + x][i]) * 0.12
                    + (from[up + l][i] + from[up + r][i] + from[down + l][i] + from[down + r][i]) * 0.06;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(flow: f32, moments: Vec<Moment>) -> Day {
        Day { now: 720.0, flow: [flow; 96], moments }
    }

    fn picture(d: &Day, eye: Eye, t: f32) -> Vec<u8> {
        let mut out = vec![0; 320 * 200 * 4];
        River::new(320, 200, 12_000).draw(d, eye, t, &mut out);
        out
    }

    fn light(p: &[u8]) -> u64 {
        p.chunks_exact(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum()
    }

    #[test]
    fn a_knot_is_found_where_it_is_drawn_and_not_elsewhere() {
        let d = day(0.5, vec![Moment { at: 300.0, kind: Kind::Meeting, waits: false }, Moment { at: 420.0, kind: Kind::Made, waits: false }]);
        let eye = Eye::on(360.0);
        for (i, m) in d.moments.iter().enumerate() {
            let (x, y, _) = project(1280, 800, eye, m.at);
            assert!(x > 0.0 && x < 1280.0 && y > 0.0 && y < 800.0, "on the screen: {x} {y}");
            assert_eq!(knot_at(&d, 1280, 800, eye, x, y), Some(i));
            assert_eq!(knot_at(&d, 1280, 800, eye, x + 3.0, y - 2.0), Some(i), "a little off still hits");
        }
        assert_eq!(knot_at(&d, 1280, 800, eye, 640.0, 790.0), None, "far from every knot");
        assert_eq!(knot_at(&day(0.5, vec![]), 1280, 800, eye, 640.0, 336.0), None, "no record, nothing to find");
        let (a, _, _) = project(1280, 800, eye, 300.0);
        let (b, _, _) = project(1280, 800, eye, 420.0);
        assert!((a - b).abs() > 40.0, "two hours apart are apart on the screen");
    }

    #[test]
    fn the_nearest_of_two_knots_wins_and_one_behind_the_eye_cannot_be_hit() {
        let d = day(0.5, vec![Moment { at: 360.0, kind: Kind::Meeting, waits: false }, Moment { at: 366.0, kind: Kind::Made, waits: false }]);
        let eye = Eye::on(360.0);
        let (x, y, _) = project(640, 400, eye, 366.0);
        assert_eq!(knot_at(&d, 640, 400, eye, x, y), Some(1));
        let close = Eye { distance: 0.0, ..eye };
        let _ = knot_at(&d, 640, 400, close, 320.0, 168.0); // never a fault
    }

    #[test]
    fn a_busy_day_is_brighter_than_an_empty_one_and_what_is_ahead_is_faint() {
        let eye = Eye::on(360.0);
        assert!(light(&picture(&day(0.9, vec![]), eye, 0.0)) > light(&picture(&day(0.0, vec![]), eye, 0.0)) * 5 / 4);
        let d = day(0.5, vec![]);
        assert!(light(&picture(&d, Eye::on(300.0), 0.0)) > light(&picture(&d, Eye::on(1140.0), 0.0)) * 5 / 4);
    }

    #[test]
    fn fewer_grains_draw_the_same_river_and_a_quiet_hour_can_be_seen() {
        let with = |grains, flow| {
            let mut out = vec![0; 640 * 400 * 4];
            River::new(640, 400, grains).draw(&day(flow, vec![]), Eye::on(360.0), 0.0, &mut out);
            light(&out)
        };
        let (many, few, dark) = (with(15_000, 0.3), with(5_000, 0.3), with(1, 0.3));
        assert!((many - dark) * 6 / 10 < few - dark && few - dark < (many - dark) * 15 / 10, "{many} {few} {dark}");
        assert!(with(15_000, 0.0) - dark > (with(15_000, 0.9) - dark) / 5, "a quiet hour is not nothing");
    }

    #[test]
    fn a_knot_is_drawn_only_where_the_record_has_one_and_only_what_waits_breathes() {
        let eye = Eye::on(360.0);
        let knot = |waits| day(0.2, vec![Moment { at: 360.0, kind: Kind::Promise, waits }]);
        // The red in the middle of the picture: the water has little of it.
        let middle = |p: &[u8]| (74..94).flat_map(|y| (150..170).map(move |x| (y * 320 + x) * 4)).map(|i| p[i] as u64).sum::<u64>();
        let at = |waits, t| middle(&picture(&knot(waits), eye, t));
        assert!(at(false, 0.0) > middle(&picture(&day(0.2, vec![]), eye, 0.0)) * 3 / 2);
        // The top and the bottom of one breath.
        let (up, down) = (std::f32::consts::FRAC_PI_2 / 1.9, 3.0 * std::f32::consts::FRAC_PI_2 / 1.9);
        assert!(at(true, up) > at(true, down) * 11 / 10);
        assert!(at(false, up) < at(false, down) * 11 / 10);
    }

    #[test]
    fn odd_days_and_sizes_draw_without_a_fault() {
        for (w, h) in [(1, 1), (17, 33), (333, 101)] {
            let mut r = River::new(w, h, 500);
            let mut out = vec![0; r.w * r.h * 4];
            for at in [-5000.0, 0.0, 1440.0, 9999.0] {
                for distance in [0.0, 0.7, 60.0] {
                    let d = day(1.0, vec![Moment { at, kind: Kind::Mail, waits: true }]);
                    r.draw(&d, Eye { at, distance, yaw: 9.0, pitch: -7.0 }, 1.0e6, &mut out);
                }
            }
            assert!(out.chunks_exact(4).all(|c| c[3] == 255));
        }
    }

    // Round 4 (#1989): the helper thread for the lower half is a favour, never a need.
    #[test]
    fn a_picture_drawn_on_one_thread_is_the_same_to_the_pixel() {
        let d = day(0.5, vec![Moment { at: 300.0, kind: Kind::Meeting, waits: false }]);
        let eye = Eye::on(360.0);
        let mut out = [vec![0; 320 * 200 * 4], vec![0; 320 * 200 * 4]];
        let mut helped = River::new(320, 200, 12_000);
        let mut alone = River::new(320, 200, 12_000).without_helper();
        helped.draw(&d, eye, 3.0, &mut out[0]);
        alone.draw(&d, eye, 3.0, &mut out[1]);
        assert_eq!(out[0], out[1]);
        assert!(out[0].iter().any(|&b| b > 20), "and it is a picture");
    }

    // #2010: the helper's half of the drawing is counted, so that the brake sees all of a picture.
    #[test]
    fn the_helpers_processor_time_is_told_once_and_only_when_there_was_a_helper() {
        let d = day(0.5, vec![Moment { at: 300.0, kind: Kind::Meeting, waits: false }]);
        let eye = Eye::on(360.0);
        let mut out = vec![0; 640 * 400 * 4];
        let mut helped = River::new(640, 400, 12_000);
        assert_eq!(helped.helper_cpu(), 0.0, "nothing was drawn");
        helped.draw(&d, eye, 3.0, &mut out);
        let told = helped.helper_cpu();
        assert!(told > 0.0 && told < 5.0, "{told}");
        assert_eq!(helped.helper_cpu(), 0.0, "told once");
        let mut alone = River::new(640, 400, 12_000).without_helper();
        alone.draw(&d, eye, 3.0, &mut out);
        assert_eq!(alone.helper_cpu(), 0.0, "drawn on the one thread, its time is that thread's own");
    }
}
