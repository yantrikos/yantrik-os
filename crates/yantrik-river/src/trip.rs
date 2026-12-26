//! A trip, as a place (#1985, part 1b): one land seen from above at night. Each place is a city of lights, the days are a
//! river that runs from one to the next, and what the person has for the trip stands over the day it belongs to as a
//! small lantern, gold for a note, pale for a file or a booking.
//!
//! A [`Trip`] is only what it was handed: how many days each place has, and where on the way each lantern stands. It
//! invents no place, no day and no word. Everything here is a pure function of that, the grain and the time; the
//! numbers are those of `docs/become/night_repo.py`, the picture this is meant to be.

use crate::look::{hash, Frame, Want};
use crate::{mix, Grain};
use std::sync::Arc;

const TAU: f32 = std::f32::consts::TAU;
/// The most places the land holds, and the most lanterns.
pub const MOST_PLACES: usize = 7;
pub const MOST_THINGS: usize = 24;
/// The most days a place can show; more are as many.
const MOST_DAYS: f32 = 14.0;

const BLUE: [f32; 3] = [92.0 / 255.0, 150.0 / 255.0, 214.0 / 255.0];
const PALE: [f32; 3] = [190.0 / 255.0, 222.0 / 255.0, 246.0 / 255.0];
const GOLD: [f32; 3] = [1.0, 196.0 / 255.0, 116.0 / 255.0];

/// The camera of the sketch: up in the air, looking down at the land, in the units of the sketch. The picture is 800
/// high there; the lens grows with the picture.
const CAM_H: f32 = 3.0;
const PITCH: f32 = 0.46;
const LENS: f32 = 860.0;
/// Where the horizon is drawn, as a fraction of the picture's height.
pub(crate) const HORIZON: f32 = 0.115;
/// What one grain carries, so that the land is as bright as the sketch for the grains there are to a pixel.
const LIGHT: f32 = 0.060;

/// What the person has for a trip: a note or a file, at its moment on the way (0 at the first day, 1 at the last).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing {
    pub at: f32,
    /// A note is gold; a file or a booking is pale.
    pub note: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trip {
    days: Vec<f32>,
    things: Vec<Thing>,
    /// Where each lantern stands, and how high: the moment it was given, moved aside from the ones that would be one blob with it.
    lamps: Vec<Lamp>,
    land: Arc<Land>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Lamp {
    at: f32,
    /// 0 to 3: how many steps higher than its neighbours' lowest.
    tier: u8,
}

/// Lanterns closer than this along the way (0 to 1) are moved apart.
const APART: f32 = 0.03;
/// Where a lantern at `place` hangs on the way, when it is `within` (0 to 1) its days: over the place itself, and not so far to
/// either side that it is nearer another place. The picture's own place, as `Trip::along` has it: the days of a place and the
/// days of a calendar are not the same count (Home and the first place share a day).
pub fn moment_at(days: &[f32], place: usize, within: f32) -> f32 {
    let t = Trip::new(days.to_vec(), vec![]);
    if place >= t.places() {
        return 0.0;
    }
    let within = if within.is_finite() { within.clamp(0.0, 1.0) } else { 0.5 };
    let reach = if t.places() > 1 { 0.30 / (t.places() - 1) as f32 } else { 0.15 };
    (t.along(place) + (within - 0.5) * 2.0 * reach).clamp(0.0, 1.0)
}

/// The places of the lanterns: those that would stand in one blob stand apart along the way, and at different heights.
fn spread(things: &[Thing]) -> Vec<Lamp> {
    let mut order: Vec<usize> = (0..things.len()).collect();
    order.sort_by(|a, b| things[*a].at.total_cmp(&things[*b].at).then(a.cmp(b)));
    let mut lamps = vec![Lamp { at: 0.0, tier: 0 }; things.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && things[order[j]].at - things[order[j - 1]].at < APART {
            j += 1;
        }
        let m = j - i;
        let mean = order[i..j].iter().map(|k| things[*k].at).sum::<f32>() / m as f32;
        // Room for all of them inside 0 to 1 even at the ends of the way.
        let step = if m > 1 { 0.05f32.min(0.95 / (m as f32 - 1.0)) } else { 0.0 };
        let first = (mean - step * (m as f32 - 1.0) / 2.0).clamp(0.0, 1.0 - step * (m as f32 - 1.0));
        for (n, k) in order[i..j].iter().enumerate() {
            lamps[*k] = Lamp { at: if m > 1 { first + step * n as f32 } else { things[*k].at }, tier: if m > 1 { [0, 2, 1, 3][n % 4] } else { 0 } };
        }
        i = j;
    }
    lamps
}

/// Where a city or a lantern is on the picture, in pixels, and how big: its radius there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// How much the eye is over it, 0 to 1: the one that is brighter, and whose lanterns are nearer.
    pub near: f32,
}

