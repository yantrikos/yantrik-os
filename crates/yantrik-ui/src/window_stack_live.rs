//! The shell's one stack of open windows and screens, live (#1653).
//!
//! The pure rules are `yantrik_shell_core::window_stack`. This module keeps the one instance, feeds
//! it from the three places that know something (the compositor's stream: app windows, minimised
//! marks and who has focus; `open_screens`: which screen the shell shows and which closed; the
//! shell's own deliberate raises), and carries out what it says when the compositor's front is not
//! what the stack says.
//!
//! No loop: the requests the plan makes cause focus events, and those events come back through
//! [`stream`]. By then the compositor's front is what the stack says, so [`Stack::matches`] is true
//! and nothing is asked. A plan that is still not matched (a request the compositor ignored) is held
//! back by [`Gate`] for [`Gate::HOLD_MS`] instead of being repeated on every event.

use std::sync::Mutex;
use std::time::Instant;

use yantrik_shell_core::window_stack::{Click, Compositor, Gate, Key, Request, Stack};

struct Live {
    stack: Stack,
    gate: Gate,
    /// The compositor's front as of the last event.
    front: Compositor,
    /// The shell shows the desktop or a window screen (not boot, lock, login): only then is the
    /// stack the screen.
    applies: bool,
    /// The screen the shell showed at the last reading. The stack is told only when it CHANGES:
    /// every dock refresh reads the same screen again, and treating each reading as "this screen
    /// was just brought forward" put Settings back above an app the person had just clicked
    /// (VM 541, round 2).
    last_screen: Option<Option<i32>>,
    /// An app window has been seen: until then the stack knows nothing of the compositor.
    seen: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn with<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut g = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let live = g.get_or_insert_with(|| Live { stack: Stack::new(), gate: Gate::default(), front: Compositor::Unknown, applies: true, last_screen: None, seen: false });
    f(live)
}

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// After a change: the requests to make, when the compositor's front is not what the stack says.
fn due(l: &mut Live) -> Vec<Request> {
    if !l.applies || l.front == Compositor::Unknown || l.stack.matches(l.front) {
        return Vec::new();
    }
    let plan = l.stack.plan();
    if l.gate.allow(&plan, now_ms()) {
        plan
    } else {
        Vec::new()
    }
}

/// Carry the requests out off the calling thread: raising the shell asks `wlrctl` and waits.
fn carry_out(plan: Vec<Request>) {
    if plan.is_empty() {
        return;
    }
    tracing::debug!(?plan, "putting the screen back as the stack says");
    let _ = std::thread::Builder::new().name("yos-restack".to_string()).spawn(move || {
        for request in plan {
            match request {
                // The shell's screen is already what the stack says: it is where the stack learns it.
                Request::ShowDesktop | Request::ShowScreen(_) => {}
                Request::RaiseShell => {
                    if let Err(why) = crate::windows::raise_shell_as_stack() {
                        tracing::debug!(%why, "could not raise the shell for the stack");
                    }
                }
                Request::Activate(id) => {
                    if !crate::toplevel_watch::activate(id) {
                        tracing::debug!(id, "could not activate a window for the stack");
                    }
                }
            }
        }
    });
}

/// The compositor's windows after an event: every app window (the shell's own excluded) with
/// whether it is minimised, and what is in front.
pub fn stream(apps: &[(u64, bool)], front: Compositor) {
    let plan = with(|l| {
        l.seen = true;
        l.front = front;
        l.stack.sync_apps(apps);
        if let Compositor::App(id) = front {
            l.stack.app_focused(id);
        }
        due(l)
    });
    carry_out(plan);
}

/// The shell shows `screen` (`None`: the desktop) and, when it is a screen that is not the desktop
/// or a window, `applies` is false.
pub fn screen_shown(screen: Option<i32>, applies: bool) {
    let plan = with(|l| {
        note_screen(l, screen, applies);
        due(l)
    });
    carry_out(plan);
}

fn note_screen(l: &mut Live, screen: Option<i32>, applies: bool) {
    l.applies = applies;
    if applies && l.last_screen != Some(screen) {
        l.stack.shell_shows(screen);
    }
    l.last_screen = Some(screen);
}

/// The person asked for this screen (the dock, the switcher): it comes to the top even when the
/// shell was already on it, under an app window.
pub fn screen_brought_forward(screen: i32) {
    with(|l| {
        l.stack.bring_to_top(Key::Screen(screen));
        l.last_screen = Some(Some(screen));
        l.front = Compositor::Unknown;
    });
}

/// A screen was closed.
pub fn screen_closed(screen: i32) {
    let plan = with(|l| {
        l.stack.close(Key::Screen(screen));
        due(l)
    });
    carry_out(plan);
}

/// The shell was raised on purpose (a card, the Lens, a click on the desktop): leave it on top
/// until something else changes the stack.
pub fn shell_raised_on_purpose() {
    with(|l| {
        l.stack.cover();
        l.front = Compositor::Shell;
    });
}

