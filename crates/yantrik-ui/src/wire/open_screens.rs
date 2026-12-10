//! The shell's open screens (#1591).
//!
//! Files, Settings, Memory and the rest are screens of the shell, drawn in its one window, but each
//! has a title bar with minimise and close, so to a person each is a window. The dock must agree:
//! this is the list of the screens that are open, in the order they were opened.
//!
//! A screen joins the list when it is shown and leaves it only when it is closed (its ×, or the
//! dock's window list). Going to the desktop, show desktop, lock and unlock never remove one. The
//! list holds screen ids and knows nothing of Slint, so it is tested on its own.

use std::sync::Mutex;

/// One open screen, as the dock draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    pub screen: i32,
    /// This is the screen the shell is showing now (never true on the desktop).
    pub front: bool,
}

/// The open screens, oldest first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OpenScreens {
    open: Vec<i32>,
}

impl OpenScreens {
    /// `screen` is being shown. Adds it if it is not open already; an open screen keeps its place.
    /// `is_window` says whether the screen is one a person reads as a window (not the desktop,
    /// boot, lock, login), so those are never added.
    pub fn shown(&mut self, screen: i32, is_window: impl Fn(i32) -> bool) {
        if is_window(screen) && !self.open.contains(&screen) {
            self.open.push(screen);
        }
    }

    /// The screen was closed. Only this removes one. Returns whether it was open.
    pub fn closed(&mut self, screen: i32) -> bool {
        let before = self.open.len();
        self.open.retain(|s| *s != screen);
        self.open.len() != before
    }

    /// The open screens in the order they were opened, with the one in front marked when the shell
    /// is on a screen and (`shell_front` is not `Some(false)`) it is not covered by an app window.
    pub fn entries(&self, showing: i32, shell_front: Option<bool>) -> Vec<Open> {
        let covered = shell_front == Some(false);
        self.open.iter().map(|s| Open { screen: *s, front: *s == showing && !covered }).collect()
    }

    pub fn is_open(&self, screen: i32) -> bool {
        self.open.contains(&screen)
    }
}

static LIST: Mutex<OpenScreens> = Mutex::new(OpenScreens { open: Vec::new() });

fn with<R>(f: impl FnOnce(&mut OpenScreens) -> R) -> R {
    let mut g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

/// The shell is showing `screen`: note it, and return the list for the dock.
pub fn observe(screen: i32, shell_front: Option<bool>) -> Vec<Open> {
    with(|l| {
        l.shown(screen, |s| crate::control::screen_entry(s).is_some());
        l.entries(screen, shell_front)
    })
}

/// A screen's × was pressed (or the dock closed it).
pub fn close(screen: i32) -> bool {
    with(|l| l.closed(screen))
}

/// `describe shell` and Alt+Tab read the same list: the names of the open screens, oldest first.
pub fn names() -> Vec<&'static str> {
    with(|l| l.open.iter().filter_map(|s| crate::control::screen_entry(*s).map(|(n, _)| n)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: i32 = 1;
    const SETTINGS: i32 = 7;
    const FILES: i32 = 8;
    const MEMORY: i32 = 6;

    fn window(s: i32) -> bool {
        s != DESKTOP && s != 3 && s != 32 && s != 0
    }
    fn screens(l: &OpenScreens, showing: i32) -> Vec<i32> {
        l.entries(showing, Some(true)).iter().map(|o| o.screen).collect()
    }
    fn three() -> OpenScreens {
        let mut l = OpenScreens::default();
        for s in [FILES, SETTINGS, MEMORY] {
            l.shown(s, window);
        }
        l
    }

    #[test]
    fn files_then_settings_then_memory_are_three_entries_in_order_with_memory_in_front() {
        let l = three();
        assert_eq!(screens(&l, MEMORY), [FILES, SETTINGS, MEMORY]);
        let fronts: Vec<bool> = l.entries(MEMORY, Some(true)).iter().map(|o| o.front).collect();
        assert_eq!(fronts, [false, false, true]);
    }

    #[test]
    fn back_to_the_desktop_keeps_all_three_and_none_is_in_front() {
        let mut l = three();
        l.shown(DESKTOP, window);
        let e = l.entries(DESKTOP, Some(true));
        assert_eq!(e.len(), 3);
        assert!(e.iter().all(|o| !o.front));
    }

    #[test]
    fn closing_settings_removes_only_settings() {
        let mut l = three();
        assert!(l.closed(SETTINGS));
        assert_eq!(screens(&l, MEMORY), [FILES, MEMORY]);
        assert!(!l.closed(SETTINGS), "closing twice is nothing");
    }

    #[test]
    fn showing_a_screen_again_keeps_its_place() {
        let mut l = three();
        l.shown(FILES, window);
        assert_eq!(screens(&l, FILES), [FILES, SETTINGS, MEMORY]);
        assert!(l.entries(FILES, Some(true))[0].front);
    }

    #[test]
    fn an_app_window_in_front_leaves_no_screen_in_front() {
        let l = three();
        assert!(l.entries(MEMORY, Some(false)).iter().all(|o| !o.front));
        assert!(l.entries(MEMORY, None).iter().any(|o| o.front));
    }

    #[test]
    fn the_desktop_and_locked_screens_are_never_added() {
        let mut l = OpenScreens::default();
        for s in [0, DESKTOP, 3, 32] {
            l.shown(s, window);
        }
        assert!(l.entries(DESKTOP, None).is_empty());
    }
}