/// What a picture of the trip shows where, for the names that are put on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Looks {
    pub cities: Vec<Spot>,
    pub lamps: Vec<Spot>,
    /// The river's middle line, in pixels, from the first place to the last.
    pub path: Vec<[f32; 2]>,
}

impl Trip {
    /// A trip of `days` (one number for each place, in order: how many days there) and its lanterns. Places beyond the
    /// seventh and lanterns beyond the twenty-fourth are not drawn; a number that is not one is a day.
    pub fn new(days: Vec<f32>, things: Vec<Thing>) -> Trip {
        let days: Vec<f32> = days.into_iter().take(MOST_PLACES).map(|d| if d.is_finite() { d.clamp(1.0, MOST_DAYS) } else { 1.0 }).collect();
        let things: Vec<Thing> = if days.is_empty() {
            vec![]
        } else {
            things.into_iter().take(MOST_THINGS).map(|t| Thing { at: if t.at.is_finite() { t.at.clamp(0.0, 1.0) } else { 0.0 }, note: t.note }).collect()
        };
        let land = Arc::new(Land::new(&days));
        let lamps = spread(&things);
        Trip { days, things, lamps, land }
    }

    pub fn places(&self) -> usize {
        self.days.len()
    }

    pub fn things(&self) -> usize {
        self.things.len()
    }

    pub fn days(&self) -> &[f32] {
        &self.days
    }

    /// The thing `k`.
    pub fn thing(&self, k: usize) -> Thing {
        self.things[k]
    }

    /// How many steps up lantern `k` stands, 0 to 3: those at one place are at different heights.
    pub fn lamp_tier(&self, k: usize) -> u8 {
        self.lamps[k].tier
    }

    /// Where on the way lantern `k` stands, 0 to 1: its moment, or a little aside from it when others hang at the same place.
    pub fn lamp_at(&self, k: usize) -> f32 {
        self.lamps[k].at
    }

    /// Where place `i` stands on the ground: across and away from the eye.
    pub fn ground(&self, i: usize) -> [f32; 2] {
        self.land.ground[i]
    }

    /// How far out the lights of place `i` go, on the ground.
    pub fn radius(&self, i: usize) -> f32 {
        self.land.radius[i]
    }

    /// How far along the trip place `i` is, 0 to 1: the eye at that fraction of its range is over it.
    pub fn along(&self, i: usize) -> f32 {
        self.land.along[i]
    }

    /// Which place is nearest to a point along the trip, 0 to 1.
    pub fn nearest(&self, along: f32) -> Option<usize> {
        (0..self.places()).min_by(|a, b| (self.land.along[*a] - along).abs().total_cmp(&(self.land.along[*b] - along).abs()))
    }

    /// Where the cities and lanterns are on a picture `w` by `h` seen with the eye at `eye` at time `t`.
    pub fn looks(&self, w: usize, h: usize, eye: crate::Eye, t: f32) -> Looks {
        let v = View::new(self, w as f32, h as f32, eye, t);
        let spot = |p: [f32; 3], r: f32, near: f32| {
            let (x, y, z) = v.project(p);
            Spot { x, y, size: r * v.lens / z, near }
        };
        let cities = (0..self.places()).map(|i| spot([self.land.ground[i][0], 0.0, self.land.ground[i][1]], self.land.radius[i], v.focus.near(self.land.along[i], CITY_REACH))).collect();
        let lamps = (0..self.things()).map(|k| spot(self.lamp(k, &v.focus, 0.0), LAMP_R, v.focus.near(self.lamps[k].at, LAMP_REACH))).collect();
        let path = self.land.path.iter().map(|p| {
            let (x, y, _) = v.project([p[0], 0.0, p[1]]);
            [x, y]
        });
        Looks { cities, lamps, path: path.collect() }
    }

