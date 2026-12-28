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
    /// The shell is on this screen. Not so for a screen put away: one opened earlier, or left for
    /// the desktop. A screen the shell is on can still be covered by an app window.
    pub shown: bool,
    /// In front: shown, and not covered by an app window (never true on the desktop).
    pub front: bool,
}

impl Open {
    /// Put away, which is what minimised means for a screen: open, and not the one on screen. The
    /// dock draws it dimmed, like a minimised app (#1419).
    pub fn minimized(&self) -> bool {
        !self.shown
    }
}

/// What a click on a screen's dock icon does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// It is in front: put it away (the shell goes to the desktop; the screen stays open).
    Minimise,
    /// It is open but not in front: show it.
    Show,
}

/// The open screens, oldest first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OpenScreens {
    open: Vec<i32>,
    /// The screen last shown.
    showing: i32,
    /// A screen that was closed while it was the one shown. Showing it again is not opening it:
    /// every close path moves the shell off the screen a moment after it closes it, and a reading
    /// in between must not put it back (VM 541: Settings' × only moved it to the end). Clears once
    /// a different screen is shown.
    closed_shown: Option<i32>,
}

impl OpenScreens {
    /// `screen` is being shown. Adds it if it is not open already; an open screen keeps its place.
    /// `is_window` says whether the screen is one a person reads as a window (not the desktop,
    /// boot, lock, login), so those are never added. A screen closed while it was shown is not
    /// added back while it is still the one shown.
    pub fn shown(&mut self, screen: i32, is_window: impl Fn(i32) -> bool) {
        self.showing = screen;
        if self.closed_shown == Some(screen) {
            return;
        }
        self.closed_shown = None;
        if is_window(screen) && !self.open.contains(&screen) {
            self.open.push(screen);
        }
    }

    /// The screen was closed. Only this removes one. Returns whether it was open.
    pub fn closed(&mut self, screen: i32) -> bool {
        if self.showing == screen {
            self.closed_shown = Some(screen);
        }
        let before = self.open.len();
        self.open.retain(|s| *s != screen);
        self.open.len() != before
    }

    /// The open screens in the order they were opened. `showing` is the screen the shell is on;
    /// `shell_front` is `Some(false)` when an app window covers the shell.
    pub fn entries(&self, showing: i32, shell_front: Option<bool>) -> Vec<Open> {
        let covered = shell_front == Some(false);
        self.open
            .iter()
            .map(|s| Open { screen: *s, shown: *s == showing, front: *s == showing && !covered })
            .collect()
    }

    pub fn is_open(&self, screen: i32) -> bool {
        self.open.contains(&screen)
    }
}

/// What pressing `screen`'s icon does, given the list as `entries` gave it. `None` when the screen
/// is not open (there is no such icon).
pub fn click(entries: &[Open], screen: i32) -> Option<Click> {
    let e = entries.iter().find(|e| e.screen == screen)?;
    Some(if e.front { Click::Minimise } else { Click::Show })
}

/// The `open_screens` field of `describe shell`: names oldest first, and which is in front. From
/// plain rows `(name, front, minimized)` so its shape is tested without a screen.
pub fn describe_value(rows: &[(String, bool, bool)]) -> serde_json::Value {
    serde_json::json!({
        "names": rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        "in_front": rows.iter().find(|r| r.1).map(|r| r.0.as_str()),
        "screens": rows
            .iter()
            .map(|r| serde_json::json!({ "name": r.0, "front": r.1, "minimized": r.2 }))
            .collect::<Vec<_>>(),
    })
}

#[derive(Default)]
struct State {
    list: OpenScreens,
    showing: i32,
    shell_front: Option<bool>,
}

static LIST: Mutex<State> =
    Mutex::new(State { list: OpenScreens { open: Vec::new(), showing: 0, closed_shown: None }, showing: 0, shell_front: None });

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

/// The shell is showing `screen`: note it, and return the list for the dock.
pub fn observe(screen: i32, shell_front: Option<bool>) -> Vec<Open> {
    with(|st| {
        st.list.shown(screen, |s| crate::control::screen_entry(s).is_some());
        st.showing = screen;
        st.shell_front = shell_front;
        st.list.entries(screen, shell_front)
    })
}

/// The shell shows `screen`: tell the one stack (#1653) before anything reads what is in front. A
/// window screen, or the desktop; boot, lock and login are not covered by the stack.
pub fn feed_stack(screen: i32) {
    let (shown, applies) = for_the_stack(screen);
    crate::window_stack_live::screen_shown(shown, applies);
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<Box<dyn Fn() -> Option<i32>>>> = const { std::cell::RefCell::new(None) };
}