/// Apply the stack now, whatever the compositor's front was last said to be: after a dock click the
/// entry must be visibly on top or visibly minimised, also when the report and the screen had
/// disagreed before the click (#1653). Not held back by the gate.
pub fn reapply() {
    let plan = with(|l| if l.applies { l.stack.plan() } else { Vec::new() });
    carry_out(plan);
}

/// The dock's click rule for an app window, from the stack. `None` while the compositor's stream
/// has not been seen, so the caller can fall back.
pub fn click_app(id: u64) -> Option<Click> {
    with(|l| (l.seen && l.stack.contains(Key::App(id))).then(|| l.stack.click(Key::App(id))))
}

/// The dock's click rule for a screen.
pub fn click_screen(screen: i32) -> Option<Click> {
    with(|l| l.stack.contains(Key::Screen(screen)).then(|| l.stack.click(Key::Screen(screen))))
}

/// What is in front, from the stack: `None` while the stream has not been seen.
pub fn front() -> Option<Option<Key>> {
    // Raised on purpose over the apps (a card, the Lens): the desktop is what is in front.
    with(|l| l.seen.then(|| if l.stack.covers() { None } else { l.stack.front() }))
}

/// Whether the shell is in front of every app window (a screen is on top, or nothing is visible),
/// from the stack. `None` while the stream has not been seen.
pub fn shell_in_front() -> Option<bool> {
    front().map(|f| !matches!(f, Some(Key::App(_))))
}

/// The title of the app window in front, from the stack.
pub fn front_app_title() -> Option<String> {
    match front()? {
        Some(Key::App(id)) => crate::toplevel_watch::windows()?.into_iter().find(|w| w.id == id).map(|w| w.title),
        _ => None,
    }
}

/// The dock id of what is in front (an app's, or a screen's name), from the stack. `None` outer:
/// not known; `None` inner: nothing is in front.
pub fn front_dock_id() -> Option<Option<String>> {
    Some(match front()? {
        Some(Key::App(id)) => {
            let w = crate::toplevel_watch::windows()?.into_iter().find(|w| w.id == id)?;
            let app = crate::windows::shell_app_id(w.app_id.trim(), w.title.trim());
            Some(crate::dock_model::dock_id(&app).to_string())
        }
        Some(Key::Screen(s)) => crate::control::screen_entry(s).map(|(n, _)| n.to_string()),
        None => None,
    })
}

/// A window of the stack as the compositor's id names it, by title.
pub fn app_id_of_title(title: &str) -> Option<u64> {
    crate::toplevel_watch::windows()?.into_iter().find(|w| w.title == title).map(|w| w.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three sources agree on one stack, and a plan is asked for only while the compositor's
    /// front differs from it.
    #[test]
    fn a_plan_is_asked_for_only_while_the_front_differs() {
        let mut l = Live { stack: Stack::new(), gate: Gate::default(), front: Compositor::Shell, applies: true, last_screen: None, seen: true };
        l.stack.sync_apps(&[(1, false)]);
        l.stack.app_focused(1);
        l.stack.shell_shows(Some(7));
        l.stack.shell_shows(None);
        assert_eq!(due(&mut l), [Request::ShowDesktop, Request::Activate(1)], "the shell covers Notes");
        l.front = Compositor::App(1);
        assert!(due(&mut l).is_empty(), "the focus event the request caused asks for nothing");
        l.front = Compositor::Shell;
        assert!(due(&mut l).is_empty(), "and a request the compositor ignored is not repeated at once");
    }

    #[test]
    fn nothing_is_asked_off_the_desktop_and_its_windows() {
        let mut l = Live { stack: Stack::new(), gate: Gate::default(), front: Compositor::Shell, applies: false, last_screen: None, seen: true };
        l.stack.sync_apps(&[(1, false)]);
        assert!(due(&mut l).is_empty(), "a lock screen is not covered by the stack");
    }

    /// Round 2 (VM 541): Settings is shown, Notes is clicked and gets the focus. The dock refreshes
    /// and reads "the shell shows Settings" again. That reading is not a new request for Settings,
    /// so Notes stays on top and nothing is asked.
    #[test]
    fn reading_the_same_screen_again_does_not_put_it_over_the_app_just_clicked() {
        let mut l = Live { stack: Stack::new(), gate: Gate::default(), front: Compositor::Shell, applies: true, last_screen: None, seen: true };
        l.stack.sync_apps(&[(1, false)]);
        note_screen(&mut l, Some(7), true);
        assert_eq!(l.stack.click(Key::App(1)), Click::BringToTop, "Notes is under Settings");
        l.stack.app_focused(1);
        l.front = Compositor::App(1);
        note_screen(&mut l, Some(7), true);
        assert_eq!(l.stack.front(), Some(Key::App(1)));
        assert!(due(&mut l).is_empty());
        // And a screen asked for by the person does come over the app.
        l.stack.bring_to_top(Key::Screen(7));
        assert_eq!(l.stack.front(), Some(Key::Screen(7)));
    }
}