    /// Where lantern `k`'s light is: over the way at its moment, nearer the eye and a little higher when the eye is there.
    fn lamp(&self, k: usize, focus: &Focus, breath: f32) -> [f32; 3] {
        let lamp = self.lamps[k];
        let (q, _) = self.land.at(lamp.at);
        let near = focus.near(lamp.at, LAMP_REACH);
        let hgt = 0.30 + 0.10 * (lamp.at * 40.0).sin() + 0.15 * f32::from(lamp.tier) + 0.07 * near + 0.004 * breath;
        [q[0], hgt, q[1] - 0.60 * near]
    }

    /// What grain `i` of `n` wants, and how far down the way (0 near, 1 far) it ends up, for the order they land in.
    pub(crate) fn want(&self, i: usize, n: usize, g: &Grain, f: &Frame) -> (Want, f32) {
        // The camera is the same for every grain of a picture: made once for the picture, not for each of twenty thousand grains.
        let v = f.view_for(self as *const Trip as usize, || View::new(self, f.w, f.h, f.eye, f.t));
        let u = (i as f32 + 0.5) / n.max(1) as f32;
        let place = |p: [f32; 3], light: f32, colour: [f32; 3], halo: f32| {
            let (x, y, z) = v.project(p);
            let air = (-(z - 3.0).max(0.0) * 0.13).exp();
            (Want { at: f.world(x, y, 0.0), colour, light: light * air * LIGHT * f.share, halo }, ((z - 2.0) / 8.0).clamp(0.0, 1.0))
        };
        let b = &self.land.bounds(self.things.len());
        if u < b.river {
            return self.river(i, g, f, &v, place);
        }
        if u < b.stars {
            // A few stars over the horizon: fixed on the picture, and they twinkle.
            let (x, y) = (hash(i, 61) * f.w, hash(i, 62).powf(1.5) * f.h * HORIZON * 0.95);
            let tw = 0.8 + 0.2 * (f.t * (0.5 + hash(i, 63)) + hash(i, 64) * TAU).sin();
            let light = (0.12 + 0.5 * hash(i, 65)) * tw * LIGHT * f.share * 1.6;
            return (Want { at: f.world(x, y, 0.0), colour: [0.78, 0.86, 1.0], light, halo: 0.0 }, 1.0);
        }
        if u < b.land {
            let (gx, gz) = ((hash(i, 66) * 2.0 - 1.0) * 6.0, 1.2 + (-(hash(i, 67) * hash(i, 68)).max(1e-4).ln() * 2.9).min(14.0));
            let lit = (gx * 2.1).sin() * (gz * 1.3).cos() + gauss(i, 69) * 0.5 > 0.1;
            let colour = mix(BLUE, GOLD, 0.15);
            return place([gx, 0.0, gz], if lit { 0.12 } else { 0.04 }, [colour[0] * 0.8, colour[1] * 0.8, colour[2] * 0.8], 0.0);
        }
        if u < b.lamps {
            return self.lantern(i, u - b.land, b.lamps - b.land, f, &v, place);
        }
        self.city(i, u - b.lamps, 1.0 - b.lamps, f, &v, place)
    }

