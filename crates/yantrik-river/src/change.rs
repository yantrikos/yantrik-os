//! The change from one scene to another, as pure functions of (from, to, progress, seed) (#1985).
//!
//! Grains leave along the river's own flow, gather, and settle. No grain jumps, none is lost and the number never
//! changes: every grain has a place in the scene it leaves and one in the scene it goes to, and in between it is on a
//! smooth way from the one to the other. A [`Stage`] keeps the little there is to remember: where the flight is, and
//! what it began from. Turning back, or choosing another goal, begins a new flight from where the grains are.

use crate::form::Scene;
use crate::glass::Look;
use crate::look::{hash, tangent, Frame, Want};
use crate::mix;

const PI: f32 = std::f32::consts::PI;
/// The longest a grain waits before it leaves, as a part of the whole flight: the light lets go of the river in a
/// breath, not all at once.
pub const STAGGER: f32 = 0.25;
/// The same for a land: the far end begins to land about half way.
pub const STAGGER_LAND: f32 = 0.5;
/// How high the grains of a land rise on the way, in the river's own measure.
const RISE: f32 = 1.1;
/// The most a grain swings out along the river's way, in the river's own measure.
const SWING: f32 = 0.7;
/// The flight of one grain, seconds: from the river to a trip it is the longest, between small things the shortest.
pub const QUICK: f32 = 1.6;
pub const SLOW: f32 = 2.4;
/// Reduce motion: one cross-fade, and no flight.
pub const CROSS_FADE: f32 = 0.2;

/// What a flight leaves from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A scene, as it is at every moment of the flight: the river keeps running while the grains are leaving it.
    Scene(Scene),
    /// Where each grain was when the last flight was turned aside, still.
    Held(Vec<Want>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Flight {
    pub from: Source,
    pub seed: u32,
    pub elapsed: f32,
    pub seconds: f32,
    /// How much of the picture was a land when it began.
    pub land_from: f32,
    /// How the light was gathered into a picture when it began.
    pub look_from: Look,
}

impl Flight {
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.seconds).clamp(0.0, 1.0)
    }
}

/// Which scene the light is, or is on its way to, and how far it has got.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    to: Scene,
    /// Where the last flight began from: the place "back" goes to.
    home: Scene,
    flight: Option<Flight>,
    reduce_motion: bool,
    /// The window was opened for a trip: the light began at the window's edges and has not yet become its first scene. The way in
    /// is one movement of [`QUICK`], whether or not it waited in a gathering.
    arriving: bool,
}

impl Stage {
    pub fn new(scene: Scene) -> Stage {
        // The edges are only the way in: the way back from a trip that came from them is today.
        let arriving = scene.is_edges();
        Stage { home: if arriving { Scene::river() } else { scene.clone() }, to: scene, flight: None, reduce_motion: false, arriving }
    }

    /// The window was opened for a trip and the light has not yet become it.
    pub fn arriving(&self) -> bool {
        self.arriving
    }

    /// The scene it is, or is going to be.
    pub fn scene(&self) -> &Scene {
        &self.to
    }

    pub fn home(&self) -> &Scene {
        &self.home
    }

    pub fn moving(&self) -> bool {
        self.flight.is_some()
    }

    /// 0 to 1 along the flight; 1 when it is at rest.
    pub fn progress(&self) -> f32 {
        self.flight.as_ref().map_or(1.0, Flight::progress)
    }

    /// How much of the picture is a land now, 0 to 1: the night and the horizon of a trip come in with the flight.
    pub fn land(&self) -> f32 {
        match &self.flight {
            Some(f) => f.land_from + (self.to.land() - f.land_from) * ease(f.progress()),
            None => self.to.land(),
        }
    }

