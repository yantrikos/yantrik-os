//! The day as a river of light (#1931, the showcase's second step). A [`Day`] in, pixels out: no window, no clock and
//! no graphics card, so it is the same on every machine and can be tested.
//!
//! Nothing here is decoration that could be read as a fact: the river is as wide and as bright as the day was busy
//! ([`Day::flow`]), a knot is a thing that is in the record, and what lies ahead of now is faint.

const TAU: f32 = std::f32::consts::TAU;
pub mod made;
pub mod record;
pub mod words;

const STRANDS: f32 = 5.0;
/// The number of grains to a pixel the light is measured for: 60,000 on 1280 by 800.
const FULL: f32 = 60_000.0 / (1280.0 * 800.0);
/// Farther from the eye than this along the day, nothing is on the screen or bright enough to see.
const REACH: f32 = 7.5;
/// The day's length in the river's own measure: midnight is at -HALF, the next one at HALF.
const HALF: f32 = 10.0;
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

struct Grain {
    x: f32,
    speed: f32,
    strand: f32,
    out: f32,
    light: f32,
    /// -1 to 1, its own place in a knot.
    lift: f32,
}

struct Knot {
    x: f32,
    at: [f32; 3],
    colour: [f32; 3],
    breath: f32,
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

fn place(minute: f32) -> f32 {
    minute / DAY * 2.0 * HALF - HALF
}

fn bed(x: f32) -> [f32; 3] {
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
fn flow_at(flow: &[f32; 96], x: f32) -> f32 {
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
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Draw the day at `seconds` into `out`, four bytes a pixel, red first, all of it opaque.
    pub fn draw(&mut self, day: &Day, eye: Eye, seconds: f32, out: &mut [u8]) {
        assert_eq!(out.len(), self.w * self.h * 4);
        self.wipe();
        self.scatter(day, eye, seconds);
        self.glow();
        self.develop(out);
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

    fn scatter(&mut self, day: &Day, eye: Eye, t: f32) {
        let (w, h) = (self.w as f32, self.h as f32);
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        let centre = bed(place(eye.at));
        let (sy, cy) = eye.yaw.sin_cos();
        let (sp, cp) = eye.pitch.sin_cos();
        let lens = h * 1.05;
        let now = place(day.now);
        let knot = |m: &Moment| {
            let x = place(m.at);
            Knot { x, at: bed(x), colour: m.kind.colour(), breath: if m.waits { 1.0 + 0.45 * (t * 1.9).sin() } else { 1.0 } }
        };
        let knots: Vec<Knot> = day.moments.iter().map(knot).collect();
        for g in &self.grains {
            let x = (g.x + g.speed * t + HALF).rem_euclid(2.0 * HALF) - HALF;
            if (x - centre[0]).abs() > REACH {
                continue;
            }
            let flow = flow_at(&day.flow, x);
            let past = 1.0 / (1.0 + ((x - now) * 9.0).exp());
            let mut p = bed(x);
            let wide = g.out * (0.36 + flow * 0.87);
            let (s, c) = (g.strand + x * 0.9 + t * 0.10).sin_cos();
            p[1] += s * wide * 0.62;
            p[2] += c * wide;
            // Water: deep blue in the outer strands, pale in the middle.
            let mid = 1.0 - g.out;
            let mut colour = [0.10 + mid * 0.36, 0.34 + mid * 0.40, 0.78 + mid * 0.22];
            // A quiet hour is a thin stream that can be seen, and still far from a busy one.
            let mut light = g.light * self.share * (0.42 + flow * 0.80) * (0.22 + past * 0.78);
            // At now the river is gold for a moment.
            let here = (-((x - now) * 2.6).powi(2)).exp();
            colour = mix(colour, [1.0, 0.76, 0.40], here * 0.85);
            light *= 1.0 + here * 1.6;
            for k in &knots {
                let d = x - k.x;
                if d.abs() > 0.42 {
                    continue;
                }
                let pull = (-(d * 5.2).powi(2)).exp();
                // A bright heart, and two thin rings turning around it.
                let (s, c) = (g.strand * 5.0 + g.x * 61.0 + t * (0.5 + g.speed)).sin_cos();
                let lift = g.lift;
                let to = if lift.abs() < 0.45 {
                    let small = lift * lift * 0.42;
                    [c * small, s * small, (g.x * 173.0).sin() * small]
                } else {
                    let size = 0.20 + g.speed * 0.16;
                    let tilt = if lift > 0.0 { 0.42 } else { -0.95 };
                    [c * size, s * size * tilt, s * size]
                };
                p = mix(p, [k.at[0] + to[0], k.at[1] + to[1], k.at[2] + to[2]], pull);
                colour = mix(colour, k.colour, pull);
                let ahead = 0.45 + past * 0.55;
                light = light * (1.0 - pull) + pull * self.share * k.breath * ahead * (0.34 + g.light * 0.8);
            }
            let (dx, dy, dz) = (p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]);
            let (rx, rz) = (dx * cy - dz * sy, dx * sy + dz * cy);
            let (ry, rz) = (dy * cp - rz * sp, dy * sp + rz * cp);
            let z = rz + eye.distance;
            if z < 0.7 {
                continue;
            }
            let k = lens / z;
            let (px, py) = (w * 0.5 + rx * k, h * 0.42 - ry * k);
            if px < 1.0 || py < 1.0 || px >= w - 2.0 || py >= h - 2.0 {
                continue;
            }
            // How far out of focus, and the haze of distance.
            let off = z - eye.distance;
            let blur = (off.abs() * 0.52 - 0.25).clamp(0.0, 1.0);
            let l = light * (-off.max(0.0) * 0.10).exp() * (5.2 / z).min(2.4);
            let c = [colour[0] * l, colour[1] * l, colour[2] * l, 0.0];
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
                splat(&mut self.soft, qw, qx, qy, c, 0.15 + blur * 0.12);
            }
        }
    }

    fn glow(&mut self) {
        let (qw, qh) = (self.w / 4 + 1, self.h / 4 + 1);
        for (y, row) in self.sharp.chunks_exact(self.w).enumerate() {
            let at = (y / 4) * qw;
            for ((four, q), busy) in row.chunks(4).zip(&mut self.soft[at..at + qw]).zip(&self.busy[at..at + qw]) {
                if *busy {
                    for c in four {
                        for i in 0..4 {
                            q[i] += c[i] * 0.022;
                        }
                    }
                }
            }
        }
        for _ in 0..2 {
            smooth(&self.soft, &mut self.spare, qw, qh);
            smooth(&self.spare, &mut self.soft, qw, qh);
        }
        for y in 0..qh {
            let deep = (y * 4) as f32 / self.h as f32 - WATER;
            // The night behind it, a little lighter where the water begins.
            let lift = (-(deep * 4.2).powi(2)).exp();
            let sky = [0.0012 + 0.0046 * lift, 0.0022 + 0.0074 * lift, 0.0058 + 0.0150 * lift, 0.0];
            // Still, dark water: the glow again, upside down and fainter the deeper it is.
            let from = ((WATER - deep.max(0.0)) * self.h as f32 * 0.25).max(0.0);
            let (above, f) = ((from as usize).min(qh - 1), from.fract());
            let much = if deep > 0.0 { 0.42 * (1.0 - deep * 2.1).max(0.0) } else { 0.0 };
            let (a, b) = (&self.soft[above * qw..][..qw], &self.soft[(above + 1).min(qh - 1) * qw..][..qw]);
            let own = &self.soft[y * qw..][..qw];
            for (x, (lit, shown)) in self.lit[y * qw..][..qw].iter_mut().zip(&mut self.shown[y * qw..][..qw]).enumerate() {
                for i in 0..4 {
                    lit[i] = own[x][i] + sky[i] + (a[x][i] + (b[x][i] - a[x][i]) * f) * much;
                }
                for i in 0..3 {
                    shown[i] = (tone(&self.shade, lit[i]) * ONE as f32) as i32;
                }
            }
        }
    }

    /// In two halves, one on a thread of its own.
    fn develop(&self, out: &mut [u8]) {
        let top = self.h / 2;
        let (a, b) = out.split_at_mut(top * self.w * 4);
        std::thread::scope(|s| {
            s.spawn(|| self.rows(0, a));
            self.rows(top, b);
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

fn mix(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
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
}
