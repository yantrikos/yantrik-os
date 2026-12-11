//! The one stack of everything the person has open (#1653).
//!
//! The shell is one fullscreen window (#733): when it is raised it covers every app window, and
//! its screens (Files, Settings …) are not windows to the compositor at all. To the person, though,
//! an app window and a shell screen are the same kind of thing, and what they see must follow one
//! order: the order they were last brought forward. This is that order, bottom first, with minimised
//! entries kept in it and marked. It knows nothing of Wayland or Slint: it says what the screen must
//! show and which requests make the compositor show it, and the shell carries them out.
//!
//! The rules (the issue's "Wanted" 2 and 3):
//!
//! - The top entry that is not minimised is in front and has the focus.
//! - Only one shell screen is on show at a time (the shell has one window); showing another puts the
//!   earlier one away, i.e. minimises it.
//! - Every app window above the topmost visible shell screen is visible, in order. With no shell
//!   screen visible, every app window that is not minimised is visible over the desktop.
//! - A click on an entry that is the top visible one minimises it; any other entry (minimised, or
//!   open and covered) is brought to the top. Never "minimise" a window the person cannot see.

/// One thing the person has open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// An app window, by the compositor's id for it.
    App(u64),
    /// A screen of the shell, by its screen id.
    Screen(i32),
}

/// What a click on an entry's dock icon does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// It is the top visible entry: put it away.
    Minimise,
    /// It is minimised or covered: bring it to the top.
    BringToTop,
}

/// What the shell asks of the compositor and of itself, in order, to make the screen match the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// The shell's window shows the desktop (no screen is visible).
    ShowDesktop,
    /// The shell's window shows this screen.
    ShowScreen(i32),
    /// Bring the shell's window forward (restoring it if it was minimised).
    RaiseShell,
    /// Activate this app window (and un-minimise it).
    Activate(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    key: Key,
    minimized: bool,
}

/// The stack, bottom first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Stack {
    entries: Vec<Entry>,
    /// The shell was raised on purpose over the apps (a card, the Lens) with no screen to show:
    /// the desktop is meant to be on top, so the stack is not re-applied over it. Cleared by any
    /// change to the stack.
    covers: bool,
}

impl Stack {
    pub fn new() -> Self {
        Self::default()
    }

    fn position(&self, key: Key) -> Option<usize> {
        self.entries.iter().position(|e| e.key == key)
    }

    pub fn contains(&self, key: Key) -> bool {
        self.position(key).is_some()
    }

    /// Entries bottom first, with whether each is minimised.
    pub fn entries(&self) -> Vec<(Key, bool)> {
        self.entries.iter().map(|e| (e.key, e.minimized)).collect()
    }

    /// The person's own act brought `key` forward (a dock click, a screen asked for): it comes to
    /// the top, is no longer minimised, and the shell stops covering on purpose. Adds it if it is
    /// not in the stack. Showing a screen puts every other screen away (one window, one screen).
    pub fn bring_to_top(&mut self, key: Key) {
        self.covers = false;
        self.put_on_top(key);
    }

    /// The shell no longer covers the apps on purpose (the person acted, nothing waits on them).
    pub fn uncover(&mut self) {
        self.covers = false;
    }

    fn put_on_top(&mut self, key: Key) {
        if let Some(i) = self.position(key) {
            self.entries.remove(i);
        }
        self.entries.push(Entry { key, minimized: false });
        if matches!(key, Key::Screen(_)) {
            for e in &mut self.entries {
                if matches!(e.key, Key::Screen(_)) && e.key != key {
                    e.minimized = true;
                }
            }
        }
    }

    /// `key` is put away: it keeps its place, marked. Not in the stack: nothing.
    pub fn minimize(&mut self, key: Key) {
        if let Some(i) = self.position(key) {
            self.entries[i].minimized = true;
        }
    }

    /// `key` is shown again where it is (a minimise that did not happen): not minimised, same place.
    pub fn unminimize(&mut self, key: Key) {
        if let Some(i) = self.position(key) {
            self.entries[i].minimized = false;
        }
    }

    /// `key` is closed: it leaves the stack, and what was under it is what shows.
    pub fn close(&mut self, key: Key) {
        if let Some(i) = self.position(key) {
            self.entries.remove(i);
        }
    }

    /// The shell is raised on purpose over everything (a card, the Lens). With a screen visible the
    /// raise is the screen's own and changes nothing.
    pub fn cover(&mut self) {
        if self.top_screen().is_none() {
            self.covers = true;
        }
    }

    pub fn covers(&self) -> bool {
        self.covers
    }

    /// The shell now shows `screen` (`None`: the desktop). A screen that is shown and not on top
    /// of the stack is brought there; going to the desktop puts the visible screen away.
    pub fn shell_shows(&mut self, screen: Option<i32>) {
        match screen {
            Some(s) => {
                let on_top = self.front() == Some(Key::Screen(s));
                if !on_top {
                    self.bring_to_top(Key::Screen(s));
                }
            }
            None => {
                if let Some(Key::Screen(s)) = self.top_screen() {
                    self.minimize(Key::Screen(s));
                }
            }
        }
    }

