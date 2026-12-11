//! Timers that run only while what they serve is shown or in flight (#1615).
//!
//! A repeating `slint::Timer` that always runs wakes the UI thread at rest for nothing. A
//! [`Ticker`] is started by the event that gives it work ([`Ticker::wake`]) and stops itself the
//! first time its work says nothing is left. Screen-bound ones are woken by [`on_screen`], which
//! the shell's own `changed current-screen` reports through `screen-shown`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use crate::App;

/// The rule every ticker answers to: it runs only when something is shown or pending.
pub fn needed(shown: bool, pending: bool) -> bool {
    shown || pending
}

struct Inner {
    name: &'static str,
    every: Duration,
    timer: Timer,
    /// One pass of the work. Returns whether another pass is wanted.
    work: Box<dyn Fn() -> bool>,
}

/// A repeating timer that is stopped until woken and stops itself when its work is done.
#[derive(Clone)]
pub struct Ticker(Rc<Inner>);

impl Ticker {
    /// `name` is the census name (`concat!(file!(), ":", line!())` at the call site).
    pub fn new(name: &'static str, every: Duration, work: impl Fn() -> bool + 'static) -> Self {
        Ticker(Rc::new(Inner { name, every, timer: Timer::default(), work: Box::new(work) }))
    }

    /// Start ticking if stopped; one pass runs at once, so what woke it is shown without waiting.
    pub fn wake(&self) {
        if self.0.timer.running() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        self.0.timer.start(TimerMode::Repeated, self.0.every, move || {
            let Some(inner) = weak.upgrade() else { return };
            crate::timer_census::tick(inner.name);
            if !(inner.work)() {
                inner.timer.stop();
            }
        });
        let weak = Rc::downgrade(&self.0);
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(inner) = weak.upgrade() {
                if inner.timer.running() {
                    crate::timer_census::tick(inner.name);
                }
                if inner.timer.running() && !(inner.work)() {
                    inner.timer.stop();
                }
            }
        });
    }

    pub fn running(&self) -> bool {
        self.0.timer.running()
    }
}

type Handler = Box<dyn Fn()>;

thread_local! {
    static SCREENS: RefCell<Vec<(i32, Handler)>> = RefCell::new(Vec::new());
    static INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Install the one `screen-shown` handler (Slint keeps only one). Called once from `wire_all`
/// before any screen is wired, so the shell's window stack (#1653) hears every screen change
/// whatever order the screens' own wiring runs in.
pub fn install(ui: &App) {
    if !INSTALLED.with(|i| i.replace(true)) {
        ui.on_screen_shown(|shown| {
            // The shell's window stack hears a screen put away or shown at once, from here, and
            // not only on the dock's next refresh (#1653).
            crate::wire::open_screens::feed_stack(shown);
            // And the dock draws its tile for a screen shown for the first time at once, in the
            // same turn, and does not wait for the next tick or window event (#1653).
            crate::wire::dock_live::changed();
            SCREENS.with(|s| {
                for (screen, f) in s.borrow().iter() {
                    if *screen == shown {
                        f();
                    }
                }
            });
        });
    }
}

/// Run `f` each time `screen` becomes the current screen. If it is current now, run it now.
/// [`install`] must have run (it is the first thing `wire_all` does); this does not install.
pub fn on_screen(ui: &App, screen: i32, f: impl Fn() + 'static) {
    if ui.get_current_screen() == screen {
        f();
    }
    SCREENS.with(|s| s.borrow_mut().push((screen, Box::new(f))));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The handler that feeds the stack a screen also asks the dock to refresh, in the same turn.
    #[test]
    fn a_shown_screen_feeds_the_stack_and_asks_the_dock_to_refresh() {
        let src = include_str!("at_rest.rs");
        let body = &src[src.find("pub fn install").unwrap()..];
        let body = &body[..body.find("pub fn on_screen").unwrap()];
        let fed = body.find("feed_stack(shown)").expect("feeds the stack");
        let refresh = body.find("dock_live::changed()").expect("asks the dock to refresh");
        assert!(fed < refresh);
    }

    #[test]
    fn nothing_shown_and_nothing_pending_is_stopped() {
        assert!(!needed(false, false));
        assert!(needed(true, false));
        assert!(needed(false, true));
    }
}