/// How the UI thread reads the page the shell is on (set once by `at_rest::install`).
pub fn set_current(read: impl Fn() -> Option<i32> + 'static) {
    CURRENT.with(|c| *c.borrow_mut() = Some(Box::new(read)));
}

/// The page the shell is on, told to the stack just before the shell is raised over the apps: a button that leaves a page and opens a
/// panel does both in one turn, and the page change is heard last. On another thread there is no page to read, and nothing is told.
pub fn note_current() {
    if let Some(screen) = CURRENT.with(|c| c.borrow().as_ref().and_then(|read| read())) {
        let (shown, applies) = for_the_stack(screen);
        crate::window_stack_live::screen_noted(shown, applies);
    }
}

fn for_the_stack(screen: i32) -> (Option<i32>, bool) {
    let is_window = crate::control::screen_entry(screen).is_some();
    (is_window.then_some(screen), is_window || screen == 1)
}

/// The list as last observed.
pub fn current() -> Vec<Open> {
    with(|st| st.list.entries(st.showing, st.shell_front))
}

static SHOW: std::sync::OnceLock<Box<dyn Fn(i32) + Send + Sync>> = std::sync::OnceLock::new();

/// How the shell shows a screen on the UI thread (set once by `dock_live::wire`).
pub fn set_show(hook: Box<dyn Fn(i32) + Send + Sync>) {
    let _ = SHOW.set(hook);
}

/// Show an open screen and bring the shell forward over any app window. Callable off the UI
/// thread: the screen switch is queued to it, and the raise is bounded by the compositor ask.
pub fn show(screen: i32) -> bool {
    let Some(hook) = SHOW.get() else { return false };
    // The person asked for it: on top of the stack even when the shell is already on this screen
    // under an app window (#1653).
    crate::window_stack_live::screen_brought_forward(screen);
    hook(screen);
    // The switch is queued, so the page read now would be the one before.
    crate::windows::raise_shell_for_a_queued_screen().is_ok()
}

/// A screen's × was pressed (or the dock closed it).
pub fn close(screen: i32) -> bool {
    crate::window_stack_live::screen_closed(screen);
    with(|st| st.list.closed(screen))
}

/// The dock ids (`files`, `settings` …) of the open screens that are put away, for the dock to
/// draw dimmed (`dock_model::apply_minimized`).
pub fn put_away_ids() -> Vec<String> {
    current()
        .iter()
        .filter(|o| o.minimized())
        .filter_map(|o| crate::control::screen_entry(o.screen).map(|(n, _)| n.to_string()))
        .collect()
}

/// Of the put-away screens' dock ids, those whose dock entry is made of screens alone. An entry
/// that also has a real window of the same app (`window_apps`: the app ids of every window the dock
/// lists, `shell:` ones included) keeps its button lit and focused: that window is in sight.
pub fn dim_only_screens(put_away: &[String], window_apps: &[String]) -> Vec<String> {
    put_away
        .iter()
        .filter(|id| !window_apps.iter().any(|a| a == *id))
        .cloned()
        .collect()
}