    fn river(&self, i: usize, g: &Grain, f: &Frame, v: &View, place: impl Fn([f32; 3], f32, [f32; 3], f32) -> (Want, f32)) -> (Want, f32) {
        let land = &self.land;
        if land.path.len() < 2 {
            return place([0.0, 0.0, 0.0], 0.0, BLUE, 0.0);
        }
        // Along the way, slowly, the way the trip goes. Beyond its ends it is dark, so nothing is seen to jump.
        let s = f.lap(hash(i, 21), g.speed * 0.16);
        let (p, d) = land.at(s);
        let load = land.load(s);
        let wide = 0.035 + 0.05 * load;
        let off = gauss(i, 22) * wide;
        let near = (-(off / wide).powi(2)).exp();
        let colour = mix(BLUE, PALE, near * 0.7);
        let at = [p[0] - d[1] * off, gauss(i, 23) * 0.008, p[1] + d[0] * off];
        let light = (0.30 + 0.70 * near) * ends(s) * 1.25 * (0.75 + 0.25 * g.light.min(1.6));
        let _ = v;
        place(at, light, colour, 0.0)
    }

    fn lantern(&self, i: usize, u: f32, span: f32, f: &Frame, v: &View, place: impl Fn([f32; 3], f32, [f32; 3], f32) -> (Want, f32)) -> (Want, f32) {
        let count = self.things.len().max(1);
        let (k, within) = (((u / span) * count as f32) as usize, ((u / span) * count as f32).fract());
        let k = k.min(count - 1);
        let th = self.things[k];
        let p = self.lamp(k, &v.focus, (f.t * 1.1 + k as f32 * 1.7).sin());
        let near = v.focus.near(self.lamps[k].at, LAMP_REACH);
        let colour = if th.note { GOLD } else { PALE };
        let breath = 1.0 + 0.20 * (f.t * 1.1 + k as f32 * 1.7).sin();
        if within < 0.78 {
            // The light itself: a small cluster.
            let at = [p[0] + gauss(i, 41) * 0.006, p[1] + gauss(i, 42) * 0.006, p[2] + gauss(i, 43) * 0.006];
            place(at, 1.1 * breath * (1.0 + 0.5 * near), colour, 0.0)
        } else {
            // The thin thread of light it stands on.
            let y = 0.02 + hash(i, 44) * (p[1] - 0.05).max(0.0);
            let at = [p[0] + gauss(i, 45) * 0.002, y, p[2] + gauss(i, 46) * 0.002 + 0.60 * near * (y / p[1].max(0.05))];
            place(at, 0.40 * (1.0 + 0.4 * near), [BLUE[0] * 1.1, BLUE[1] * 1.1, BLUE[2] * 1.1], 0.0)
        }
    }

    fn city(&self, i: usize, u: f32, span: f32, f: &Frame, v: &View, place: impl Fn([f32; 3], f32, [f32; 3], f32) -> (Want, f32)) -> (Want, f32) {
        let land = &self.land;
        let Some(j) = land.place_of(u / span.max(1e-6)) else { return place([0.0, 0.0, 0.0], 0.0, BLUE, 0.0) };
        let (cx, cz) = (land.ground[j][0], land.ground[j][1]);
        let r = land.radius[j];
        let th = hash(j, 91) * std::f32::consts::PI;
        let rad = gauss(i, 31).abs() * 0.50 * r;
        let ang = hash(i, 32) * TAU;
        let (mut a, mut b) = (rad * ang.cos(), rad * ang.sin());
        let block = r * 0.17;
        let (street, which) = (hash(i, 33) < 0.82, hash(i, 34) < 0.5);
        // The streets bend as they go: a block's width, as slow waves.
        let bend = hash(j, 92) * TAU;
        if street && which {
            a = (a / block).round() * block + gauss(i, 35) * block * 0.05 + 0.28 * block * (b / (block * 3.0) + bend).sin();
        } else if street {
            b = (b / block).round() * block + gauss(i, 35) * block * 0.05 + 0.28 * block * (a / (block * 3.0) + bend * 1.7).sin();
        }
        // A few long roads, bent, going out from the middle: they do not meet in one point.
        let main = hash(i, 36) < 0.16;
        if main {
            let k = (hash(i, 37) * 5.0).floor();
            let len = gauss(i, 38).abs() * r * 0.85;
            let turn = (hash(j, 93) - 0.5) * 1.5 + 0.35 * (len / r * 3.0 + k * 2.0).sin();
            let dir = k * TAU / 5.0 + 0.3 + hash(j, 94) + turn * (len / r);
            a = len * dir.cos();
            b = len * dir.sin();
        }
        a += 0.10 * b * b / r;
        let (x, z) = (a * th.cos() - b * th.sin(), a * th.sin() + b * th.cos());
        let core = (-((a.hypot(b)) / (r * 0.36)).powi(2)).exp();
        let warm = 0.20 + 0.70 * (self.days[j] / 5.0).min(1.0);
        let w = (warm * 0.75 + core * 0.5 + gauss(i, 39) * 0.22).clamp(0.0, 1.0);
        let colour = mix(PALE, GOLD, w);
        let under = v.focus.near(land.along[j], CITY_REACH);
        let twinkle = 1.0 + 0.10 * (f.t * (0.4 + hash(i, 40)) + hash(i, 47) * TAU).sin();
        let light = (0.56 + 0.50 * core + if main { 0.26 } else { 0.0 }) * (1.0 + 0.7 * under) * twinkle;
        place([cx + x, gauss(i, 48).abs() * 0.012, cz + z * 0.95], light, colour, 0.0)
    }
}

