//! Synthetic hands, for tests that need no camera and no photo.
//!
//! A hand is built from a few numbers (where, how big, how each finger is curled, how open the
//! thumb is, how closed the pinch is) into the 21 landmarks a model would give, then played along
//! keyframes into a landmark stream with a little deterministic noise. Nothing here comes from a
//! photo or a dataset: the source is this file, the licence is the repository's.

use crate::stream::Step;
use crate::types::Hand;

/// A small deterministic generator (xorshift): the same seed gives the same stream, byte for byte.
pub struct Rng(pub u64);
impl Rng {
    pub fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    /// -1..1
    pub fn sym(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// Centre of the palm in screen space (the person's right is the screen's right), 0..1.
    pub x: f32,
    pub y: f32,
    /// Wrist to middle-finger knuckle, in image units.
    pub size: f32,
    /// Radians, clockwise on screen.
    pub rot: f32,
    /// Index, middle, ring, pinky: 0 straight, 1 fully curled.
    pub curl: [f32; 4],
    /// 0 thumb tucked across the palm, 1 held out.
    pub thumb_out: f32,
    /// 0 apart, 1 thumb tip on index tip.
    pub pinch: f32,
}

impl Spec {
    pub fn open(x: f32, y: f32) -> Spec {
        Spec {
            x,
            y,
            size: 0.14,
            rot: 0.0,
            curl: [0.0; 4],
            thumb_out: 1.0,
            pinch: 0.0,
        }
    }
    pub fn point(x: f32, y: f32) -> Spec {
        Spec {
            curl: [0.0, 1.0, 1.0, 1.0],
            thumb_out: 0.0,
            ..Spec::open(x, y)
        }
    }
    pub fn pinch(x: f32, y: f32) -> Spec {
        Spec {
            curl: [0.35, 0.0, 0.0, 0.0],
            thumb_out: 1.0,
            pinch: 1.0,
            ..Spec::open(x, y)
        }
    }
    pub fn fist(x: f32, y: f32) -> Spec {
        Spec {
            curl: [1.0; 4],
            thumb_out: 0.0,
            ..Spec::open(x, y)
        }
    }
    /// A hand resting on keys: every finger half-curled, thumb tucked.
    pub fn typing(x: f32, y: f32) -> Spec {
        Spec {
            curl: [0.5; 4],
            thumb_out: 0.2,
            rot: 0.0,
            ..Spec::open(x, y)
        }
    }
    fn lerp(a: &Spec, b: &Spec, f: f32) -> Spec {
        let l = |p: f32, q: f32| p + (q - p) * f;
        Spec {
            x: l(a.x, b.x),
            y: l(a.y, b.y),
            size: l(a.size, b.size),
            rot: l(a.rot, b.rot),
            curl: std::array::from_fn(|i| l(a.curl[i], b.curl[i])),
            thumb_out: l(a.thumb_out, b.thumb_out),
            pinch: l(a.pinch, b.pinch),
        }
    }
}

// Knuckles and segment lengths in palm units (wrist at the origin, the middle knuckle at (0,1), y up).
const MCP: [(f32, f32); 4] = [(-0.30, 0.95), (0.0, 1.0), (0.28, 0.93), (0.52, 0.82)];
const FAN: [f32; 4] = [-0.10, 0.0, 0.09, 0.21];
const SEG: [[f32; 3]; 4] = [
    [0.45, 0.28, 0.24],
    [0.50, 0.30, 0.25],
    [0.45, 0.28, 0.24],
    [0.35, 0.22, 0.20],
];
// A curling finger folds back on itself; seen from the front it shortens, then points back.
const BEND: [f32; 3] = [1.40, 1.65, 1.05];

pub fn hand(s: &Spec, rng: &mut Rng, jitter: f32) -> Hand {
    let mut p = [(0.0f32, 0.0f32); 21];
    // Thumb, natural: out to the side, or tucked across the palm.
    let cmc = (-0.35f32, 0.15f32);
    let ang = 0.87 * s.thumb_out - 0.61 * (1.0 - s.thumb_out); // radians left of straight up
    let dir = (-ang.sin(), ang.cos());
    let tl = [0.35, 0.30, 0.25];
    p[1] = cmc;
    let mut at = cmc;
    for k in 0..3 {
        at = (at.0 + dir.0 * tl[k], at.1 + dir.1 * tl[k]);
        p[2 + k] = at;
    }
    for f in 0..4 {
        let (mx, my) = MCP[f];
        let base = FAN[f];
        let along = (base.sin(), base.cos());
        let mut cum = 0.0;
        let mut dist = 0.0;
        p[5 + 4 * f] = (mx, my);
        for k in 0..3 {
            cum += s.curl[f] * BEND[k];
            dist += SEG[f][k] * cum.cos();
            p[6 + 4 * f + k] = (mx + along.0 * dist, my + along.1 * dist);
        }
    }
    p[0] = (0.0, 0.0);
    // A pinch brings the thumb's chain onto the index tip.
    if s.pinch > 0.0 {
        let target = p[8];
        for (k, fr) in [0.38f32, 0.70, 1.0].iter().enumerate() {
            let q = (
                cmc.0 + (target.0 - cmc.0) * fr,
                cmc.1 + (target.1 - cmc.1) * fr,
            );
            let n = p[2 + k];
            p[2 + k] = (n.0 + (q.0 - n.0) * s.pinch, n.1 + (q.1 - n.1) * s.pinch);
        }
    }
    // Place: rotate about the wrist, scale, centre the palm on (x, y). Image x is the mirror of screen x.
    let (sn, cs) = s.rot.sin_cos();
    let rot = |q: (f32, f32)| (q.0 * cs + q.1 * sn, -q.0 * sn + q.1 * cs);
    let centre = [0usize, 5, 9, 13, 17].iter().fold((0.0, 0.0), |a, &i| {
        let r = rot(p[i]);
        (a.0 + r.0 / 5.0, a.1 + r.1 / 5.0)
    });
    let mut pts = [[0.0f32; 3]; 21];
    for i in 0..21 {
        let r = rot(p[i]);
        let (lx, ly) = (r.0 - centre.0, r.1 - centre.1);
        let sx = s.x + lx * s.size + jitter * rng.sym();
        let sy = s.y - ly * s.size + jitter * rng.sym();
        pts[i] = [1.0 - sx, sy, 0.0];
    }
    Hand { pts, score: 1.0 }
}

/// One hand over time: present from `t0` to `t1`, its pose moving between keyframes.
pub struct Track {
    pub keys: Vec<(u64, Spec)>,
    pub t0: u64,
    pub t1: u64,
}

impl Track {
    /// Starts at the first key's time and ends at the last key's.
    pub fn new(keys: Vec<(u64, Spec)>) -> Track {
        let (t0, t1) = (keys[0].0, keys[keys.len() - 1].0);
        Track { keys, t0, t1 }
    }
    fn at(&self, t: u64) -> Option<Spec> {
        if t < self.t0 || t > self.t1 {
            return None;
        }
        let i = self
            .keys
            .iter()
            .position(|k| k.0 >= t)
            .unwrap_or(self.keys.len() - 1);
        if i == 0 {
            return Some(self.keys[0].1);
        }
        let (a, b) = (&self.keys[i - 1], &self.keys[i]);
        let f = if b.0 == a.0 {
            1.0
        } else {
            (t - a.0) as f32 / (b.0 - a.0) as f32
        };
        Some(Spec::lerp(&a.1, &b.1, f))
    }
}

/// Plays tracks at 30 frames a second for `end` ms.
pub fn render(tracks: &[Track], end: u64, seed: u64, jitter: f32) -> Vec<Step> {
    let mut rng = Rng(seed | 1);
    let mut out = Vec::new();
    let mut t = 0;
    while t <= end {
        let hands: Vec<Hand> = tracks
            .iter()
            .filter_map(|tr| tr.at(t))
            .map(|s| hand(&s, &mut rng, jitter))
            .collect();
        out.push(Step::from_hands(t, &hands));
        t += 33;
    }
    out
}

/// Ordinary typing seen from the front: half-curled hands low in the picture, fingers tapping out
/// of step (each a slow wave of curl), wrists drifting a little. `ms` long.
pub fn typing(ms: u64, seed: u64, two_hands: bool) -> Vec<Step> {
    let mut rng = Rng(seed | 1);
    let mut out = Vec::new();
    let phase: [f32; 8] = std::array::from_fn(|_| rng.next_f32() * std::f32::consts::TAU);
    let speed: [f32; 8] = std::array::from_fn(|_| 6.0 + rng.next_f32() * 10.0); // rad/s: 1-3 taps a second
    let mut t = 0;
    while t <= ms {
        let secs = t as f32 / 1000.0;
        let mut hands = Vec::new();
        for h in 0..(if two_hands { 2 } else { 1 }) {
            let x = if h == 0 { 0.35 } else { 0.65 } + 0.03 * (secs * 0.7 + phase[h]).sin();
            let y = 0.75 + 0.02 * (secs * 1.1 + phase[h + 2]).sin();
            let mut s = Spec::typing(x, y);
            for f in 0..4 {
                let w = (secs * speed[h * 4 + f] + phase[h * 4 + f]).sin();
                s.curl[f] = (0.5 + 0.2 * w).clamp(0.0, 1.0);
            }
            s.rot = 0.25 * (if h == 0 { 1.0 } else { -1.0 });
            hands.push(hand(&s, &mut rng, 0.002));
        }
        out.push(Step::from_hands(t, &hands));
        t += 33;
    }
    out
}

/// The recorded set: name, stream, and the gestures it must yield, in order.
pub fn recorded_set() -> Vec<(&'static str, Vec<Step>, Vec<&'static str>)> {
    let o = Spec::open;
    let k = |ms: u64, s: Spec| (ms, s);
    let mut v = Vec::new();

    // Point: open hand closes to a point, drifts right, and leaves. Points only, no click.
    let tr = Track::new(vec![
        k(0, Spec::fist(0.3, 0.5)),
        k(400, Spec::point(0.3, 0.5)),
        k(1400, Spec::point(0.6, 0.5)),
        k(1500, Spec::fist(0.6, 0.5)),
    ]);
    v.push(("point", render(&[tr], 1700, 11, 0.002), vec!["point"]));

    // Pinch: point, then pinch in place and release: one click.
    let tr = Track::new(vec![
        k(0, Spec::point(0.42, 0.61)),
        k(500, Spec::point(0.42, 0.61)),
        k(650, Spec::pinch(0.42, 0.61)),
        k(1000, Spec::pinch(0.42, 0.61)),
        k(1150, Spec::point(0.42, 0.61)),
        k(1600, Spec::point(0.42, 0.61)),
    ]);
    v.push((
        "pinch",
        render(&[tr], 1700, 12, 0.002),
        vec!["point", "pinch", "point"],
    ));

    // Pinch and drag: pinch, carry it left and down, release.
    let tr = Track::new(vec![
        k(0, Spec::point(0.7, 0.3)),
        k(400, Spec::point(0.7, 0.3)),
        k(550, Spec::pinch(0.7, 0.3)),
        k(700, Spec::pinch(0.7, 0.3)),
        k(1500, Spec::pinch(0.3, 0.6)),
        k(1650, Spec::pinch(0.3, 0.6)),
        k(1800, Spec::point(0.3, 0.6)),
        k(2200, Spec::point(0.3, 0.6)),
    ]);
    v.push((
        "pinch_drag",
        render(&[tr], 2300, 13, 0.002),
        vec!["point", "pinch_drag", "point"],
    ));

    // Open palm, held: raised, then still.
    let tr = Track::new(vec![
        k(0, Spec::fist(0.5, 0.5)),
        k(300, o(0.5, 0.5)),
        k(1800, o(0.5, 0.5)),
    ]);
    v.push((
        "palm_hold",
        render(&[tr], 1900, 14, 0.002),
        vec!["palm_hold"],
    ));

    // Swipes: an open hand sweeps across (or down) in a third of a second.
    let hold = |x: f32, y: f32| vec![k(0, o(x, y)), k(500, o(x, y))];
    for (name, from, to, want) in [
        ("swipe_left", (0.85, 0.5), (0.2, 0.5), "swipe_left"),
        ("swipe_right", (0.15, 0.5), (0.8, 0.5), "swipe_right"),
        ("swipe_down", (0.5, 0.15), (0.5, 0.65), "swipe_down"),
    ] {
        let mut keys = hold(from.0, from.1);
        keys.push(k(800, o(to.0, to.1)));
        keys.push(k(1000, o(to.0, to.1)));
        // Not held long enough, after the sweep, to count as a held palm.
        keys.push(k(1050, Spec::fist(to.0, to.1)));
        let mut keys2 = vec![k(0, Spec::fist(from.0, from.1)), k(150, o(from.0, from.1))];
        keys2.extend(keys.into_iter().skip(1));
        v.push((
            name,
            render(&[Track::new(keys2)], 1200, 15, 0.002),
            vec![want],
        ));
    }

    // Two-hand spread: two open palms together, then apart.
    let l = Track::new(vec![
        k(0, o(0.42, 0.5)),
        k(400, o(0.42, 0.5)),
        k(900, o(0.12, 0.5)),
        k(1100, o(0.12, 0.5)),
    ]);
    let r = Track::new(vec![
        k(0, o(0.58, 0.5)),
        k(400, o(0.58, 0.5)),
        k(900, o(0.88, 0.5)),
        k(1100, o(0.88, 0.5)),
    ]);
    v.push(("spread", render(&[l, r], 1200, 16, 0.002), vec!["spread"]));

    // A hand wandering in front of the camera without making any gesture: nothing at all.
    v.push(("typing", typing(8000, 17, true), vec![]));
    v
}
