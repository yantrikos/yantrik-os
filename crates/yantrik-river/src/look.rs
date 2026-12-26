//! What a grain wants before the lens: the place in the world, the colour, how much light it carries, and a little of
//! the soft halo around it. The river's rule is here, moved out of the drawing so that other forms can sit beside it.

use crate::{bed, flow_at, mix, place, Day, Eye, Grain, Moment, HALF, REACH};

/// Where a grain wants to be, in the world the lens looks at, and what it shows there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub at: [f32; 3],
    pub colour: [f32; 3],
    /// What it carries, before the lens: more when there are fewer grains to a pixel.
    pub light: f32,
    /// More of the same light spread over sixteen times the area: 0 for the river.
    pub halo: f32,
}

impl Want {
    pub fn lit(self, f: f32) -> Want {
        Want { light: self.light * f, ..self }
    }
}

/// A number from 0 to 1 that is always the same for the same grain and salt.
pub(crate) fn hash(i: usize, salt: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e37_79b1) ^ salt.wrapping_mul(0x85eb_ca6b).wrapping_add(0x27d4_eb2f);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

struct Knot {
    x: f32,
    at: [f32; 3],
    colour: [f32; 3],
    breath: f32,
}

/// Everything one picture needs to know that is the same for every grain.
pub(crate) struct Frame<'a> {
    pub w: f32,
    pub h: f32,
    pub eye: Eye,
    pub t: f32,
    pub share: f32,
    /// Grains too far along the day to be seen are not worked out: only while the picture is the river at rest.
    pub reach: bool,
    /// While the light is changing: the time the change began. Grains then run on without coming round to the start of
    /// their way, so what is blended with never jumps; they come round when it is over, in the dark.
    pub began: Option<f32>,
    pub day: &'a Day,
    centre: [f32; 3],
    sin_cos_yaw: (f32, f32),
    sin_cos_pitch: (f32, f32),
    lens: f32,
    now: f32,
    knots: Vec<Knot>,
    /// The camera of each trip this picture shows (at most the one it leaves and the one it goes to), made once: see [`Frame::view_for`].
    views: std::cell::RefCell<Vec<(usize, crate::trip::View)>>,
}

