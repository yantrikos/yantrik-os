//! Forms: where each grain wants to be, how big, how warm and how bright, for the shapes the light can take (#1985).
//!
//! A [`Form`] is only a rule from a grain to a [`Want`]; it holds the numbers it was handed (a load for each day, a few
//! points, a count) and invents nothing. A [`Scene`] is several forms, each with its share of the grains and its own
//! place on the picture. The river's rule is the one it always was; the others borrow its water, its single warm light
//! and its slowness.

use crate::look::{hash, water, Frame, Want};
use crate::{mix, Grain, HALF};

const TAU: f32 = std::f32::consts::TAU;
/// Pale gold: the one light there is. The river is gold at now, a place is gold where it is, a gathering is gold at its heart.
const GOLD: [f32; 3] = [1.0, 0.76, 0.40];
/// Most days a short river holds.
pub const MOST_DAYS: usize = 14;

#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// What is drawn today, to the pixel.
    River,
    /// A slow turning cloud: what the light does while something is being looked up.
    Gathering,
    /// A short river of 1 to 14 days, each with how busy it was or is planned to be, 0 to 1.
    Days(Vec<f32>),
    /// Points with a soft halo, joined by a faint path in the order given. Each is (x, y), 0 to 1 across the form's place.
    Places(Vec<[f32; 2]>),
    /// A loose cluster of small lights, one for each.
    Things(usize),
}

/// A place on the picture, as fractions of its width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const WHOLE: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub form: Form,
    /// How much of the light it takes: the shares of a scene are scaled to add up to one.
    pub share: f32,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    parts: Vec<Part>,
}

impl Scene {
    /// An empty list of parts is the river.
    pub fn new(parts: Vec<Part>) -> Scene {
        let parts: Vec<Part> = parts.into_iter().filter(|p| p.share > 0.0 && p.share.is_finite()).collect();
        if parts.is_empty() {
            return Scene { parts: vec![Part { form: Form::River, share: 1.0, rect: Rect::WHOLE }] };
        }
        let total: f32 = parts.iter().map(|p| p.share).sum();
        Scene { parts: parts.into_iter().map(|p| Part { share: p.share / total, ..p }).collect() }
    }

    pub fn river() -> Scene {
        Scene::new(vec![])
    }

    pub fn gathering() -> Scene {
        Scene::new(vec![Part { form: Form::Gathering, share: 1.0, rect: Rect { x: 0.2, y: 0.06, w: 0.6, h: 0.50 } }])
    }

    /// Only the days, across the middle of the picture.
    pub fn days(loads: Vec<f32>) -> Scene {
        Scene::new(vec![Part { form: Form::Days(loads), share: 1.0, rect: Rect { x: 0.07, y: 0.14, w: 0.86, h: 0.34 } }])
    }

    /// A trip: its days along the top, its places below them on the left, its notes and files beside them.
    pub fn trip(days: Vec<f32>, places: Vec<[f32; 2]>, things: usize) -> Scene {
        Scene::new(vec![
            Part { form: Form::Days(days), share: 0.34, rect: Rect { x: 0.07, y: 0.07, w: 0.86, h: 0.20 } },
            Part { form: Form::Places(places), share: 0.40, rect: Rect { x: 0.08, y: 0.31, w: 0.56, h: 0.25 } },
            Part { form: Form::Things(things), share: 0.26, rect: Rect { x: 0.68, y: 0.31, w: 0.25, h: 0.25 } },
        ])
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Whether this is exactly the river, which is drawn the way it always was.
    pub fn is_river(&self) -> bool {
        matches!(self.parts.as_slice(), [Part { form: Form::River, .. }])
    }

    /// Whether this is only the gathering, the wait before a scene.
    pub fn is_gathering(&self) -> bool {
        matches!(self.parts.as_slice(), [Part { form: Form::Gathering, .. }])
    }

    /// Which part grain `i` of `n` belongs to: the grains are shared out in order, so the numbers never change.
    fn part_of(&self, i: usize, n: usize) -> &Part {
        let at = (i as f32 + 0.5) / n.max(1) as f32;
        let mut sum = 0.0;
        for p in &self.parts {
            sum += p.share;
            if at < sum {
                return p;
            }
        }
        self.parts.last().expect("a scene always has a part")
    }

    /// What grain `i` of `n` wants in this scene. `None` only for the river at rest, when it is out of sight.
    pub(crate) fn want(&self, i: usize, n: usize, g: &Grain, f: &Frame) -> Option<Want> {
        let part = self.part_of(i, n);
        let r = part.rect;
        let area = Area { x: r.x * f.w, y: r.y * f.h, w: r.w * f.w, h: r.h * f.h, tall: f.h };
        Some(match &part.form {
            Form::River => return f.river(g),
            Form::Gathering => gathering(g, i, f, &area),
            Form::Days(loads) => days(loads, g, f, &area),
            Form::Places(points) => places(points, g, i, f, &area),
            Form::Things(count) => things(*count, g, i, f, &area),
        })
    }
}

/// A part's place in pixels, and the picture's height, which is the scale of everything small.
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tall: f32,
}

