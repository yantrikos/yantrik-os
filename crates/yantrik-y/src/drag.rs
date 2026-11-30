//! The drag, as a state machine with no Wayland and no UI in it, so every rule is a test.
//!
//! The person presses the Y's seed and drags. While the button is held a full-screen transparent
//! surface (the *overlay*) is on screen, and only then. This module decides what the drag asks the
//! compositor (`at`, at most 60 times a second), what is under the Y, and how it ends. The overlay
//! itself is held in [`Held`], which drops it on every way out: drop, cancel, error and lock.
//!
//! Nothing here asks for a picture: the picture is asked for after the release, by the same
//! `Flow::dropped` -> `Capture` -> `Bubble` path Super+Y takes ([`crate::flow`]).

use std::time::{Duration, Instant};

use crate::flow::Located;

/// The least time between two `at` requests: 60 a second at most.
pub const AT_EVERY: Duration = Duration::from_micros(16_667);
/// Serials of `at` requests carry this bit, so they cannot be taken for `focused` ones.
pub const SERIAL_BIT: u32 = 0x8000_0000;
/// A release is settled once the requests already sent are answered, or after this long.
pub const SETTLE_WITHIN: Duration = Duration::from_millis(500);

/// The words over a private window (the same ones the grey line says).
pub const PRIVATE_LABEL: &str = crate::flow::PRIVATE_LINE;
/// The line for a drop on the wallpaper (design/y-anywhere-2026-11-22.md, "Drag").
pub const WALLPAPER_LINE: &str = "That's the wallpaper. Lovely, but it has no questions.";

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
    Cancel(Why),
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
    serial: u32,
    outstanding: u32,
    pub hover: Hover,
    released: Option<Instant>,
}

impl Drag {
    pub fn new(cursor: (i32, i32)) -> Drag {
        Drag {
            cursor,
            sent: None,
            last_at: None,
            serial: 0,
            outstanding: 0,
            hover: Hover::Nothing,
            released: None,
        }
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
        self.serial = self.serial.wrapping_add(1) & !SERIAL_BIT;
        self.sent = Some(self.cursor);
        self.last_at = Some(now);
        self.outstanding += 1;
        Some(AtCall {
            serial: self.serial | SERIAL_BIT,
            x: self.cursor.0,
            y: self.cursor.1,
        })
    }

    /// The compositor named a window.
    pub fn window(&mut self, w: Located) {
        self.outstanding = self.outstanding.saturating_sub(1);
        // The desktop shell has no app id: a window that cannot say what it is is held back too.
        self.hover = if w.private || w.app.is_empty() {
            Hover::Private
        } else {
            Hover::Window(w)
        };
    }

    /// The compositor named nothing. `locked`: because the session is locked.
    pub fn none(&mut self, locked: bool) -> Option<Why> {
        self.outstanding = self.outstanding.saturating_sub(1);
        self.hover = Hover::Nothing;
        locked.then_some(Why::Locked)
    }

    fn outcome(&self) -> Outcome {
        match &self.hover {
            Hover::Window(w) => Outcome::Drop(w.clone()),
            Hover::Private => Outcome::Private,
            Hover::Nothing => Outcome::Wallpaper,
        }
    }

    /// Whether a released drag is still waiting for its last answers.
    pub fn settled(&self, now: Instant) -> bool {
        self.outstanding == 0
            || self
                .released
                .is_some_and(|t| now.saturating_duration_since(t) >= SETTLE_WITHIN)
    }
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

