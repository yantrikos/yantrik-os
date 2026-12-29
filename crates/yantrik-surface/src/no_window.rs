//! Which actions may be answered without waiting for the app's drawing thread (#2128).

use yantrik_ipc_contracts::control_surface::Action;

/// The actions answered on the thread that serves the connection, as (surface, action). One entry,
/// and adding one is a decision a reader sees: the memory server asks `memory_validate` before
/// every turn of a mind and waits 250 ms, so it cannot queue behind whatever is being drawn. Its
/// answer needs the harness host, the grants file and the caller the kernel named, none of which a
/// window owns. The pair names the surface too, so another app's action of the same name gains
/// nothing.
pub const NO_WINDOW_ACTIONS: &[(&str, &str)] = &[("shell", "memory_validate")];

/// Whether `spec`, on `app_id`'s surface, runs without the drawing thread: it asked to
/// ([`Action::no_window`]), it is on [`NO_WINDOW_ACTIONS`], and it is `stateless` and `safe`, so no
/// state is read from a window and nothing is changed on the desktop.
pub fn runs_without_window(app_id: &str, spec: &Action) -> bool {
    spec.no_window
        && spec.stateless
        && spec.permission == "safe"
        && NO_WINDOW_ACTIONS.contains(&(app_id, spec.name.as_str()))
}

/// What is wrong with the way `spec` asks for no window, for a surface's own test to assert empty.
pub fn problems(app_id: &str, spec: &Action) -> Vec<String> {
    if !spec.no_window || runs_without_window(app_id, spec) {
        return Vec::new();
    }
    vec![format!(
        "`{}` asks to be answered without the drawing thread, which only a `stateless`, `safe` action on \
         NO_WINDOW_ACTIONS is let do; it will run on the drawing thread as any other",
        spec.name
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_validate() -> Action {
        Action::new("memory_validate", "x").risk("safe").stateless().no_window()
    }

    #[test]
    fn only_the_shells_memory_validate_is_on_the_list() {
        assert_eq!(NO_WINDOW_ACTIONS, &[("shell", "memory_validate")], "an addition is a decision for a reader");
    }

    #[test]
    fn a_listed_safe_stateless_action_that_asked_runs_without_a_window() {
        assert!(runs_without_window("shell", &memory_validate()));
        assert!(problems("shell", &memory_validate()).is_empty());
    }

    #[test]
    fn nothing_else_runs_without_a_window_whatever_it_declares() {
        let marked = |name: &str| Action::new(name, "x").risk("safe").stateless().no_window();
        // The same name on another surface, and another name on the shell's.
        assert!(!runs_without_window("weather", &memory_validate()));
        assert!(!runs_without_window("shell", &marked("open_app")));
        assert!(!runs_without_window("shell", &marked("memory_validate ")), "names are exact");
        // Listed, but not asking: the default is the drawing thread.
        assert!(!runs_without_window("shell", &Action::new("memory_validate", "x").risk("safe").stateless()));
        // Listed and asking, but not stateless or not safe.
        assert!(!runs_without_window("shell", &Action::new("memory_validate", "x").risk("safe").no_window()));
        for grade in ["standard", "sensitive", "dangerous"] {
            assert!(
                !runs_without_window("shell", &Action::new("memory_validate", "x").risk(grade).stateless().no_window()),
                "{grade}"
            );
        }
    }

    #[test]
    fn a_request_the_dispatch_will_not_honour_is_a_problem_the_author_hears_of() {
        let stray = Action::new("open_app", "x").risk("safe").stateless().no_window();
        let said = problems("shell", &stray);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("open_app") && said[0].contains("drawing thread"), "{said:?}");
        let unsafe_one = Action::new("memory_validate", "x").risk("standard").stateless().no_window();
        assert_eq!(problems("shell", &unsafe_one).len(), 1);
        // An action that never asked has nothing to explain.
        assert!(problems("weather", &Action::new("go", "x")).is_empty());
    }
}
