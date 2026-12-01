//! The drag, as a state machine with no Wayland and no UI in it, so every rule is a test.
//!
//! The person presses the Y's seed and drags. While the button is held a full-screen transparent
//! surface (the *overlay*) is on screen, and only then. This module decides what the drag asks the
//! compositor (`at`, at most 60 times a second), what is under the Y, and how it ends. The overlay
//! itself is held in [`Held`], which drops it on every way out: drop, cancel, error and lock.
//!
//! Nothing here asks for a picture: the picture is asked for after the release, by the same
//! `Flow::dropped` -> `Capture` -> `Bubble` path Super+Y takes ([`crate::flow`]).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::flow::Located;

/// The least time between two `at` requests: 60 a second at most.
pub const AT_EVERY: Duration = Duration::from_micros(16_667);
/// Serials of `at` requests carry this bit, so they cannot be taken for `focused` ones.
pub const SERIAL_BIT: u32 = 0x8000_0000;
/// A release is settled once the requests already sent are answered, or after this long.
pub const SETTLE_WITHIN: Duration = Duration::from_millis(500);
/// A held drag that hears no pointer event for this long is over (`Why::Error`): a hard ceiling,
/// so a lost release can never leave the overlay up. Long enough to pause over the label.
pub const HELD_CEILING: Duration = Duration::from_secs(15);
/// Said when the ceiling ends a drag, so the reset is not silent.
pub const LOST_HOLD_LINE: &str = "Lost hold of that one. Try again?";
/// A drop counts only if the release is this close (px) to the point the answer was for: the
/// compositor's own `NEAR_CURSOR_PX`.
pub const NEAR_CURSOR_PX: i64 = 8;
/// A serial is `SERIAL_BIT`, then the drag's generation (7 bits), then a counter (24 bits).
const GEN_SHIFT: u32 = 24;
const COUNTER_MASK: u32 = (1 << GEN_SHIFT) - 1;
/// The generation the next drag takes, so one drag's answers are not taken for another's.
static NEXT_GEN: AtomicU32 = AtomicU32::new(1);

/// The words over a private window (the same ones the grey line says).
pub const PRIVATE_LABEL: &str = crate::flow::PRIVATE_LINE;
/// The line for a drop on the wallpaper (design/y-anywhere-2026-11-22.md, "Drag").
pub const WALLPAPER_LINE: &str = "That's the wallpaper. Lovely, but it has no questions.";

/// The line when the compositor says the gesture was not the computer's own mouse or keyboard
/// (a remote desktop, or a program faking input). One line for both: labwc cannot tell them
/// apart, and the second sentence is true either way.
pub const NOT_PHYSICAL_LINE: &str = "I can't look over remote desktop yet. I only follow this computer's own mouse and keyboard, so nothing else can point for you.";

/// What is under the Y.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hover {
    Nothing,
    Private,
    Window(Located),
}

impl Hover {
    /// The one-line label for the halo. Never the title of a private window.
    pub fn label(&self) -> Option<String> {
        match self {
            Hover::Nothing => None,
            Hover::Private => Some(PRIVATE_LABEL.to_string()),
            Hover::Window(w) => Some(format!("Ask about {}", crate::flow::window_name(w))),
        }
    }
}

/// Why a drag ended without a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Esc, or a right-button press.
    Cancelled,
    /// The overlay or the pointer went away under it.
    Error,
    /// The session was locked.
    Locked,
    /// The compositor said the drag was not made by this computer's own pointer.
    NotPhysical,
}

/// How a drag ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Released over a window that may be asked about.
    Drop(Located),
    /// Released over a private window.
    Private,
    /// Released over the wallpaper, or over nothing.
    Wallpaper,
    /// The compositor refused the drag as not physical: not the wallpaper, whatever is under it.
    NotPhysical,
    Cancel(Why),
}

/// What kind of `none` answered an `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoneKind {
    /// Any reason that has no line of its own.
    Other,
    Locked,
    /// Version 2: the drag was not wholly this computer's own pointer.
    NotPhysical,
}

/// An `at` request to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtCall {
    pub serial: u32,
    pub x: i32,
    pub y: i32,
}