    /// Esc, an error, a lock: the overlay and the drag are gone, whatever state they were in.
    pub fn end(&mut self, why: Why) -> Outcome {
        self.overlay = None;
        self.drag = None;
        Outcome::Cancel(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn win(id: u32, app: &str, private: bool) -> Located {
        Located {
            id,
            app: app.into(),
            title: "Notes".into(),
            x: 100,
            y: 50,
            width: 400,
            height: 300,
            private,
        }
    }

    /// An overlay that counts how many are alive.
    struct Guard(Rc<Cell<i32>>);
    impl Guard {
        fn new(alive: &Rc<Cell<i32>>) -> Guard {
            alive.set(alive.get() + 1);
            Guard(alive.clone())
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    fn held(alive: &Rc<Cell<i32>>) -> Held<Guard> {
        let mut h = Held::default();
        h.begin(Guard::new(alive), Drag::new((10, 10)));
        assert_eq!(alive.get(), 1, "the overlay is up while the button is held");
        assert!(h.holding());
        h
    }

    #[test]
    fn at_is_asked_at_most_sixty_times_a_second() {
        let t0 = Instant::now();
        let mut d = Drag::new((0, 0));
        let mut asked = 0;
        // A pointer that reports every millisecond for two seconds, always somewhere new.
        for ms in 0..2000u64 {
            let now = t0 + Duration::from_millis(ms);
            if d.moved((ms as i32, 5), now).is_some() {
                asked += 1;
            }
        }
        assert!(asked <= 120, "{asked} in two seconds");
        assert!(asked >= 100, "{asked}: it still follows");
        // Two moves inside one interval: one request; the timer's poll sends the rest after it.
        let mut d = Drag::new((0, 0));
        assert!(d.moved((1, 1), t0).is_some());
        assert!(d.moved((2, 2), t0 + Duration::from_millis(5)).is_none());
        assert!(d.poll(t0 + Duration::from_millis(10)).is_none());
        let call = d.poll(t0 + AT_EVERY).expect("the last position is sent");
        assert_eq!((call.x, call.y), (2, 2));
        assert!(
            d.poll(t0 + AT_EVERY * 3).is_none(),
            "nothing new, nothing asked"
        );
    }

    #[test]
    fn at_serials_cannot_be_taken_for_focused_ones() {
        let t0 = Instant::now();
        let mut d = Drag::new((0, 0));
        let a = d.moved((1, 1), t0).unwrap();
        let b = d.moved((2, 2), t0 + AT_EVERY).unwrap();
        assert!(a.serial & SERIAL_BIT != 0 && b.serial & SERIAL_BIT != 0);
        assert_ne!(a.serial, b.serial);
    }

    #[test]
    fn the_label_names_the_window_and_never_a_private_ones() {
        assert_eq!(Hover::Nothing.label(), None);
        assert_eq!(
            Hover::Private.label().as_deref(),
            Some("That one's private, even from me.")
        );
        let l = Hover::Window(win(1, "org.yantrik.Notes", false))
            .label()
            .unwrap();
        assert_eq!(l, "Ask about Notes");
        // A private window's flag wins over its name, and an app that has no id is private too.
        let mut d = Drag::new((0, 0));
        d.window(win(2, "vault", true));
        assert_eq!(d.hover, Hover::Private);
        d.window(win(3, "", false));
        assert_eq!(d.hover, Hover::Private);
    }

    #[test]
    fn a_drop_over_a_window_ends_the_overlay_and_names_the_window() {
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        let t0 = Instant::now();
        let call = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
        assert_eq!(call.x, 200);
        h.drag_mut().unwrap().window(win(7, "notes", false));
        let out = h.release(t0 + Duration::from_millis(30)).unwrap();
        assert_eq!(out, Outcome::Drop(win(7, "notes", false)));
        assert_eq!(alive.get(), 0, "the overlay is gone on release");
        assert!(!h.alive());
    }

    #[test]
    fn a_drop_on_the_wallpaper_or_a_private_window_is_not_a_drop() {
        for (hover, want) in [
            (None, Outcome::Wallpaper),
            (Some(win(1, "vault", true)), Outcome::Private),
        ] {
            let alive = Rc::new(Cell::new(0));
            let mut h = held(&alive);
            let t0 = Instant::now();
            h.drag_mut().unwrap().moved((20, 20), t0).unwrap();
            match hover {
                Some(w) => h.drag_mut().unwrap().window(w),
                None => {
                    h.drag_mut().unwrap().none(false);
                }
            }
            assert_eq!(h.release(t0).unwrap(), want);
            assert_eq!(alive.get(), 0);
        }
        // Released before anything was asked: nothing is under the Y.
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        assert_eq!(h.release(Instant::now()).unwrap(), Outcome::Wallpaper);
        assert_eq!(alive.get(), 0);
    }

    #[test]
    fn the_last_answer_decides_and_a_release_waits_for_the_ones_in_flight() {
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        let t0 = Instant::now();
        h.drag_mut().unwrap().moved((20, 20), t0).unwrap();
        h.drag_mut().unwrap().window(win(1, "a", false));
        h.drag_mut()
            .unwrap()
            .moved((300, 20), t0 + AT_EVERY)
            .unwrap();
        // The button comes up with one request unanswered: the overlay goes, the outcome waits.
        assert_eq!(h.release(t0 + AT_EVERY), None);
        assert_eq!(alive.get(), 0, "the overlay does not wait for anything");
        assert!(h.alive() && !h.holding());
        assert!(
            h.drag_mut().unwrap().poll(t0 + AT_EVERY * 5).is_none(),
            "no `at` after the release"
        );
        h.drag_mut().unwrap().window(win(2, "b", false));
        assert_eq!(
            h.settle(t0 + AT_EVERY * 2),
            Some(Outcome::Drop(win(2, "b", false)))
        );
        assert!(!h.alive());
        // An answer that never comes does not hold the drop for ever.
        let mut h = held(&alive);
        h.drag_mut().unwrap().moved((1, 1), t0).unwrap();
        assert_eq!(h.release(t0), None);
        assert_eq!(h.settle(t0 + Duration::from_millis(100)), None);
        assert_eq!(h.settle(t0 + SETTLE_WITHIN), Some(Outcome::Wallpaper));
        assert_eq!(alive.get(), 0);
    }

    #[test]
    fn cancel_error_and_lock_each_destroy_the_overlay() {
        for why in [Why::Cancelled, Why::Error, Why::Locked] {
            let alive = Rc::new(Cell::new(0));
            let mut h = held(&alive);
            h.drag_mut().unwrap().moved((5, 5), Instant::now()).unwrap();
            assert_eq!(h.end(why), Outcome::Cancel(why));
            assert_eq!(alive.get(), 0, "{why:?}");
            assert!(!h.alive() && !h.holding());
        }
        // A lock the compositor reports mid-drag ends it through `none`.
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        let why = h.drag_mut().unwrap().none(true);
        assert_eq!(why, Some(Why::Locked));
        h.end(why.unwrap());
        assert_eq!(alive.get(), 0);
        // And a drag ended twice (an Esc after a release) is harmless.
        h.end(Why::Cancelled);
        assert_eq!(alive.get(), 0);
    }

    #[test]
    fn dropping_the_holder_drops_the_overlay() {
        let alive = Rc::new(Cell::new(0));
        let h = held(&alive);
        drop(h);
        assert_eq!(alive.get(), 0);
    }
}