/// The height and the size of a lantern's light, on the ground.
const LAMP_R: f32 = 0.035;
/// How far along the trip (0 to 1) a city or a lantern is under the eye.
const CITY_REACH: f32 = 0.14;
const LAMP_REACH: f32 = 0.10;

/// A number around 0 with a spread of 1, always the same for the same grain and salt.
fn gauss(i: usize, salt: u32) -> f32 {
    (hash(i, salt) + hash(i, salt + 1000) + hash(i, salt + 2000) + hash(i, salt + 3000) - 2.0) * 1.732
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A grain that runs off the end of the way comes round to the start: it is dark at both ends.
fn ends(u: f32) -> f32 {
    smooth(u / 0.03) * smooth((1.0 - u) / 0.03)
}

/// Where the eye is along the trip, 0 to 1, and what is under it.
#[derive(Clone, Copy)]
struct Focus {
    at: f32,
}

impl Focus {
    /// 1 at `at`, falling to 0 over `reach`: how much a thing at `along` is under the eye.
    fn near(&self, along: f32, reach: f32) -> f32 {
        (-((self.at - along) / reach).powi(2)).exp()
    }
}

/// The camera, for one picture: up in the air over the land, drifting a little, and going along the trip with the eye.
#[derive(Clone, Copy)]
pub(crate) struct View {
    w: f32,
    h: f32,
    lens: f32,
    cam: [f32; 2],
    yaw: (f32, f32),
    pitch: (f32, f32),
    focus: Focus,
}

impl View {
    fn new(trip: &Trip, w: f32, h: f32, eye: crate::Eye, t: f32) -> View {
        let at = if eye.at.is_finite() { (eye.at / 1439.0).clamp(0.0, 1.0) } else { 0.0 };
        let t = if t.is_finite() { t % 6000.0 } else { 0.0 };
        // At the first day the camera is where the sketch has it; it goes along with the eye, and drifts a little by itself:
        // never more than a few degrees, and never round.
        let (p, _) = if trip.land.path.len() >= 2 { trip.land.at(at) } else { ([0.0, 0.0], [1.0, 0.0]) };
        let (p0, _) = if trip.land.path.len() >= 2 { trip.land.at(0.0) } else { ([0.0, 0.0], [1.0, 0.0]) };
        let cam = [(p[0] - p0[0]) * 0.45 + 0.20 * (t * 0.13).sin(), ((p[1] - p0[1]) * 0.25).clamp(0.0, 1.2) + 0.12 * (t * 0.09 + 1.0).sin()];
        let yaw = 0.025 * (t * 0.07).sin();
        let pitch = PITCH + 0.012 * (t * 0.05 + 2.0).sin();
        View { w, h, lens: LENS * h / 800.0, cam, yaw: yaw.sin_cos(), pitch: pitch.sin_cos(), focus: Focus { at } }
    }

    /// The ground (across, up, away) on the picture: x and y, and how far away it is in the camera's measure.
    fn project(&self, p: [f32; 3]) -> (f32, f32, f32) {
        let (sy, cy) = self.yaw;
        let (s, c) = self.pitch;
        let (dx, dz) = (p[0] - self.cam[0], p[2] - self.cam[1]);
        let (x, z) = (dx * cy - dz * sy, dx * sy + dz * cy);
        let (yy, zz) = (p[1] - CAM_H, z + 1.2);
        let (up, away) = (yy * c + zz * s, (-yy * s + zz * c).max(0.05));
        (self.w * 0.5 + self.lens * x / away, self.h * 0.40 - self.lens * up / away, away)
    }
}

/// The land: where the way goes, where each place stands, how big, and how the grains are shared among them.
#[derive(Clone, Debug, PartialEq)]
struct Land {
    /// The river's middle line on the ground (across, away), and how far along it each point is, 0 to 1.
    path: Vec<[f32; 2]>,
    arc: Vec<f32>,
    ground: Vec<[f32; 2]>,
    radius: Vec<f32>,
    along: Vec<f32>,
    /// How many grains each place has, as a running share from 0 to 1.
    share: Vec<f32>,
    load: Vec<f32>,
}

/// How the grains are shared out, as running shares from 0 to 1: the river, the stars, the dark land, the lanterns.
struct Bounds {
    river: f32,
    stars: f32,
    land: f32,
    lamps: f32,
}

/// The way of the sketch, near on the left, winding away to the far return: the places stand on it.
const TRAIL: [[f32; 2]; 5] = [[-2.05, 2.0], [-0.35, 3.9], [1.75, 3.0], [2.6, 5.6], [-1.5, 7.6]];

fn spline(p: &[[f32; 2]], steps: usize) -> Vec<[f32; 2]> {
    let n = p.len();
    let at = |k: isize| -> [f32; 2] {
        if k < 0 {
            [2.0 * p[0][0] - p[1][0], 2.0 * p[0][1] - p[1][1]]
        } else if k as usize >= n {
            [2.0 * p[n - 1][0] - p[n - 2][0], 2.0 * p[n - 1][1] - p[n - 2][1]]
        } else {
            p[k as usize]
        }
    };
    let mut out = vec![];
    for i in 0..n - 1 {
        let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let m = |k: usize| 0.5 * (2.0 * b[k] + (-a[k] + c[k]) * t + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * t * t + (-a[k] + 3.0 * b[k] - 3.0 * c[k] + d[k]) * t * t * t);
            out.push([m(0), m(1)]);
        }
    }
    out.push(p[n - 1]);
    out
}