    /// How the light is gathered into a picture now: today's for the river and the trip, the name's own for the name, and
    /// from one to the other along a flight.
    pub fn look(&self) -> Look {
        match &self.flight {
            Some(f) => Look::mix(f.look_from, self.to.look(), ease(f.progress())),
            None => self.to.look(),
        }
    }

    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// With Reduce motion on, a flight is one cross-fade of 200 ms. A flight under way is not changed.
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
    }

    /// Time passes; a flight that has run its time is over.
    pub fn advance(&mut self, dt: f32) {
        if let Some(f) = &mut self.flight {
            f.elapsed += dt.max(0.0);
            if f.elapsed >= f.seconds {
                self.flight = None;
            }
        }
    }

    pub(crate) fn flight(&self) -> Option<&Flight> {
        self.flight.as_ref()
    }

    /// The picture is the river and nothing else, and not on its way anywhere.
    pub(crate) fn is_river_at_rest(&self) -> bool {
        self.flight.is_none() && self.to.is_river()
    }

    /// Start a flight to `to` from `from`. `back`: it is the way home, so home stays where it was.
    pub(crate) fn begin(&mut self, to: Scene, from: Source, seed: u32, back: bool) {
        let land_from = self.land();
        let look_from = self.look();
        if self.flight.is_none() {
            if from == Source::Scene(to.clone()) {
                return;
            }
            // Gathering is only the wait before something: the way back from what comes of it is to where it was before.
            if !back && !self.to.is_gathering() && !self.to.is_edges() {
                self.home = self.to.clone();
            }
        }
        // Coming in from the edges the light is one movement, from wherever it is, to the first scene.
        let way_in = self.arriving && !to.is_gathering() && !to.is_edges();
        let seconds = if self.reduce_motion { CROSS_FADE } else if way_in { QUICK } else { seconds_for(&from, &to) };
        if way_in || back {
            self.arriving = false;
        }
        if back {
            self.home = to.clone();
        }
        self.to = to;
        self.flight = Some(Flight { from, seed, elapsed: 0.0, seconds, land_from, look_from });
    }
}

/// How long the flight from `from` to `to` takes, 1.6 to 2.4 seconds: the light is slowest to let go of the whole river
/// and quickest to move between things it already is.
pub fn seconds_for(from: &Source, to: &Scene) -> f32 {
    let gathers = |s: &Scene| s.parts().iter().any(|p| p.form == crate::form::Form::Gathering);
    let river = |s: &Scene| s.parts().iter().any(|p| p.form == crate::form::Form::River);
    match from {
        Source::Held(_) if to.land() > 0.0 => SLOW,
        Source::Held(_) => 2.0,
        Source::Scene(a) if (a.land() > 0.0) != (to.land() > 0.0) => SLOW,
        Source::Scene(a) if river(a) != river(to) && !gathers(a) && !gathers(to) => SLOW,
        Source::Scene(a) if gathers(a) != gathers(to) => QUICK,
        Source::Scene(_) => 2.0,
    }
}

/// How far a grain is along its own way when the flight is `p` of the way: each leaves a little after the one before it
/// and arrives a little after, and none waits at the end.
///
/// `order` is for a land: how far down the way the grain lands, 0 near to 1 far. The grains of a land leave in that order,
/// so the trip is laid out from its near end to its far end; each still has a little of its own.
pub fn local(p: f32, i: usize, seed: u32, order: Option<f32>) -> f32 {
    let (stagger, delay) = match order {
        Some(o) => (STAGGER_LAND, STAGGER_LAND * (0.82 * o.clamp(0.0, 1.0) + 0.18 * hash(i, seed))),
        None => (STAGGER, hash(i, seed) * STAGGER),
    };
    ((p - delay) / (1.0 - stagger)).clamp(0.0, 1.0)
}

/// A smooth start and a smooth end: no grain is thrown.
pub fn ease(q: f32) -> f32 {
    q * q * (3.0 - 2.0 * q)
}

/// Grain `i` at `q` of its way from `a` to `b`: along the straight way as the eye sees it (so a grain that passes near
/// the eye is not thrown across the picture), with a swing out along the river's flow that is largest half way, and a
/// little dimmer while it is between. `x` is where it is along the river.
#[allow(clippy::too_many_arguments)]
pub(crate) fn between(a: &Want, b: &Want, q: f32, i: usize, seed: u32, x: f32, f: &Frame, rise: f32) -> Want {
    let e = ease(q);
    let bulge = (q * PI).sin();
    let amp = SWING * (0.5 + hash(i, seed ^ 0x51));
    let swirl = (hash(i, seed ^ 0x77) - 0.5) * amp;
    let t = tangent(x);
    let (pa, pb) = (f.lens_safe(a.at), f.lens_safe(b.at));
    let l = |u: f32, v: f32| u + (v - u) * e;
    let mut at = f.world(l(pa.0, pb.0), l(pa.1, pb.1), l(pa.2, pb.2) - f.eye.distance);
    // The river's own way, and across it (up the screen's plane, in the world's flat).
    let perp = [-t[2], 0.0, t[0]];
    for k in 0..3 {
        at[k] += (t[k] * amp + perp[k] * swirl) * bulge;
    }
    // Into a land the grains rise, and fall into place.
    at[1] += rise * RISE * (0.5 + hash(i, seed ^ 0x3b)) * bulge;
    Want {
        at,
        colour: mix(a.colour, b.colour, e),
        light: (a.light + (b.light - a.light) * e) * (1.0 - 0.18 * bulge),
        halo: a.halo + (b.halo - a.halo) * e,
    }
}
