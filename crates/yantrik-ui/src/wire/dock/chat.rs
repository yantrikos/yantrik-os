//! Placement only. The dock still decides whether to launch, and on which desktop.
//! The plain lane and a permitted show both use the person's ordinary launch route.
use std::cell::Cell;

thread_local! {
    static FROM_CHAT: Cell<bool> = const { Cell::new(false) };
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
    if !target.is_empty() && !target.contains('\0') && crate::voice::shortcut::beside_chat(target, right) && right > 0 {
        crate::window_stack_live::beside_chat(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