fn arcs(p: &[[f32; 2]]) -> Vec<f32> {
    let mut cum = vec![0.0f32];
    for w in p.windows(2) {
        cum.push(cum.last().copied().unwrap_or(0.0) + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
    }
    let total = cum.last().copied().unwrap_or(0.0).max(1e-6);
    cum.iter().map(|c| c / total).collect()
}

/// The point at arc `s` (0 to 1) of a line, and the way it runs there.
fn along_line(p: &[[f32; 2]], arc: &[f32], s: f32) -> ([f32; 2], [f32; 2]) {
    let s = if s.is_finite() { s.clamp(0.0, 1.0) } else { 0.0 };
    let k = arc.partition_point(|a| *a <= s).clamp(1, p.len() - 1);
    let (a, b) = (p[k - 1], p[k]);
    let f = if arc[k] > arc[k - 1] { ((s - arc[k - 1]) / (arc[k] - arc[k - 1])).clamp(0.0, 1.0) } else { 0.0 };
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0].hypot(d[1]).max(1e-6);
    ([a[0] + d[0] * f, a[1] + d[1] * f], [d[0] / l, d[1] / l])
}

impl Land {
    fn new(days: &[f32]) -> Land {
        let n = days.len();
        let trail = spline(&TRAIL, 40);
        let tarc = arcs(&trail);
        // Where on the sketch's way each place stands, and which part of it is the river: all of it, or for one place a
        // stretch around it.
        let (a0, a1, at): (f32, f32, Vec<f32>) = match n {
            0 => (0.0, 1.0, vec![]),
            1 => (0.04, 0.36, vec![0.2]),
            _ => (0.0, 1.0, (0..n).map(|i| i as f32 / (n - 1) as f32).collect()),
        };
        let path: Vec<[f32; 2]> = (0..=160).map(|k| along_line(&trail, &tarc, a0 + (a1 - a0) * k as f32 / 160.0).0).collect();
        let arc = arcs(&path);
        let ground: Vec<[f32; 2]> = at.iter().map(|s| along_line(&trail, &tarc, *s).0).collect();
        let along: Vec<f32> = at.iter().map(|s| ((s - a0) / (a1 - a0)).clamp(0.0, 1.0)).collect();
        // A place is larger with more days, and never so large that it is on another: at most a little under half the way
        // to the nearest.
        let radius: Vec<f32> = (0..n)
            .map(|i| {
                let own = 0.20 + 0.24 * days[i].powf(0.62);
                let room = (0..n).filter(|j| *j != i).map(|j| (ground[i][0] - ground[j][0]).hypot(ground[i][1] - ground[j][1])).fold(f32::MAX, f32::min);
                own.min(0.45 * room)
            })
            .collect();
        let weight: Vec<f32> = days.iter().map(|d| 620.0 + 800.0 * d.powf(0.8)).collect();
        let total: f32 = weight.iter().sum::<f32>().max(1.0);
        let mut run = 0.0;
        let share = weight.iter().map(|w| { run += w / total; run }).collect();
        let most = days.iter().cloned().fold(1.0, f32::max);
        let load = days.iter().map(|d| d / most).collect();
        Land { path, arc, ground, radius, along, share, load }
    }

