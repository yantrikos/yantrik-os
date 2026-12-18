//! The few types that cross a module: a hand (inside the process only) and a gesture (the only
//! thing that may leave it).

use serde::{Deserialize, Serialize};

/// Where in a hand's 21 landmarks the parts are (MediaPipe's numbering).
pub mod lm {
    pub const WRIST: usize = 0;
    pub const THUMB_TIP: usize = 4;
    pub const INDEX_MCP: usize = 5;
    pub const INDEX_PIP: usize = 6;
    pub const INDEX_TIP: usize = 8;
    pub const MIDDLE_MCP: usize = 9;
    pub const MIDDLE_PIP: usize = 10;
    pub const MIDDLE_TIP: usize = 12;
    pub const RING_MCP: usize = 13;
    pub const RING_PIP: usize = 14;
    pub const RING_TIP: usize = 16;
    pub const PINKY_MCP: usize = 17;
    pub const PINKY_PIP: usize = 18;
    pub const PINKY_TIP: usize = 20;
}

/// One hand: 21 landmarks in the camera image, x and y in 0..1 (x to the right, y down), z a
/// relative depth. Never serialised onto the socket; `Serialize` exists only for the recorded
/// test streams ([`crate::stream`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Hand {
    pub pts: [[f32; 3]; 21],
    /// How sure the model is that this is a hand, 0..1.
    pub score: f32,
}

impl Hand {
    pub fn xy(&self, i: usize) -> (f32, f32) {
        (self.pts[i][0], self.pts[i][1])
    }
}

/// The gestures of the first set (#1781).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureKind {
    Point,
    Pinch,
    PinchDrag,
    PalmHold,
    SwipeLeft,
    SwipeRight,
    SwipeDown,
    Spread,
}

impl GestureKind {
    pub fn name(self) -> &'static str {
        match self {
            GestureKind::Point => "point",
            GestureKind::Pinch => "pinch",
            GestureKind::PinchDrag => "pinch_drag",
            GestureKind::PalmHold => "palm_hold",
            GestureKind::SwipeLeft => "swipe_left",
            GestureKind::SwipeRight => "swipe_right",
            GestureKind::SwipeDown => "swipe_down",
            GestureKind::Spread => "spread",
        }
    }
}

/// A drag has a beginning, a middle and an end; nothing else has a phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Start,
    Move,
    End,
}

/// A named gesture: the whole of what this service says. `x`,`y` are screen space, 0..1, already
/// mirrored (the person's right is the screen's right). `t` is milliseconds on the source's clock.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gesture {
    pub g: GestureKind,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub y: Option<f32>,
    /// Only on `pinch_drag`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub p: Option<Phase>,
    pub t: u64,
}

impl Gesture {
    pub fn new(g: GestureKind, t: u64) -> Self {
        Gesture {
            g,
            x: None,
            y: None,
            p: None,
            t,
        }
    }
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.x = Some(round3(x));
        self.y = Some(round3(y));
        self
    }
    pub fn phase(mut self, p: Phase) -> Self {
        self.p = Some(p);
        self
    }
    /// One line of the wire, with its newline.
    pub fn wire(&self) -> String {
        let mut s = serde_json::to_string(self).expect("a gesture is plain data");
        s.push('\n');
        s
    }
}

fn round3(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 1000.0).round() / 1000.0
}
