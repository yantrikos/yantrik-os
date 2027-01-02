//! What the base app window's bar asks for, done to the real window (#256).
//!
//! `AppWindow` in the UI kit draws an app's one title bar and asks for four things: move the
//! window, minimise it, maximise or restore it, close it. None of them can be done in Slint's
//! language, so the bar raises callbacks and [`window_chrome!`](crate::window_chrome) connects
//! them here. Each is a request to the compositor, which does the work, the way every desktop's
//! own title bar works: labwc moves and resizes the window, and keeps snapping it to the edges.
//!
//! Close is the one that is not a request to the compositor. It is the window's own close
//! request, the same event labwc's close button used to send, so an app that asks about unsaved
//! work (`on_close_requested`) is asked here too, and one that does not ask simply closes.

use slint::winit_030::WinitWindowAccessor;

#[doc(hidden)]
pub mod frame;

/// Hand the move to the compositor: it follows the pointer until the button is let go.
///
/// Called while the button that pressed on the bar is still down; the compositor needs that
/// press to start a move from (Wayland's `xdg_toplevel.move`). A window that is not on a winit
/// backend has no compositor to ask, and stays where it is.
pub fn drag(window: &slint::Window) {
    let moved = window.with_winit_window(|w| w.drag_window());
    match moved {
        Some(Ok(())) => {}
        Some(Err(_e)) => tracing::debug!("the compositor did not take the move"),
        None => tracing::debug!("not a winit window, so nothing to move"),
    }
}

/// Put the window away, into the taskbar.
///
/// Straight to winit, not through `Window::set_minimized`. Slint records "minimised" when asked,
/// and Wayland never tells a window it has been brought back, so that record stayed true after
/// the first time: every later Minimise looked like no change and was never sent, and while Slint
/// believed the window minimised it stopped following the compositor's maximise and restore.
/// Found on VM 520 with a protocol trace: the first Minimise sent `xdg_toplevel.set_minimized`,
/// the second sent nothing, and Restore after it did nothing either.
pub fn minimize(window: &slint::Window) {
    if window
        .with_winit_window(|w| w.set_minimized(true))
        .is_none()
    {
        window.set_minimized(true);
    }
}

/// Ask for a window to come back from the taskbar and take focus, for a second launch of its app.
///
/// A request, which Wayland may decline: a client cannot raise itself without a token from the
/// compositor. The shell raises the window as well when the second launch exits
/// (`wire::dock::exit_verdict`); this is what a window whose app was started from a terminal gets.
pub fn bring_back(window: &slint::Window) {
    let asked = window.with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
    });
    if asked.is_none() {
        window.set_minimized(false);
    }
}

/// Maximise a window that is not, restore one that is. Returns what it asked for.
///
/// Straight to winit, for the reason [`minimize`] gives: `slint::Window::set_maximized` records
/// the answer in Slint and sends the request only on a change in that record, so the record and
/// the compositor drift apart, and labwc never saw `xdg_toplevel.set_maximized` (`wlrctl toplevel
/// list state:maximized` was empty after the button, #1419). winit asks the compositor every
/// time, and its `is_maximized` is the state the compositor last configured, which is what the
/// toggle must read.
/// Whether the compositor has the window maximized: winit's record of the last configure when
/// there is one, else Slint's. A function, so the macro needs no trait in scope where it expands.
pub fn is_maximized(window: &slint::Window) -> bool {
    window.with_winit_window(|w| w.is_maximized()).unwrap_or_else(|| window.is_maximized())
}

pub fn toggle_maximize(window: &slint::Window) -> bool {
    let asked = window.with_winit_window(|w| {
        let maximize = !w.is_maximized();
        w.set_maximized(maximize);
        maximize
    });
    asked.unwrap_or_else(|| {
        let maximize = !window.is_maximized();
        window.set_maximized(maximize);
        maximize
    })
}

/// Fill the whole screen, or go back to the size and place the window had before. The compositor
/// keeps that size, so nothing here remembers it, and its own keys (the launcher, Alt+Tab) go on
/// working. Straight to winit, for the reason [`minimize`] gives.
pub fn fill_screen(window: &slint::Window, fill: bool) {
    use slint::winit_030::winit::window::Fullscreen;
    let asked = window.with_winit_window(|w| {
        w.set_fullscreen(fill.then_some(Fullscreen::Borderless(None)));
    });
    if asked.is_none() {
        window.set_fullscreen(fill);
    }
}