/// One drag.
#[derive(Debug)]
pub struct Drag {
    /// The cursor, in layout coordinates.
    pub cursor: (i32, i32),
    sent: Option<(i32, i32)>,
    last_at: Option<Instant>,
    /// This drag's generation, already in place in the serial's upper bits.
    generation: u32,
    /// The counter of the last `at` sent, and the highest answered; equal means all are in.
    counter: u32,
    answered: u32,
    /// The point each unanswered serial's counter was sent for.
    asked: Vec<(u32, (i32, i32))>,
    /// The point the accepted answer was for.
    answered_at: Option<(i32, i32)>,
    pub hover: Hover,
    /// The compositor answered `not_physical` to one of this drag's requests. Final: a drop
    /// after it is never a drop on a window, and says why, not the wallpaper line.
    refused: bool,
    released: Option<Instant>,
    /// Where the button came up: what the drop is judged on.
    release_at: Option<(i32, i32)>,
    /// When the pointer last said anything.
    last_event: Option<Instant>,
}

impl Drag {
    pub fn new(cursor: (i32, i32)) -> Drag {
        Drag {
            cursor,
            sent: None,
            last_at: None,
            generation: (NEXT_GEN.fetch_add(1, Ordering::Relaxed) & 0x7f) << GEN_SHIFT,
            counter: 0,
            answered: 0,
            asked: Vec::new(),
            answered_at: None,
            hover: Hover::Nothing,
            refused: false,
            released: None,
            release_at: None,
            last_event: Some(Instant::now()),
        }
    }

    /// The pointer said something (motion, a button, anything): the ceiling starts again.
    pub fn touch(&mut self, now: Instant) {
        self.last_event = Some(now);
    }

    fn owns(&self, serial: u32) -> bool {
        serial & SERIAL_BIT != 0
            && serial & !SERIAL_BIT & !COUNTER_MASK == self.generation
            && (1..=self.counter).contains(&(serial & COUNTER_MASK))
    }

    /// The cursor moved. Returns the `at` request that is due, if any.
    pub fn moved(&mut self, cursor: (i32, i32), now: Instant) -> Option<AtCall> {
        self.cursor = cursor;
        self.poll(now)
    }

    /// The `at` request that is due now, if any: the cursor is somewhere new and the last request
    /// was at least [`AT_EVERY`] ago. Called on every move and by the drag's own timer, so the
    /// last position is sent too.
    pub fn poll(&mut self, now: Instant) -> Option<AtCall> {
        if self.released.is_some() || self.sent == Some(self.cursor) {
            return None;
        }
        if self
            .last_at
            .is_some_and(|t| now.saturating_duration_since(t) < AT_EVERY)
        {
            return None;
        }
        self.counter = (self.counter + 1) & COUNTER_MASK;
        if self.counter == 0 {
            // Sixteen million requests in one drag: no more.
            self.counter = COUNTER_MASK;
            return None;
        }
        self.sent = Some(self.cursor);
        self.asked.push((self.counter, self.cursor));
        self.last_at = Some(now);
        Some(AtCall {
            serial: SERIAL_BIT | self.generation | self.counter,
            x: self.cursor.0,
            y: self.cursor.1,
        })
    }

    /// Whether an answer is to be taken: it answers a request this drag sent, and is not older
    /// than one already taken. Takes it into account.
    fn accept(&mut self, serial: u32) -> bool {
        if !self.owns(serial) || serial & COUNTER_MASK <= self.answered {
            return false;
        }
        let counter = serial & COUNTER_MASK;
        self.answered = counter;
        if let Some(i) = self.asked.iter().position(|(c, _)| *c == counter) {
            self.answered_at = Some(self.asked[i].1);
        }
        self.asked.retain(|(c, _)| *c > counter);
        true
    }

    /// The compositor named a window. Ignored if this drag did not ask.
    pub fn window(&mut self, serial: u32, w: Located) {
        if !self.accept(serial) {
            return;
        }
        // The compositor's hit area for a window includes an invisible margin (shadow, resize
        // border). An answer whose rectangle does not hold the point it was for names nothing:
        // the same rule the drop uses, so the halo, the label and the drop agree.
        if self.answered_at.is_some_and(|p| !inside(&w, p)) {
            self.hover = Hover::Nothing;
            return;
        }
        // The desktop shell has no app id: a window that cannot say what it is is held back too.
        self.hover = if w.private || w.app.is_empty() {
            Hover::Private
        } else {
            Hover::Window(w)
        };
    }

    /// The compositor named nothing. `locked`: because the session is locked.
    pub fn none(&mut self, serial: u32, locked: bool) -> Option<Why> {
        if !self.accept(serial) {
            return None;
        }
        self.hover = Hover::Nothing;
        locked.then_some(Why::Locked)
    }

    /// The compositor answered `not_physical`. Ends a held drag at once; a released one gives
    /// [`Outcome::NotPhysical`] when it settles.
    pub fn not_physical(&mut self, serial: u32) -> Option<Why> {
        if !self.accept(serial) {
            return None;
        }
        self.hover = Hover::Nothing;
        self.refused = true;
        self.released.is_none().then_some(Why::NotPhysical)
    }