    /// Take in the app windows the compositor has: `(id, minimised)`. Windows that are gone leave
    /// the stack; new ones join on top; the minimised mark follows the compositor.
    pub fn sync_apps(&mut self, windows: &[(u64, bool)]) {
        self.entries.retain(|e| match e.key {
            Key::App(id) => windows.iter().any(|(w, _)| *w == id),
            Key::Screen(_) => true,
        });
        for (id, down) in windows {
            match self.position(Key::App(*id)) {
                Some(i) => self.entries[i].minimized = *down,
                None => self.entries.push(Entry { key: Key::App(*id), minimized: *down }),
            }
        }
    }

    /// The compositor says this app window has the focus: it is the one the person used last.
    ///
    /// This does not lift [`Stack::cover`]: a window that takes focus while a card waits is not the
    /// person's choice. The shell lifts it with [`Stack::uncover`] when nothing waits.
    pub fn app_focused(&mut self, id: u64) {
        if self.front() != Some(Key::App(id)) {
            self.put_on_top(Key::App(id));
        }
    }

    /// The top entry that is not minimised.
    pub fn front(&self) -> Option<Key> {
        self.entries.iter().rev().find(|e| !e.minimized).map(|e| e.key)
    }

    /// The topmost visible shell screen.
    fn top_screen(&self) -> Option<Key> {
        self.entries.iter().rev().find(|e| !e.minimized && matches!(e.key, Key::Screen(_))).map(|e| e.key)
    }

    /// The screen the shell's window shows: the topmost visible screen, or `None` for the desktop.
    pub fn shown_screen(&self) -> Option<i32> {
        match self.top_screen() {
            Some(Key::Screen(s)) => Some(s),
            _ => None,
        }
    }

    /// Everything on screen, bottom first: the visible screen (if any) and every app window above
    /// it, or every visible app window when no screen is visible.
    pub fn visible(&self) -> Vec<Key> {
        let from = self.entries.iter().rposition(|e| !e.minimized && matches!(e.key, Key::Screen(_))).unwrap_or(0);
        self.entries[from..].iter().filter(|e| !e.minimized).map(|e| e.key).collect()
    }

    /// Whether `key` is minimised (`false` for one that is not in the stack).
    pub fn is_minimized(&self, key: Key) -> bool {
        self.position(key).is_some_and(|i| self.entries[i].minimized)
    }

    /// The dock's click rule, from the stack and not from the compositor's focus.
    pub fn click(&self, key: Key) -> Click {
        if self.front() == Some(key) {
            Click::Minimise
        } else {
            Click::BringToTop
        }
    }

    /// What to ask for so the screen shows the stack: the shell's screen first, then the shell
    /// raised, then every app window above it bottom first, so the focus ends on the top one. With
    /// no screen visible and no app visible, the desktop is raised. Empty while the shell is
    /// deliberately covering.
    pub fn plan(&self) -> Vec<Request> {
        if self.covers {
            return vec![Request::RaiseShell];
        }
        let mut out = Vec::new();
        let screen = self.shown_screen();
        out.push(match screen {
            Some(s) => Request::ShowScreen(s),
            None => Request::ShowDesktop,
        });
        let apps: Vec<u64> = self
            .visible()
            .into_iter()
            .filter_map(|k| match k {
                Key::App(id) => Some(id),
                Key::Screen(_) => None,
            })
            .collect();
        if screen.is_some() || apps.is_empty() {
            out.push(Request::RaiseShell);
        }
        out.extend(apps.into_iter().map(Request::Activate));
        out
    }

    /// Whether the compositor already shows the stack: `front` is the window it has in front (an
    /// app by id, or the shell as `Key::Screen` of what it shows, or `None` for the desktop).
    /// Applying the plan only when this is false is what stops a loop: the focus events the plan
    /// causes find the screen already as the stack says, and ask for nothing.
    pub fn matches(&self, compositor_front: Compositor) -> bool {
        if self.covers {
            return compositor_front == Compositor::Shell;
        }
        match self.visible().last() {
            Some(Key::App(id)) => compositor_front == Compositor::App(*id),
            // The top is a screen, or nothing is visible: the shell is what must be in front.
            _ => compositor_front == Compositor::Shell,
        }
    }
}

/// What the compositor has in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    Shell,
    App(u64),
    Unknown,
}

/// The stop on repeating: one plan at most inside a short window, however many focus events its
/// own requests cause.
#[derive(Debug, Default)]
pub struct Gate {
    last: Option<(Vec<Request>, u64)>,
}

impl Gate {
    /// How long, in milliseconds, an applied plan is not applied again.
    pub const HOLD_MS: u64 = 800;

    /// Whether to apply `plan` at `now_ms`; records it when so. Any plan is held back inside the
    /// hold, not only an identical one, so two plans cannot alternate faster than it.
    pub fn allow(&mut self, plan: &[Request], now_ms: u64) -> bool {
        if let Some((_, at)) = &self.last {
            if now_ms.saturating_sub(*at) < Self::HOLD_MS {
                return false;
            }
        }
        self.last = Some((plan.to_vec(), now_ms));
        true
    }
}

#[cfg(test)]
#[path = "window_stack_tests.rs"]
mod tests;