impl Area {
    fn at(&self, u: f32, v: f32) -> (f32, f32) {
        (self.x + self.w * u, self.y + self.h * v)
    }
}

/// A grain at pixel (`x`, `y`) and `depth` off the plane in focus, as a want.
fn at_pixel(f: &Frame, x: f32, y: f32, depth: f32, colour: [f32; 3], light: f32, halo: f32) -> Want {
    Want { at: f.world(x, y, depth), colour, light, halo }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A grain that runs off the end of its way comes round to the start: it is dark at both, so nothing is seen to jump.
fn ends(u: f32) -> f32 {
    smooth(u / 0.03) * smooth((1.0 - u) / 0.03)
}

/// A short river: the days side by side, wider and brighter where the day is busier, dimmer for a moment between one
/// day and the next, and flowing the way the river flows.
fn days(loads: &[f32], g: &Grain, f: &Frame, a: &Area) -> Want {
    let n = loads.len().clamp(1, MOST_DAYS);
    let load = |d: usize| loads.get(d).copied().unwrap_or(0.12).clamp(0.0, 1.0);
    let u = f.lap((g.x + HALF) / (2.0 * HALF), g.speed / (2.0 * HALF));
    let uc = u.clamp(0.0, 1.0);
    // Between the middles of two days the load runs from one to the other.
    let s = (uc * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
    let (d, fr) = ((s as usize).min(n - 1), s.fract());
    let ld = load(d) + (load((d + 1).min(n - 1)) - load(d)) * smooth(fr);
    let centre = 0.5 + (uc * TAU * 1.3 + 0.7).sin() * 0.10;
    let half = 0.06 + 0.30 * ld;
    let (s, c) = (g.strand + uc * 9.0 + f.t * 0.10).sin_cos();
    let v = centre + s * g.out * half;
    let (x, y) = a.at(u, v);
    let within = (uc * n as f32).fract();
    // A thin dusk between two days: it says where one ends, and is never a gap.
    let dusk = 0.40 + 0.60 * (within * std::f32::consts::PI).sin().sqrt();
    let light = g.light * f.share * (0.42 + ld * 0.80) * dusk * ends(u);
    at_pixel(f, x, y, c * g.out * 0.45, water(g), light, 0.0)
}

/// A place is a warm point with a soft halo; between places a faint path, in the order they were given.
fn places(points: &[[f32; 2]], g: &Grain, i: usize, f: &Frame, a: &Area) -> Want {
    if points.is_empty() {
        return mist(g, i, f, a);
    }
    let n = points.len();
    let on_a_place = n == 1 || hash(i, 1) < 0.62;
    if on_a_place {
        let k = ((hash(i, 2) * n as f32) as usize).min(n - 1);
        let (cx, cy) = a.at(points[k][0].clamp(0.0, 1.0), points[k][1].clamp(0.0, 1.0));
        // Most of the grains are close in; a few drift out to make the halo.
        let r = g.out.powf(1.6) * 0.045 * a.tall;
        let turn = g.strand * 5.0 + f.t * (0.18 + g.speed * 0.6);
        let (s, c) = turn.sin_cos();
        let core = (-(r / (0.011 * a.tall)).powi(2)).exp();
        let colour = mix(water(g), GOLD, 0.25 + core * 0.7);
        let light = g.light * f.share * (0.07 + 0.36 * core);
        return at_pixel(f, cx + c * r, cy + s * r * 0.85, s * r / a.tall * 1.2, colour, light, 0.12 * (1.0 - core));
    }
    // The path: a point that runs along the lines from one place to the next, slowly, the way the days go.
    let mut length = 0.0;
    let lens: Vec<f32> = points.windows(2).map(|w| ((w[1][0] - w[0][0]) * a.w).hypot((w[1][1] - w[0][1]) * a.h)).collect();
    for l in &lens {
        length += l;
    }
    if length <= 0.0 {
        return mist(g, i, f, a);
    }
    let along = f.lap(hash(i, 3), g.speed * 0.05);
    let mut at = along.clamp(0.0, 1.0) * length;
    let mut seg = 0;
    while seg + 1 < lens.len() && at > lens[seg] {
        at -= lens[seg];
        seg += 1;
    }
    let k = if lens[seg] > 0.0 { (at / lens[seg]).clamp(0.0, 1.0) } else { 0.0 };
    let (p, q) = (points[seg], points[seg + 1]);
    let (x, y) = a.at(p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k);
    let wob = (g.strand * 3.0 + k * 20.0 + f.t * 0.2).sin() * g.out * 0.006 * a.tall;
    let colour = mix(water(g), [0.82, 0.90, 1.0], 0.35);
    at_pixel(f, x + wob * 0.3, y + wob, 0.0, colour, g.light * f.share * 0.16 * ends(along), 0.0)
}

/// Small lights in a loose cluster: one for each, each a few grains close together, none exactly where another is.
fn things(count: usize, g: &Grain, i: usize, f: &Frame, a: &Area) -> Want {
    if count == 0 {
        return mist(g, i, f, a);
    }
    let k = i % count;
    let id = k as f32;
    // A loose spiral (the golden angle), pushed about by the thing's own number.
    let angle = id * 2.399_963 + 0.6 + (hash(k, 11) - 0.5) * 0.5;
    let reach = ((id + 0.5) / count as f32).sqrt() * (0.40 + 0.08 * hash(k, 12));
    let (cx, cy) = a.at(0.5 + angle.cos() * reach * 1.1, 0.5 + angle.sin() * reach);
    let bob = (f.t * 0.4 + id).sin() * 0.004 * a.tall;
    let r = g.out.powf(1.8) * 0.020 * a.tall * (0.65 + 0.7 * hash(k, 15));
    let (s, c) = (g.strand * 5.0 + f.t * (0.2 + g.speed)).sin_cos();
    let core = (-(r / (0.006 * a.tall)).powi(2)).exp();
    let tone = mix([0.74, 0.86, 1.0], GOLD, 0.15 + 0.55 * hash(k, 13));
    let colour = mix(water(g), tone, 0.35 + core * 0.6);
    let own = 0.85 + 0.3 * hash(k, 14);
    // The grains share out over the lights, so more things are each a little fainter and the whole stays calm.
    let each = (count as f32).sqrt().max(1.0);
    let light = g.light * f.share * own * (0.04 + 0.17 * core) * (3.0 / each).clamp(0.5, 1.5);
    at_pixel(f, cx + c * r, cy + bob + s * r * 0.85, s * r / a.tall, colour, light, 0.08 * (1.0 - core))
}

/// A slow turning cloud around one warm light: the middle turns a little faster than the edge.
fn gathering(g: &Grain, i: usize, f: &Frame, a: &Area) -> Want {
    let rho = hash(i, 4).powf(1.5);
    let spin = 0.10 + 0.14 * (1.0 - rho);
    let theta = g.strand * 5.3 + hash(i, 5) * TAU + f.t * spin;
    let breath = 1.0 + 0.06 * (f.t * 0.45 + hash(i, 6) * TAU).sin();
    let r = (0.03 + 0.97 * rho) * breath;
    let (s, c) = theta.sin_cos();
    let (x, y) = a.at(0.5 + c * r * 0.5, 0.5 + s * r * 0.5 * 0.55 + (theta * 0.5).sin() * r * 0.05);
    let heart = (-(rho / 0.35).powi(2)).exp();
    let colour = mix(water(g), GOLD, heart * 0.7);
    let edge = 1.0 - smooth((rho - 0.55) / 0.45);
    let light = g.light * f.share * (0.30 + 0.30 * heart) * (0.35 + 0.65 * edge) * (0.9 + 0.1 * (f.t * 0.6 + hash(i, 7) * TAU).sin());
    at_pixel(f, x, y, s * r * 0.9, colour, light, 0.05 * heart)
}

/// What grains do when a form has nothing to show: a faint, slow mist across its place. Nothing is invented.
fn mist(g: &Grain, i: usize, f: &Frame, a: &Area) -> Want {
    let u = f.lap((g.x + HALF) / (2.0 * HALF), g.speed / (2.0 * HALF));
    let (x, y) = a.at(u, hash(i, 8));
    at_pixel(f, x, y, (hash(i, 9) - 0.5) * 0.8, water(g), g.light * f.share * 0.06 * ends(u), 0.0)
}