/// Show the pointer over the window, or hide it. Slint's own `mouse-cursor: none` is read only when
/// the pointer moves, so a pointer that is to go away while it rests is hidden here. It shows
/// again as soon as Slint gives it another shape.
pub fn show_pointer(window: &slint::Window, shown: bool) {
    let _ = window.with_winit_window(|w| w.set_cursor_visible(shown));
}

/// Ask the window to close, through the app's own close request.
pub fn close(window: &slint::Window) {
    let _ = window.dispatch_event(slint::platform::WindowEvent::CloseRequested);
}

/// Call `f` each time the window becomes the active one: brought back to the front, clicked into,
/// or switched to. For a window that has to check something it may have missed while the person
/// was elsewhere (Calendar asks whether the date has turned). A window that is not on a winit
/// backend is never told, and `f` is never called.
///
/// Not for a window the framework runs: it hears this as `Event::Activated`, and winit keeps one
/// event hook per window, so calling this on such a window would replace the framework's.
pub fn on_activated(window: &slint::Window, mut f: impl FnMut() + 'static) {
    on_focus_changed(window, move |focused| {
        if focused {
            f();
        }
    });
}

/// Call `f` with `true` each time the window gains the keyboard from the window manager and
/// `false` each time it loses it (winit's `Focused`), as winit reports it: a repeat is passed on
/// as it came. Slint still handles every event itself. A window that is not on a winit backend
/// is never told. The window's one winit hook: a later call replaces an earlier one.
pub fn on_focus_changed(window: &slint::Window, f: impl FnMut(bool) + 'static) {
    hear(window, f, || {});
}

/// The framework's one winit hook on a window it runs: `focused` with each `Focused`, as
/// [`on_focus_changed`] passes it on, and `drawn` at each `RedrawRequested`, a frame the window
/// is about to draw. On Wayland that is a frame the compositor let it draw: winit holds a redraw
/// until the compositor's frame callback, which a minimised or covered window is not sent, so a
/// window off screen hears none. Slint still handles every event itself.
pub(crate) fn hear(
    window: &slint::Window,
    mut focused: impl FnMut(bool) + 'static,
    mut drawn: impl FnMut() + 'static,
) {
    use slint::winit_030::{winit::event::WindowEvent, EventResult};
    window.on_winit_window_event(move |w, event| {
        match event {
            WindowEvent::Focused(now) => {
                // The compositor's activation, to the window's own bar (`WindowChrome.active`).
                notify_active(w, *now);
                focused(*now)
            }
            WindowEvent::RedrawRequested => drawn(),
            _ => {}
        }
        EventResult::Propagate
    });
}

thread_local! {
    /// Who wants the compositor's activation word for a window, keyed by the window's address.
    /// winit keeps one event hook per window and the framework owns it (`hear`), so a second
    /// listener cannot take it: it registers here and the framework's hook passes the word on.
    static ACTIVE: std::cell::RefCell<Vec<(usize, Box<dyn FnMut(bool) -> bool>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn key(window: &slint::Window) -> usize {
    window as *const slint::Window as usize
}

/// Call `f` with `true` when the compositor makes `window` the active one and `false` when it
/// takes that away, for the window's own bar (`WindowChrome.active`). Unlike [`on_focus_changed`]
/// this does not take the window's winit hook, so it is safe on a window the framework runs and
/// on one it does not: it hears the word where the framework's hook (or another) passes it on.
///
/// `f` returns whether it is still wanted. A listener that returns `false` (its window has been
/// dropped, so the weak handle it holds no longer upgrades) is removed on the spot, so a window
/// allocated later at the same address never inherits it: the stale one is asked first, answers
/// that it is gone and does nothing to the new window.
pub fn on_active_changed(window: &slint::Window, f: impl FnMut(bool) -> bool + 'static) {
    register_active(key(window), f);
}

fn register_active(k: usize, f: impl FnMut(bool) -> bool + 'static) {
    ACTIVE.with(|a| a.borrow_mut().push((k, Box::new(f))));
}

fn notify_active(window: &slint::Window, active: bool) {
    notify_key(key(window), active);
}

fn notify_key(k: usize, active: bool) {
    // Taken out while it runs, so a listener that registers another does not re-enter the borrow.
    let mut mine = ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        let (keep, take): (Vec<_>, Vec<_>) = a.drain(..).partition(|(w, _)| *w != k);
        *a = keep;
        take
    });
    mine.retain_mut(|(_, f)| f(active));
    ACTIVE.with(|a| a.borrow_mut().extend(mine));
}