/// `(name, front, minimized)` of every open screen, oldest first: the one list `describe shell`
/// and Alt+Tab read.
pub fn rows() -> Vec<(String, bool, bool)> {
    current()
        .iter()
        .filter_map(|o| crate::control::screen_entry(o.screen).map(|(n, _)| (n.to_string(), o.front, o.minimized())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dock's Apps and chat buttons, the bar's panels, a mind's `open_launcher`: each raises the shell through `raise_shell`, and
    /// some of them before Slint has said that the page changed.
    #[test]
    fn every_raise_tells_the_page_first_but_the_one_for_a_queued_page() {
        let windows = include_str!("../windows.rs");
        let body = |from: &str| windows.split_once(from).expect(from).1.split_once("
}").unwrap().0;
        let raise = body("pub fn raise_shell() ");
        assert!(raise.find("note_current()").unwrap() < raise.find("raise_shell_for_a_queued_screen()").unwrap());
        assert!(!body("pub fn raise_shell_for_a_queued_screen() ").contains("note_current"));
        let show = include_str!("open_screens.rs").split_once("pub fn show(").unwrap().1.split_once("
}").unwrap().0;
        assert!(show.contains("raise_shell_for_a_queued_screen()"), "the page read there would be the one before");
    }

    #[test]
    fn a_thread_without_a_page_tells_nothing_and_a_page_is_read_anew_each_time() {
        note_current();
        let reads = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = reads.clone();
        set_current(move || {
            seen.set(seen.get() + 1);
            None
        });
        note_current();
        note_current();
        assert_eq!(reads.get(), 2);
    }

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

    #[test]
    fn a_click_minimises_the_screen_in_front_and_shows_any_other() {
        let l = three();
        let e = l.entries(MEMORY, Some(true));
        assert_eq!(click(&e, MEMORY), Some(Click::Minimise));
        assert_eq!(click(&e, FILES), Some(Click::Show));
        assert_eq!(click(&e, 99), None, "no such icon");
        // Covered by an app window: not in front, so a click shows it.
        assert_eq!(click(&l.entries(MEMORY, Some(false)), MEMORY), Some(Click::Show));
        // On the desktop every screen is put away, so a click shows it.
        assert_eq!(click(&l.entries(DESKTOP, Some(true)), SETTINGS), Some(Click::Show));
    }

    #[test]
    fn a_screen_not_on_show_is_minimised_and_one_on_show_is_not() {
        let l = three();
        let m: Vec<bool> = l.entries(MEMORY, Some(true)).iter().map(Open::minimized).collect();
        assert_eq!(m, [true, true, false]);
        // Covered by an app: still the screen on show, so not minimised, but not in front either.
        let e = l.entries(MEMORY, Some(false));
        assert!(!e[2].minimized() && !e[2].front);
        // Desktop: all put away.
        assert!(l.entries(DESKTOP, None).iter().all(Open::minimized));
    }

    #[test]
    fn describe_lists_names_oldest_first_and_which_is_in_front() {
        let rows = vec![("files".to_string(), false, true), ("memory".to_string(), true, false)];
        let v = describe_value(&rows);
        assert_eq!(v["names"], serde_json::json!(["files", "memory"]));
        assert_eq!(v["in_front"], "memory");
        assert_eq!(v["screens"][0]["minimized"], true);
        assert_eq!(describe_value(&[("files".into(), false, true)])["in_front"], serde_json::Value::Null);
    }

    #[test]
    fn a_screen_closed_while_shown_is_not_added_back_by_a_reading_before_the_shell_moves_off_it() {
        // The × path: the handler closes the screen, then a refresh reads the shell still on it.
        let mut l = three();
        l.shown(SETTINGS, window);
        assert!(l.closed(SETTINGS));
        l.shown(SETTINGS, window); // the reading in between
        assert_eq!(screens(&l, SETTINGS), [FILES, MEMORY], "Settings stays off the list");
        l.shown(DESKTOP, window); // the shell has moved off it
        assert_eq!(screens(&l, DESKTOP), [FILES, MEMORY]);
        // And it can be opened again afterwards.
        l.shown(SETTINGS, window);
        assert_eq!(screens(&l, SETTINGS), [FILES, MEMORY, SETTINGS]);
    }

    #[test]
    fn the_dock_menus_close_of_the_shown_screen_is_held_the_same_way() {
        // The menu path: closed, then readings while the shell has not left the screen yet.
        let mut l = three();
        l.shown(MEMORY, window);
        l.closed(MEMORY);
        for _ in 0..3 {
            l.shown(MEMORY, window);
        }
        assert_eq!(screens(&l, MEMORY), [FILES, SETTINGS]);
        l.shown(DESKTOP, window);
        assert_eq!(screens(&l, DESKTOP), [FILES, SETTINGS]);
    }

    #[test]
    fn closing_a_screen_that_is_not_shown_leaves_nothing_to_remember() {
        let mut l = three();
        l.shown(MEMORY, window);
        l.closed(FILES); // closed from the dock while Memory is shown
        l.shown(FILES, window); // later opened again on purpose
        assert_eq!(screens(&l, FILES), [SETTINGS, MEMORY, FILES]);
    }

    #[test]
    fn a_put_away_screen_beside_a_real_window_of_the_same_app_is_not_dimmed() {
        let away = vec!["files".to_string(), "settings".to_string()];
        // A real `files` window, and the Files screen's own entry.
        let apps = vec!["shell:files".to_string(), "files".to_string(), "shell:settings".to_string()];
        assert_eq!(dim_only_screens(&away, &apps), ["settings"]);
        assert_eq!(dim_only_screens(&away, &["shell:files".to_string()]), ["files", "settings"]);
    }
}
