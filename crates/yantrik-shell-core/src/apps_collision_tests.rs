use super::builtin_apps;

/// The names of the applications this OS ships, from APP_NAMES in yantrik-ui-kit.
///
/// Duplicated here rather than imported because yantrik-shell-core sits BELOW yantrik-ui
/// and must not depend on it. The list is small and changes rarely; the test failing with
/// a clear message is worth more than the coupling would be.
const SHIPPED_APP_NAMES: &[&str] = &[
    "Calendar", "Containers", "yDoc", "Downloads", "Email", "Images", "Music", "Network",
    "Notes", "yPresent", "Snippets", "ySheets", "System Monitor", "Terminal", "Editor",
    "Weather",
];

/// No shell screen may share a name with an application.
///
/// The launcher lists both, one after the other, so a collision reads as the same thing
/// listed twice — and the two behave differently: one opens a window you can alt-tab to,
/// the other changes the shell's screen. "Editor" was exactly this, and it took a
/// photograph of the launcher to notice.
#[test]
fn no_builtin_screen_shares_a_name_with_an_app() {
    let clashes: Vec<String> = builtin_apps()
        .iter()
        .filter(|e| SHIPPED_APP_NAMES.contains(&e.name.as_str()))
        .map(|e| format!("builtin `{}` is also the name of a shipped app", e.name))
        .collect();

    assert!(
        clashes.is_empty(),
        "{}\n\nThe launcher shows both, side by side, and nothing tells them apart. \
         Either rename the screen or drop it from builtin_apps() and let the application \
         be the one that answers to the name.",
        clashes.join("\n")
    );
}
