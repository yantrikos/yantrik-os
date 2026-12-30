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
        let weak = ui.as_weak();
        let page = ui.as_weak();
        crate::wire::open_screens::set_current(move || {
            page.upgrade().map(|ui| screen_seen(ui.get_current_screen(), crate::session_lock::is_locked()))
        });
        ui.on_screen_shown(move |shown| {
            // The one way off the lock is `unlocked()`, which takes the lock down first. Anything else that sets a screen while
            // it is up (a worker that ends late, a row left standing) finds the lock again before anything is drawn.
            if leaves_the_lock(shown, crate::session_lock::is_locked()) {
                tracing::warn!(screen_id = shown, "a screen was set while the desktop is locked; the lock stays");
                if let Some(ui) = weak.upgrade() {
                    ui.set_current_screen(LOCK_SCREEN);
                }
                return;
            }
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

/// The shell's own lock screen.
pub(crate) const LOCK_SCREEN: i32 = 3;

/// Whether showing `screen` would leave a lock that is still up.
pub(crate) fn leaves_the_lock(screen: i32, locked: bool) -> bool {
    locked && !crate::control::locked_screen(screen)
}

/// The screen as everyone but the drawing must take it: the lock while it is up, whatever `current-screen` says for a moment.
pub(crate) fn screen_seen(screen: i32, locked: bool) -> i32 {
    if leaves_the_lock(screen, locked) { LOCK_SCREEN } else { screen }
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

    /// The lock holds whatever sets the screen, and an unlocked desktop goes where it is sent.
    #[test]
    fn no_screen_leaves_a_lock_that_is_up() {
        for screen in [0, 1, 2, 4, 7, 9, 25] {
            assert!(leaves_the_lock(screen, true), "screen {screen}");
            assert!(!leaves_the_lock(screen, false), "screen {screen}");
            assert_eq!((screen_seen(screen, true), screen_seen(screen, false)), (LOCK_SCREEN, screen));
        }
        for screen in [3, 32] {
            assert!(!leaves_the_lock(screen, true) && screen_seen(screen, true) == screen, "a locked screen is no way off: {screen}");
        }
    }

    /// Both ways in take the lock down before they set the desktop, or the guard would keep the person out.
    #[test]
    fn both_ways_in_take_the_lock_down_first() {
        for (source, from) in [(include_str!("wire/callbacks.rs"), "\nfn unlocked("), (include_str!("wire/login.rs"), "Login successful")] {
            let body = &source[source.find(from).expect(from)..];
            let down = body.find("session_lock::screen_down()").expect("the lock is taken down");
            assert!(down < body.find("set_current_screen(").expect("a screen is set"), "{from}");
        }
    }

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
