//! Hands in the air (#1781, step 2): hand landmarks on the machine, a gesture classifier over
//! landmark streams, and named gestures over a private socket.
//!
//! The rules of the epic bind this crate:
//! * off until the person turns gesture mode on; the camera is open only while it is on, and with
//!   it off there is no worker thread and no timer ([`service`]);
//! * frames and landmarks never leave the process: the only thing the socket can be given is a
//!   [`Gesture`] (a name, a point, a time), and the only writer is [`socket::Hub::broadcast`];
//! * a gesture is a pointer, not a key: this crate never says "press"; it says "pinch at x,y".
//!
//! The library needs no camera: [`stream`] replays recorded landmark streams and [`synth`] makes
//! them. The heavy parts are feature-gated: `models` (palm detection and 21-point landmarks on
//! `tract`) and `camera` (V4L2).

pub mod classify;
pub mod service;
pub mod socket;
pub mod stream;
pub mod synth;
pub mod types;

#[cfg(feature = "models")]
pub mod engine;

#[cfg(feature = "camera")]
pub mod capture;

pub use classify::{Classifier, Config};
pub use types::{Gesture, GestureKind, Hand, Phase};