    fn outcome(&self) -> Outcome {
        if self.refused {
            return Outcome::NotPhysical;
        }
        match &self.hover {
            // The window the halo last showed, and only if the button came up on it, near the
            // point the compositor answered for (a window may have moved since).
            Hover::Window(w)
                if self.release_at.is_some_and(|p| {
                    inside(w, p) && self.answered_at.is_some_and(|a| near(a, p))
                }) =>
            {
                Outcome::Drop(w.clone())
            }
            Hover::Window(_) => Outcome::Wallpaper,
            Hover::Private => Outcome::Private,
            Hover::Nothing => Outcome::Wallpaper,
        }
    }

    /// Whether a released drag is still waiting for the answer to the last request it sent.
    pub fn settled(&self, now: Instant) -> bool {
        self.answered == self.counter
            || self
                .released
                .is_some_and(|t| now.saturating_duration_since(t) >= SETTLE_WITHIN)
    }
}

/// Whether two points are within [`NEAR_CURSOR_PX`] of each other.
fn near((ax, ay): (i32, i32), (bx, by): (i32, i32)) -> bool {
    let (dx, dy) = (i64::from(ax) - i64::from(bx), i64::from(ay) - i64::from(by));
    dx * dx + dy * dy <= NEAR_CURSOR_PX * NEAR_CURSOR_PX
}

/// Whether a point is inside a window's rectangle.
fn inside(w: &Located, (x, y): (i32, i32)) -> bool {
    let (x, y) = (i64::from(x), i64::from(y));
    let (wx, wy) = (i64::from(w.x), i64::from(w.y));
    x >= wx && y >= wy && x < wx + i64::from(w.width) && y < wy + i64::from(w.height)
}

/// The overlay and the drag it belongs to. `S` is the surface; whatever it is, it is dropped on
/// every way out, and not before the person lets go (or one of the others happens).
pub struct Held<S> {
    overlay: Option<S>,
    drag: Option<Drag>,
}

impl<S> Default for Held<S> {
    fn default() -> Self {
        Held {
            overlay: None,
            drag: None,
        }
    }
}

impl<S> Held<S> {
    /// The button went down on the seed: the overlay goes up with the drag.
    pub fn begin(&mut self, overlay: S, drag: Drag) {
        self.overlay = Some(overlay);
        self.drag = Some(drag);
    }

    /// Whether the button is held (a drag that is not yet released).
    pub fn holding(&self) -> bool {
        self.overlay.is_some()
    }

    /// Whether any part of a drag is alive: held, or released and waiting for answers.
    pub fn alive(&self) -> bool {
        self.drag.is_some()
    }

    pub fn overlay(&self) -> Option<&S> {
        self.overlay.as_ref()
    }

    pub fn overlay_mut(&mut self) -> Option<&mut S> {
        self.overlay.as_mut()
    }

    pub fn drag(&self) -> Option<&Drag> {
        self.drag.as_ref()
    }

    pub fn drag_mut(&mut self) -> Option<&mut Drag> {
        self.drag.as_mut()
    }

    /// The button came up. The overlay goes at once; the outcome is given now if no answer is
    /// outstanding, else by [`Held::settle`] when they are in.
    pub fn release(&mut self, now: Instant) -> Option<Outcome> {
        self.overlay = None;
        let d = self.drag.as_mut()?;
        d.released = Some(now);
        d.release_at = Some(d.cursor);
        self.settle(now)
    }

    /// The outcome of a released drag once its answers are in (or it has waited long enough).
    pub fn settle(&mut self, now: Instant) -> Option<Outcome> {
        let d = self.drag.as_ref()?;
        if d.released.is_none() || !d.settled(now) {
            return None;
        }
        let out = d.outcome();
        self.drag = None;
        Some(out)
    }

    /// Whether a held drag has heard nothing from the pointer for [`HELD_CEILING`].
    pub fn stuck(&self, now: Instant) -> bool {
        self.overlay.is_some()
            && self.drag.as_ref().is_some_and(|d| {
                d.last_event
                    .is_some_and(|t| now.saturating_duration_since(t) >= HELD_CEILING)
            })
    }

    /// Esc, an error, a lock: the overlay and the drag are gone, whatever state they were in.
    pub fn end(&mut self, why: Why) -> Outcome {
        self.overlay = None;
        self.drag = None;
        Outcome::Cancel(why)
    }
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;
