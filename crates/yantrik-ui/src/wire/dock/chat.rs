//! Placement only. The dock still decides whether to launch, and on which desktop.
//! The plain lane and a permitted show both use the person's ordinary launch route.
use std::cell::Cell;
use std::sync::Mutex;

thread_local! {
    static FROM_CHAT: Cell<bool> = const { Cell::new(false) };
    static TOGGLE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn opening<T>(launch: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            FROM_CHAT.set(self.0);
        }
    }
    let _restore = Restore(FROM_CHAT.replace(true));
    launch()
}

/// Plain opens (including prefilled text) stay idempotent. Only the
/// shortcut offers space to the front app during this synchronous callback.
pub(crate) fn open_lens(ui: &crate::App, toggle: bool) {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            TOGGLE.set(self.0);
        }
    }
    let _restore = Restore(TOGGLE.replace(toggle));
    ui.invoke_open_lens();
}

pub(crate) fn focus_beside(ui: &crate::App) -> bool {
    if !TOGGLE.get() {
        return false;
    }
    let right = inset(ui.get_chat_inset(), true);
    if right <= 0 {
        return false;
    }
    let lender = crate::toplevel_watch::front()
        .filter(|(_, title)| !crate::windows::is_shell_surface(title))
        .map(|(id, _)| id);
    crate::windows::restore_shell();
    if !crate::voice::shortcut::open_chat(right) {
        return false;
    }
    // Keep the front app in the stack while the keyboard is in the
    // shell. The regular close path hands it back after the cover ends.
    // The chat covers the apps without `raise_shell`, so the page is told here (#2099).
    crate::wire::open_screens::note_current();
    crate::window_stack_live::chat_took_keys(lender);
    true
}

fn inset(width: f32, mind: bool) -> i32 {
    if width > 0. && (mind || FROM_CHAT.get()) {
        // Even a collapsed chat must leave a whole approval card visible.
        width.ceil().max(420.) as i32
    } else {
        0
    }
}

pub(super) fn offer(ui: &crate::App, id: &str, program: &str, mind: bool) {
    let right = inset(ui.get_chat_inset(), mind);
    if right > 0 {
        let route = crate::mind_view::route_now(id);
        if !route.spawn || route.mind_view.is_some() {
            return;
        }
    }
    // Already running? Use its actual Wayland id. On a cold start, use the same
    // framework catalogue the app uses to declare its id, then the program name.
    let open = crate::toplevel_watch::windows().unwrap_or_default();
    let program = std::path::Path::new(program).file_name().and_then(|p| p.to_str()).unwrap_or(id);
    let target = open
        .iter()
        .find(|w| !w.app_id.is_empty() && crate::windows::shell_app_id(&w.app_id, &w.title) == id)
        .map(|w| w.app_id.as_str())
        .or_else(|| yantrik_ipc_contracts::framework_apps::by_id(id).map(|a| a.program))
        .unwrap_or(program);
    offer_id(target, right);
}

fn offer_id(target: &str, right: i32) {
    if !target.is_empty() && !target.contains('\0') && crate::voice::shortcut::beside_chat(target, right) && right > 0 {
        crate::window_stack_live::beside_chat(true);
    }
}

// A cold external launch can finish after the person resized, closed or reopened chat.
// The opener runs on a worker. Only the inset callback touches the Slint window.
#[derive(Default)]
struct Panel {
    generation: u64,
    right: i32,
}

impl Panel {
    fn update(&mut self, width: f32) {
        if self.right == 0 && width > 0. {
            self.generation += 1;
        }
        self.right = inset(width, true);
    }

    fn current(&self) -> Option<u64> {
        (self.right > 0).then_some(self.generation)
    }
}

static PANEL: Mutex<Panel> = Mutex::new(Panel { generation: 0, right: 0 });

pub(crate) fn panel_changed(width: f32) {
    PANEL.lock().unwrap_or_else(|e| e.into_inner()).update(width);
}

pub(crate) fn panel_at_launch() -> Option<u64> {
    PANEL.lock().unwrap_or_else(|e| e.into_inner()).current()
}

/// A browser can take focus at map time, before the opener has learned its Wayland id.
/// Only borrow that front window if the stream identifies it as the one that arrived.
fn arrived_in_front(app: &str, title: &str, front: &(u64, String), windows: &[crate::toplevel_watch::TopWindow]) -> bool {
    front.1 == title && windows.iter().any(|w| w.id == front.0 && w.app_id == app && w.title == title)
}

/// True when the compositor has the front window already. Otherwise the caller
/// still presents it, consuming the same one-shot placement offer the dock uses.
pub(crate) fn place_external(generation: u64, app: &str, title: &str) -> bool {
    let panel = PANEL.lock().unwrap_or_else(|e| e.into_inner());
    if panel.current() != Some(generation) {
        return false;
    }
    if let Some(front) = crate::toplevel_watch::front() {
        if !crate::windows::is_shell_surface(&front.1) {
            let windows = crate::toplevel_watch::windows().unwrap_or_default();
            if arrived_in_front(app, title, &front, &windows) && crate::voice::shortcut::open_chat(panel.right) {
                crate::window_stack_live::chat_took_keys(Some(front.0));
                return true;
            }
            return false;
        }
    }
    offer_id(app, panel.right);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_slow_browser_uses_the_resized_chat_but_never_a_reopened_one() {
        let mut panel = Panel::default();
        assert_eq!(panel.current(), None);
        panel.update(404.);
        let launch = panel.current().unwrap();
        assert_eq!(panel.right, 420);
        panel.update(551.5);
        assert_eq!(panel.current(), Some(launch));
        assert_eq!(panel.right, 552);
        panel.update(0.);
        assert_eq!(panel.current(), None);
        panel.update(464.);
        assert_ne!(panel.current(), Some(launch));
    }

    #[test]
    fn another_window_with_the_same_title_is_never_borrowed() {
        let windows = [crate::toplevel_watch::TopWindow { id: 8, app_id: "chromium".into(), title: "Saturn".into() }];
        let front = (8, "Saturn".into());
        assert!(arrived_in_front("chromium", "Saturn", &front, &windows));
        assert!(!arrived_in_front("firefox", "Saturn", &front, &windows));
        assert!(!arrived_in_front("chromium", "Saturn", &(9, "Saturn".into()), &windows));
        assert!(!arrived_in_front("chromium", "Saturn", &(8, "Other".into()), &windows));
    }

    #[test]
    fn only_chat_launches_reserve_the_live_panel_width() {
        assert_eq!(inset(464., false), 0);
        assert_eq!(inset(464., true), 464);
        assert_eq!(inset(0., true), 0);
        opening(|| {
            assert_eq!(inset(0., false), 0);
            assert_eq!(opening(|| inset(516.25, false)), 517);
            assert_eq!(inset(404., false), 420);
        });
        assert_eq!(inset(464., false), 0);
    }
}
