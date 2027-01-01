//! Landmark stream in, named gestures out, with hysteresis and debounce.
//!
//! Everything here is geometry on 21 points; it never sees pixels. Three guards keep ordinary
//! hand motion (typing above all) from firing anything:
//! * a pose (pinch, point, open palm) must be seen on [`Config::enter_frames`] frames in a row
//!   before it counts, and be gone [`Config::exit_frames`] frames before it ends;
//! * pinch has two thresholds (closes under `pinch_on`, opens over `pinch_off`);
//! * a finger is "extended" or "curled" only past a margin; the band between is "neither", which
//!   is what a hand resting on keys looks like, and no pose accepts "neither" for its key fingers.

use crate::types::{lm, Gesture, GestureKind, Hand, Phase};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct Config {
    /// The camera looks at the person: their right is the image's left. Screen x = 1 - image x.
    pub mirror: bool,
    pub enter_frames: u32,
    pub exit_frames: u32,
    /// Milliseconds without a hand before the hand is considered gone.
    pub lost_ms: u64,
    pub pinch_on: f32,
    pub pinch_off: f32,
    /// Where the thumb meets the finger must be this many palms from the wrist (a pinch is made out
    /// in front of the hand; fingers folded onto a resting palm are not one). Lower once held.
    pub pinch_reach: f32,
    pub pinch_reach_held: f32,
    pub ext_on: f32,
    pub curl_on: f32,
    /// A finger tip must also be this many palms from the wrist to count as extended.
    pub reach: f32,
    pub drag_start: f32,
    pub click_max_ms: u64,
    pub hold_ms: u64,
    pub hold_still: f32,
    pub swipe_window_ms: u64,
    pub swipe_dist: f32,
    pub swipe_cooldown_ms: u64,
    pub spread_window_ms: u64,
    pub spread_grow: f32,
    pub spread_cooldown_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mirror: true,
            enter_frames: 3,
            exit_frames: 3,
            lost_ms: 200,
            pinch_on: 0.30,
            pinch_off: 0.48,
            pinch_reach: 1.4,
            pinch_reach_held: 1.2,
            ext_on: 1.30,
            curl_on: 1.05,
            reach: 1.6,
            drag_start: 0.05,
            click_max_ms: 900,
            hold_ms: 700,
            hold_still: 0.06,
            swipe_window_ms: 450,
            swipe_dist: 0.30,
            swipe_cooldown_ms: 700,
            spread_window_ms: 800,
            spread_grow: 0.25,
            spread_cooldown_ms: 1200,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pose {
    None,
    Pinch,
    Point,
    Open,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Finger {
    Ext,
    Mid,
    Curl,
}

fn d(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Shape of one hand, in palm units.
struct Shape {
    palm: f32,
    pinch: f32,
    /// Midpoint of thumb and index tips, from the wrist, in palms.
    contact: f32,
    fingers: [Finger; 4],
    thumb_out: bool,
    center: (f32, f32),
}

pub struct Classifier {
    cfg: Config,
    pose: Pose,
    pending: Pose,
    pending_n: u32,
    last_hand_t: Option<u64>,
    // point
    smooth: Option<(f32, f32)>,
    // pinch
    pinch_start_t: u64,
    pinch_start: (f32, f32),
    pinch_pos: (f32, f32),
    dragging: bool,
    // swipe / hold
    trail: VecDeque<(u64, f32, f32)>,
    swipe_until: u64,
    hold_since: Option<u64>,
    hold_fired: bool,
    // spread
    gaps: VecDeque<(u64, f32, (f32, f32))>,
    spread_until: u64,
}

impl Classifier {
    pub fn new(cfg: Config) -> Self {
        Classifier {
            cfg,
            pose: Pose::None,
            pending: Pose::None,
            pending_n: 0,
            last_hand_t: None,
            smooth: None,
            pinch_start_t: 0,
            pinch_start: (0.0, 0.0),
            pinch_pos: (0.0, 0.0),
            dragging: false,
            trail: VecDeque::new(),
            swipe_until: 0,
            hold_since: None,
            hold_fired: false,
            gaps: VecDeque::new(),
            spread_until: 0,
        }
    }

    fn screen(&self, p: (f32, f32)) -> (f32, f32) {
        (if self.cfg.mirror { 1.0 - p.0 } else { p.0 }, p.1)
    }

    fn shape(&self, h: &Hand) -> Shape {
        let w = h.xy(lm::WRIST);
        let palm = d(w, h.xy(lm::MIDDLE_MCP)).max(1e-4);
        let f = |tip: usize, pip: usize| {
            let ratio = d(h.xy(tip), w) / d(h.xy(pip), w).max(1e-4);
            let reach = d(h.xy(tip), w) / palm;
            if ratio >= self.cfg.ext_on && reach >= self.cfg.reach {
                Finger::Ext
            } else if ratio <= self.cfg.curl_on {
                Finger::Curl
            } else {
                Finger::Mid
            }
        };
        let fingers = [
            f(lm::INDEX_TIP, lm::INDEX_PIP),
            f(lm::MIDDLE_TIP, lm::MIDDLE_PIP),
            f(lm::RING_TIP, lm::RING_PIP),
            f(lm::PINKY_TIP, lm::PINKY_PIP),
        ];
        let c = [
            0,
            lm::INDEX_MCP,
            lm::MIDDLE_MCP,
            lm::RING_MCP,
            lm::PINKY_MCP,
        ]
        .iter()
        .fold((0.0, 0.0), |a, &i| {
            (a.0 + h.pts[i][0] / 5.0, a.1 + h.pts[i][1] / 5.0)
        });
        Shape {
            palm,
            pinch: d(h.xy(lm::THUMB_TIP), h.xy(lm::INDEX_TIP)) / palm,
            contact: {
                let (a, b) = (h.xy(lm::THUMB_TIP), h.xy(lm::INDEX_TIP));
                d(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), w) / palm
            },
            fingers,
            thumb_out: d(h.xy(lm::THUMB_TIP), h.xy(lm::INDEX_MCP)) / palm > 0.6,
            center: c,
        }
    }

    /// What the classifier sees in one hand, for a person debugging a model or a camera.
    pub fn describe(&self, h: &Hand) -> String {
        let s = self.shape(h);
        format!(
            "fingers (index..pinky) {:?}, thumb out {}, pinch {:.2}, contact reach {:.2}, pose {:?}",
            s.fingers,
            s.thumb_out,
            s.pinch,
            s.contact,
            self.raw_pose(&s)
        )
    }

    fn raw_pose(&self, s: &Shape) -> Pose {
        let held = self.pose == Pose::Pinch;
        let pinch_limit = if held {
            self.cfg.pinch_off
        } else {
            self.cfg.pinch_on
        };
        let reach = if held {
            self.cfg.pinch_reach_held
        } else {
            self.cfg.pinch_reach
        };
        if s.pinch < pinch_limit && s.contact >= reach {
            return Pose::Pinch;
        }
        use Finger::*;
        match s.fingers {
            [Ext, Ext, Ext, Ext] if s.thumb_out => Pose::Open,
            [Ext, Curl, Curl, Curl] => Pose::Point,
            _ => Pose::Other,
        }
    }

    fn open_ish(s: &Shape) -> bool {
        s.fingers.iter().filter(|f| **f == Finger::Ext).count() >= 3
            && s.fingers.iter().all(|f| *f != Finger::Curl)
    }

    /// Feed one frame. `hands` may be empty. Time must not go backwards.
    pub fn update(&mut self, t: u64, hands: &[Hand]) -> Vec<Gesture> {
        let mut out = Vec::new();
        if hands.is_empty() {
            self.no_hand(t, &mut out);
            self.gaps.clear();
            return out;
        }
        self.last_hand_t = Some(t);
        // The primary hand is the biggest in the image (the nearest).
        let shapes: Vec<Shape> = hands.iter().map(|h| self.shape(h)).collect();
        let main = (0..hands.len())
            .max_by(|&a, &b| shapes[a].palm.total_cmp(&shapes[b].palm))
            .unwrap_or(0);
        let (h, s) = (&hands[main], &shapes[main]);

        // Pose, debounced.
        let raw = self.raw_pose(s);
        if raw == self.pending {
            self.pending_n += 1;
        } else {
            self.pending = raw;
            self.pending_n = 1;
        }
        let need = if raw == self.pose {
            0
        } else if self.pose == Pose::None || self.pose == Pose::Other {
            self.cfg.enter_frames
        } else {
            self.cfg.exit_frames
        };
        let was = self.pose;
        if self.pending_n >= need && raw != self.pose {
            self.pose = raw;
            self.on_leave(was, t, &mut out);
            self.on_enter(self.pose, t, h);
        }

        let tip = self.screen(h.xy(lm::INDEX_TIP));
        let center = self.screen(s.center);
        match self.pose {
            Pose::Point => {
                let p = match self.smooth {
                    None => tip,
                    Some(q) => (q.0 + 0.5 * (tip.0 - q.0), q.1 + 0.5 * (tip.1 - q.1)),
                };
                self.smooth = Some(p);
                out.push(Gesture::new(GestureKind::Point, t).at(p.0, p.1));
            }
            Pose::Pinch => self.pinching(t, h, &mut out),
            _ => {}
        }
        self.motion(t, s, center, &mut out);
        if hands.len() >= 2 {
            self.two_hands(t, hands, &shapes, &mut out);
        } else {
            self.gaps.clear();
        }
        out
    }

    fn no_hand(&mut self, t: u64, out: &mut Vec<Gesture>) {
        if let Some(l) = self.last_hand_t {
            if t.saturating_sub(l) >= self.cfg.lost_ms {
                let was = self.pose;
                self.pose = Pose::None;
                self.pending = Pose::None;
                self.pending_n = 0;
                self.on_leave(was, t, out);
                self.last_hand_t = None;
                self.trail.clear();
                self.hold_since = None;
            }
        }
    }

    fn on_enter(&mut self, p: Pose, t: u64, h: &Hand) {
        match p {
            Pose::Pinch => {
                let m = self.pinch_mid(h);
                self.pinch_start = m;
                self.pinch_pos = m;
                self.pinch_start_t = t;
                self.dragging = false;
            }
            Pose::Point => self.smooth = None,
            _ => {}
        }
        if p != Pose::Open {
            self.hold_since = None;
            self.hold_fired = false;
        }
    }

    fn on_leave(&mut self, was: Pose, t: u64, out: &mut Vec<Gesture>) {
        if was != Pose::Pinch {
            return;
        }
        let (x, y) = self.pinch_pos;
        if self.dragging {
            out.push(
                Gesture::new(GestureKind::PinchDrag, t)
                    .at(x, y)
                    .phase(Phase::End),
            );
        } else if t.saturating_sub(self.pinch_start_t) <= self.cfg.click_max_ms {
            // A click lands where the pinch began, before the fingers moved it.
            out.push(
                Gesture::new(GestureKind::Pinch, t).at(self.pinch_start.0, self.pinch_start.1),
            );
        }
        self.dragging = false;
    }

    fn pinch_mid(&self, h: &Hand) -> (f32, f32) {
        let a = h.xy(lm::THUMB_TIP);
        let b = h.xy(lm::INDEX_TIP);
        self.screen(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0))
    }

    fn pinching(&mut self, t: u64, h: &Hand, out: &mut Vec<Gesture>) {
        let m = self.pinch_mid(h);
        self.pinch_pos = m;
        if !self.dragging && d(m, self.pinch_start) > self.cfg.drag_start {
            self.dragging = true;
            out.push(
                Gesture::new(GestureKind::PinchDrag, t)
                    .at(m.0, m.1)
                    .phase(Phase::Start),
            );
        } else if self.dragging {
            out.push(
                Gesture::new(GestureKind::PinchDrag, t)
                    .at(m.0, m.1)
                    .phase(Phase::Move),
            );
        }
    }

    /// Swipes and the held palm both read the motion of the palm's centre.
    fn motion(&mut self, t: u64, s: &Shape, c: (f32, f32), out: &mut Vec<Gesture>) {
        let swipey = matches!(self.pose, Pose::Open | Pose::Other) && Self::open_ish(s);
        if !swipey {
            self.trail.clear();
            self.hold_since = None;
            if self.pose != Pose::Open {
                self.hold_fired = false;
            }
            return;
        }
        self.trail.push_back((t, c.0, c.1));
        while self
            .trail
            .front()
            .is_some_and(|f| t - f.0 > self.cfg.swipe_window_ms)
        {
            self.trail.pop_front();
        }

        // Swipe: a fast, mostly straight, mostly one-way run across the window.
        if t >= self.swipe_until && self.trail.len() >= 4 {
            let (a, b) = (
                self.trail.front().copied().unwrap(),
                self.trail.back().copied().unwrap(),
            );
            let (dx, dy) = (b.1 - a.1, b.2 - a.2);
            let steps: Vec<(f32, f32)> = self
                .trail
                .iter()
                .zip(self.trail.iter().skip(1))
                .map(|(p, q)| (q.1 - p.1, q.2 - p.2))
                .collect();
            let along = |sel: fn(&(f32, f32)) -> f32, sign: f32| {
                steps.iter().filter(|s| sel(s) * sign > 0.0).count() as f32 / steps.len() as f32
            };
            let hit = if dx.abs() >= self.cfg.swipe_dist && dx.abs() > 2.0 * dy.abs() {
                let sign = dx.signum();
                (along(|s| s.0, sign) >= 0.8).then_some(if dx < 0.0 {
                    GestureKind::SwipeLeft
                } else {
                    GestureKind::SwipeRight
                })
            } else if dy >= self.cfg.swipe_dist * 0.8 && dy > 2.0 * dx.abs() {
                (along(|s| s.1, 1.0) >= 0.8).then_some(GestureKind::SwipeDown)
            } else {
                None
            };
            if let Some(k) = hit {
                out.push(Gesture::new(k, t).at(b.1, b.2));
                self.swipe_until = t + self.cfg.swipe_cooldown_ms;
                self.trail.clear();
                self.hold_since = None;
                self.hold_fired = true; // a palm that has just swept does not also "hold"
                return;
            }
        }

        // Held palm: Open, and still, for hold_ms.
        if self.pose == Pose::Open {
            let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for p in &self.trail {
                x0 = x0.min(p.1);
                x1 = x1.max(p.1);
                y0 = y0.min(p.2);
                y1 = y1.max(p.2);
            }
            let still = (x1 - x0).max(y1 - y0) <= self.cfg.hold_still;
            if !still {
                self.hold_since = None;
                // Moving again re-arms the hold once the hand has been still.
                if self.trail.len() > 1 {
                    self.hold_fired = false;
                }
            } else if self.hold_since.is_none() {
                self.hold_since = Some(t);
            }
            if let Some(h0) = self.hold_since {
                if !self.hold_fired && t - h0 >= self.cfg.hold_ms {
                    self.hold_fired = true;
                    out.push(Gesture::new(GestureKind::PalmHold, t).at(c.0, c.1));
                }
            }
        }
    }

    fn two_hands(&mut self, t: u64, hands: &[Hand], shapes: &[Shape], out: &mut Vec<Gesture>) {
        // The two biggest hands.
        let mut idx: Vec<usize> = (0..hands.len()).collect();
        idx.sort_by(|&a, &b| shapes[b].palm.total_cmp(&shapes[a].palm));
        let (a, b) = (idx[0], idx[1]);
        if !(Self::open_ish(&shapes[a]) && Self::open_ish(&shapes[b])) {
            self.gaps.clear();
            return;
        }
        let (ca, cb) = (self.screen(shapes[a].center), self.screen(shapes[b].center));
        let gap = d(ca, cb);
        let mid = ((ca.0 + cb.0) / 2.0, (ca.1 + cb.1) / 2.0);
        self.gaps.push_back((t, gap, mid));
        while self
            .gaps
            .front()
            .is_some_and(|f| t - f.0 > self.cfg.spread_window_ms)
        {
            self.gaps.pop_front();
        }
        if t < self.spread_until || self.gaps.len() < 4 {
            return;
        }
        let min = self.gaps.iter().map(|g| g.1).fold(f32::MAX, f32::min);
        let ups = self
            .gaps
            .iter()
            .zip(self.gaps.iter().skip(1))
            .filter(|(p, q)| q.1 > p.1)
            .count() as f32
            / (self.gaps.len() - 1) as f32;
        if gap - min >= self.cfg.spread_grow && ups >= 0.7 {
            out.push(Gesture::new(GestureKind::Spread, t).at(mid.0, mid.1));
            self.spread_until = t + self.cfg.spread_cooldown_ms;
            self.gaps.clear();
        }
    }
}