impl<'a> Frame<'a> {
    pub fn new(size: (usize, usize), share: f32, reach: bool, began: Option<f32>, day: &'a Day, eye: Eye, t: f32) -> Frame<'a> {
        let knot = |m: &Moment| {
            let x = place(m.at);
            Knot { x, at: bed(x), colour: m.kind.colour(), breath: if m.waits { 1.0 + 0.45 * (t * 1.9).sin() } else { 1.0 } }
        };
        Frame {
            w: size.0 as f32,
            h: size.1 as f32,
            eye,
            t,
            share,
            reach,
            began,
            day,
            centre: bed(place(eye.at)),
            sin_cos_yaw: eye.yaw.sin_cos(),
            sin_cos_pitch: eye.pitch.sin_cos(),
            lens: size.1 as f32 * 1.05,
            now: place(day.now),
            knots: day.moments.iter().map(knot).collect(),
            views: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// The camera of the trip `key` names (its address), made by `make` the first time this picture asks and kept for the rest.
    pub fn view_for(&self, key: usize, make: impl FnOnce() -> crate::trip::View) -> crate::trip::View {
        if let Some((_, v)) = self.views.borrow().iter().find(|(k, _)| *k == key) {
            return *v;
        }
        let v = make();
        self.views.borrow_mut().push((key, v));
        v
    }

    /// Where the lens puts a place in the world: x and y on the picture, and how far in front of the eye it is.
    pub fn lens(&self, p: [f32; 3]) -> (f32, f32, f32) {
        let (sy, cy) = self.sin_cos_yaw;
        let (sp, cp) = self.sin_cos_pitch;
        let c = self.centre;
        let (dx, dy, dz) = (p[0] - c[0], p[1] - c[1], p[2] - c[2]);
        let (rx, rz) = (dx * cy - dz * sy, dx * sy + dz * cy);
        let (ry, rz) = (dy * cp - rz * sp, dy * sp + rz * cp);
        let z = rz + self.eye.distance;
        let k = self.lens / z;
        (self.w * 0.5 + rx * k, self.h * 0.42 - ry * k, z)
    }

    /// The same as [`Frame::lens`], but never nearer the eye than the lens can use: for a grain that is in flight.
    pub fn lens_safe(&self, p: [f32; 3]) -> (f32, f32, f32) {
        let (sy, cy) = self.sin_cos_yaw;
        let (sp, cp) = self.sin_cos_pitch;
        let c = self.centre;
        let (dx, dy, dz) = (p[0] - c[0], p[1] - c[1], p[2] - c[2]);
        let (rx, rz) = (dx * cy - dz * sy, dx * sy + dz * cy);
        let (ry, rz) = (dy * cp - rz * sp, dy * sp + rz * cp);
        let z = (rz + self.eye.distance).max(0.7);
        let k = self.lens / z;
        (self.w * 0.5 + rx * k, self.h * 0.42 - ry * k, z)
    }

    /// The place in the world that the lens shows at (`x`, `y`) on the picture, `depth` in front of (negative) or
    /// behind (positive) the plane that is in focus. The other way round from [`Frame::lens`].
    pub fn world(&self, x: f32, y: f32, depth: f32) -> [f32; 3] {
        let (sy, cy) = self.sin_cos_yaw;
        let (sp, cp) = self.sin_cos_pitch;
        let z = (self.eye.distance + depth).max(0.7);
        let k = self.lens / z;
        let (rx, ry, rz) = ((x - self.w * 0.5) / k, (self.h * 0.42 - y) / k, z - self.eye.distance);
        let (dy, rz0) = (ry * cp + rz * sp, -ry * sp + rz * cp);
        let (dx, dz) = (rx * cy + rz0 * sy, -rx * sy + rz0 * cy);
        [self.centre[0] + dx, self.centre[1] + dy, self.centre[2] + dz]
    }

    /// Where the grain is along the day.
    pub fn river_x(&self, g: &Grain) -> f32 {
        match self.began {
            None => (g.x + g.speed * self.t + HALF).rem_euclid(2.0 * HALF) - HALF,
            Some(t0) => (g.x + g.speed * t0 + HALF).rem_euclid(2.0 * HALF) - HALF + g.speed * (self.t - t0),
        }
    }

    /// How far a grain has run along a way of length 1 at `rate` a second from `start`: round to the start when it gets
    /// to the end, unless the light is changing (see `began`), when it runs on and is dark beyond the end.
    pub fn lap(&self, start: f32, rate: f32) -> f32 {
        match self.began {
            None => (start + rate * self.t).rem_euclid(1.0),
            Some(t0) => (start + rate * t0).rem_euclid(1.0) + rate * (self.t - t0),
        }
    }

    /// The river's own rule for a grain: where the water has it, what colour and how bright. `None` when it is too far
    /// along the day to be seen and this picture is the river at rest.
    pub fn river(&self, g: &Grain) -> Option<Want> {
        let t = self.t;
        let x = self.river_x(g);
        if self.reach && (x - self.centre[0]).abs() > REACH {
            return None;
        }
        let day = self.day;
        let now = self.now;
        let flow = flow_at(&day.flow, x);
        let past = 1.0 / (1.0 + ((x - now) * 9.0).exp());
        let mut p = bed(x);
        let wide = g.out * (0.36 + flow * 0.87);
        let (s, c) = (g.strand + x * 0.9 + t * 0.10).sin_cos();
        p[1] += s * wide * 0.62;
        p[2] += c * wide;
        // Water: deep blue in the outer strands, pale in the middle.
        let mut colour = water(g);
        // A quiet hour is a thin stream that can be seen, and still far from a busy one.
        let mut light = g.light * self.share * (0.42 + flow * 0.80) * (0.22 + past * 0.78);
        // At now the river is gold for a moment.
        let here = (-((x - now) * 2.6).powi(2)).exp();
        colour = mix(colour, [1.0, 0.76, 0.40], here * 0.85);
        light *= 1.0 + here * 1.6;
        for k in &self.knots {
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
        Some(Want { at: p, colour, light, halo: 0.0 })
    }
}

/// The water's colour for a grain: deep blue in the outer strands, pale in the middle. Every form borrows it, so the
/// light stays the river's own.
pub(crate) fn water(g: &Grain) -> [f32; 3] {
    let mid = 1.0 - g.out;
    [0.10 + mid * 0.36, 0.34 + mid * 0.40, 0.78 + mid * 0.22]
}

/// The way the river runs at a place along the day, as a unit vector.
pub(crate) fn tangent(x: f32) -> [f32; 3] {
    let d = [1.0, 0.55 * 0.62 * (x * 0.55).cos() + 1.3 * 0.16 * (x * 1.3 + 1.0).cos(), -0.42 * 1.1 * (x * 0.42).sin()];
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    [d[0] / n, d[1] / n, d[2] / n]
}