    fn at(&self, s: f32) -> ([f32; 2], [f32; 2]) {
        along_line(&self.path, &self.arc, s)
    }

    /// How full the days are at `s` along the way, 0 to 1: between one place's and the next's.
    fn load(&self, s: f32) -> f32 {
        let n = self.load.len();
        if n == 0 {
            return 0.0;
        }
        let k = self.along.partition_point(|a| *a <= s);
        if k == 0 {
            return self.load[0];
        }
        if k >= n {
            return self.load[n - 1];
        }
        let f = smooth((s - self.along[k - 1]) / (self.along[k] - self.along[k - 1]).max(1e-6));
        self.load[k - 1] + (self.load[k] - self.load[k - 1]) * f
    }

    fn place_of(&self, u: f32) -> Option<usize> {
        if self.share.is_empty() {
            return None;
        }
        Some(self.share.partition_point(|s| *s <= u).min(self.share.len() - 1))
    }

    fn bounds(&self, things: usize) -> Bounds {
        let river = if self.path.len() >= 2 && !self.ground.is_empty() { 0.25 } else { 0.0 };
        let stars = river + 0.008;
        let ground = if self.ground.is_empty() { 1.0 } else { stars + 0.12 };
        let lamps = ground + (things as f32 * 0.0135).min(0.18).min(if self.ground.is_empty() { 0.0 } else { 1.0 });
        Bounds { river, stars, land: ground, lamps }
    }
}

/// The night behind a land, as light: the dark ground, a little lighter nearer the eye, and a band at the horizon. `y` is
/// how far down the picture, 0 to 1.
pub(crate) fn night(y: f32) -> [f32; 3] {
    let ground = |a: f32, b: f32| a + (b - a) * y;
    let hy = (y - HORIZON) * 800.0;
    let band = if hy < 0.0 { (-(hy / 70.0).powi(2)).exp() } else { (-(hy / 16.0).powi(2)).exp() } * 0.8 + (-hy.abs() / 2.2).exp() * 0.5;
    let shown = [ground(7.0, 14.0) + band * 9.0, ground(11.0, 20.0) + band * 17.0, ground(19.0, 34.0) + band * 31.0];
    shown.map(|p| {
        let p = (p * 1.43 / 254.0).clamp(0.0, 0.98);
        -(1.0 - p * p).ln() / 1.35
    })
}