/// Connect an `AppWindow`'s bar to its window. Once, after the component is made, in a crate
/// whose root `.slint` exports the kit's `WindowChrome` global:
///
/// ```rust,ignore
/// let ui = NotesApp::new()?;
/// yantrik_app::window_chrome!(ui);
/// ```
///
/// A macro because every app's `WindowChrome` is a type of its own, generated into that app's
/// crate from the kit's `.slint`; a macro names it where the app can see it.
#[macro_export]
macro_rules! window_chrome {
    ($ui:expr) => {{
        use $crate::slint::ComponentHandle as _;
        let ui = &$ui;
        let chrome = ui.global::<WindowChrome>();
        let weak = ui.as_weak();
        chrome.on_drag(move || {
            if let Some(ui) = weak.upgrade() {
                $crate::chrome::drag(ui.window());
            }
        });
        let weak = ui.as_weak();
        chrome.on_minimize(move || {
            if let Some(ui) = weak.upgrade() {
                $crate::chrome::minimize(ui.window());
            }
        });
        let weak = ui.as_weak();
        chrome.on_toggle_maximize(move || {
            if let Some(ui) = weak.upgrade() {
                let maximized = $crate::chrome::toggle_maximize(ui.window());
                ui.global::<WindowChrome>().set_maximized(maximized);
            }
        });
        let weak = ui.as_weak();
        chrome.on_close(move || {
            if let Some(ui) = weak.upgrade() {
                $crate::chrome::close(ui.window());
            }
        });
        // The compositor's activation word: a window behind recedes (`WindowChrome.active`).
        let weak = ui.as_weak();
        $crate::chrome::on_active_changed(ui.window(), move |active| match weak.upgrade() {
            Some(ui) => {
                ui.global::<WindowChrome>().set_active(active);
                true
            }
            // The window is gone: this listener is dropped, and cannot reach a later window.
            None => false,
        });
        let weak = ui.as_weak();
        let mut frame = $crate::chrome::frame::Frame::new();
        chrome.on_resized(move || {
            if let Some(ui) = weak.upgrade() {
                let chrome = ui.global::<WindowChrome>();
                let state = frame.sync(ui.window(), chrome.get_frame_radius());
                if state.maximized != chrome.get_maximized() {
                    chrome.set_maximized(state.maximized);
                }
                if state.fullscreen != chrome.get_fullscreen() {
                    chrome.set_fullscreen(state.fullscreen);
                }
                if state.tiled != chrome.get_tiled() {
                    chrome.set_tiled(state.tiled);
                }
            }
        });
    }};
}

#[cfg(test)]
mod active_listener_tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    /// A listener whose window is gone says so and is removed: a window allocated later at the
    /// same address is never reached by it, and its own listener still hears.
    #[test]
    fn a_listener_that_reports_its_window_gone_is_dropped_and_never_reaches_a_later_window() {
        let heard_old = Rc::new(Cell::new(0));
        let alive = Rc::new(Cell::new(true));
        let (h, a) = (heard_old.clone(), alive.clone());
        register_active(0xA11CE, move |_| {
            if a.get() {
                h.set(h.get() + 1);
                true
            } else {
                false
            }
        });
        notify_key(0xA11CE, false);
        assert_eq!(heard_old.get(), 1);
        // The window is dropped; a new one lands on the same address and registers its own.
        alive.set(false);
        let heard_new = Rc::new(Cell::new(0));
        let h = heard_new.clone();
        register_active(0xA11CE, move |_| {
            h.set(h.get() + 1);
            true
        });
        notify_key(0xA11CE, true);
        notify_key(0xA11CE, false);
        assert_eq!(heard_old.get(), 1, "the dropped window's listener heard nothing more");
        assert_eq!(heard_new.get(), 2, "the new window's listener hears every word");
        let left = ACTIVE.with(|a| a.borrow().iter().filter(|(k, _)| *k == 0xA11CE).count());
        assert_eq!(left, 1, "the stale listener was removed");
        ACTIVE.with(|a| a.borrow_mut().clear());
    }
}
