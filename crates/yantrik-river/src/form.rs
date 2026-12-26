//! Forms: where each grain wants to be, how big, how warm and how bright, for the shapes the light can take (#1985).
//!
//! A [`Form`] is only a rule from a grain to a [`Want`]; it holds the numbers it was handed (a load for each day, a few
//! points, a count) and invents nothing. A [`Scene`] is several forms, each with its share of the grains and its own
//! place on the picture. The river's rule is the one it always was; the others borrow its water, its single warm light
//! and its slowness. A trip is the one form that is a place of its own (see [`crate::trip`]).

use crate::look::{hash, water, Frame, Want};
use crate::glass::Look;
use crate::trip::Trip;
use crate::written::Written;
use crate::{mix, Grain};

const TAU: f32 = std::f32::consts::TAU;
/// Pale gold: the one light there is. The river is gold at now, a place is gold where it is, a gathering is gold at its heart.
const GOLD: [f32; 3] = [1.0, 0.76, 0.40];

#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// What is drawn today, to the pixel.
    River,
    /// A slow turning cloud: what the light does while something is being looked up.
    Gathering,
    /// The light at the edges of the window: where it waits when a window is opened for a trip, so that it never shows
    /// today's river first and then changes (#1985).
    Edges,
    /// What the light becomes: one land at night, a city for each place, the days a river between them.
    Trip(Trip),
    /// The name in light: the grains come to rest in the letters of a name, as far as the install is (#1989).
    Written(Written),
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

    /// The grains at the window's edges, all round: the way in for a window opened for a trip.
    pub fn edges() -> Scene {
        Scene::new(vec![Part { form: Form::Edges, share: 1.0, rect: Rect::WHOLE }])
    }

    /// A trip: the whole picture is its land.
    pub fn trip(trip: Trip) -> Scene {
        Scene::new(vec![Part { form: Form::Trip(trip), share: 1.0, rect: Rect::WHOLE }])
    }

    /// The name in light: the whole picture is its band of dust and its letters.
    pub fn written(written: Written) -> Scene {
        Scene::new(vec![Part { form: Form::Written(written), share: 1.0, rect: Rect::WHOLE }])
    }

    /// How much of the picture is a trip's land, 0 to 1: the sky, and no water, are the land's.
    pub fn land(&self) -> f32 {
        self.parts.iter().filter(|p| matches!(p.form, Form::Trip(_))).map(|p| p.share).sum()
    }

    /// How the light of this scene is gathered into a picture: the name's own when it is the name, else today's.
    pub fn look(&self) -> Look {
        self.parts.iter().filter(|p| matches!(p.form, Form::Written(_))).fold(Look::TODAY, |l, p| match &p.form {
            // The line at the water's edge comes with the first letter.
            Form::Written(w) => Look::mix(l, Look { line: Look::NAME.line * w.appeared(), ..Look::NAME }, p.share),
            _ => l,
        })
    }

    /// What grain `i` of `n` shows in the water, when the scene is the name: its own place upside down. `None` for the rest.
    pub(crate) fn mirror(&self, i: usize, n: usize, f: &Frame) -> Option<Want> {
        match &self.part_of(i, n).form {
            Form::Written(w) => w.mirror(i, f),
            _ => None,
        }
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

    /// Whether this is only the light at the window's edges, the wait before a window's first scene.
    pub fn is_edges(&self) -> bool {
        matches!(self.parts.as_slice(), [Part { form: Form::Edges, .. }])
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
        self.want_in_order(i, n, g, f).map(|(w, _)| w)
    }

    /// The same, and for a trip how far down the way the grain lands (0 near, 1 far): the flight in lays the land out in
    /// that order.
    pub(crate) fn want_in_order(&self, i: usize, n: usize, g: &Grain, f: &Frame) -> Option<(Want, Option<f32>)> {
        let part = self.part_of(i, n);
        let r = part.rect;
        let area = Area { x: r.x * f.w, y: r.y * f.h, w: r.w * f.w, h: r.h * f.h };
        Some(match &part.form {
            Form::River => return f.river(g).map(|w| (w, None)),
            Form::Gathering => (gathering(g, i, f, &area), None),
            Form::Written(w) => (w.want(i, g, f), None),
            Form::Edges => (edges(g, i, f), None),
            Form::Trip(trip) => {
                let (w, order) = trip.want(i, n, g, f);
                (w, Some(order))
            }
        })
    }
}

/// A part's place in pixels, and the picture's height, which is the scale of everything small.
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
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

/// The light all round the edge of the picture, a little inside it, breathing very slowly: a grain is on one of the four sides
/// by the length of that side, and stands between 2% and 9% of the picture's height from it.
fn edges(g: &Grain, i: usize, f: &Frame) -> Want {
    let (w, h) = (f.w, f.h);
    let along = hash(i, 11) * 2.0 * (w + h);
    let inset = h * (0.02 + 0.07 * hash(i, 12).powf(1.6)) * (1.0 + 0.08 * (f.t * 0.5 + hash(i, 13) * TAU).sin());
    let (x, y) = if along < w {
        (along, inset)
    } else if along < w + h {
        (w - inset, along - w)
    } else if along < 2.0 * w + h {
        (along - w - h, h - inset)
    } else {
        (inset, along - 2.0 * w - h)
    };
    let light = g.light * f.share * 0.34 * (0.85 + 0.15 * (f.t * 0.6 + hash(i, 14) * TAU).sin());
    at_pixel(f, x.clamp(2.0, w - 3.0), y.clamp(2.0, h - 3.0), (hash(i, 15) - 0.5) * 0.9, water(g), light, 0.0)
}
