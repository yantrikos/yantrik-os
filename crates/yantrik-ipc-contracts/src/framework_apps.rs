//! The apps built on the app framework (`frameworks/yantrik-app`): the one list of them, shared by
//! the shell (which decides what a Mind may open) and by the framework (which says no in the same
//! words when a Mind's launch reaches an app). A guard test in `yantrik-shell-core` reads every
//! app under `apps/` and its `.desktop` file and fails if this list drifts from what they declare.

/// One app of the framework.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameworkApp {
    /// Its program and desktop entry id, as installed in `/opt/yantrik/bin`.
    pub program: &'static str,
    /// The id it publishes (`App::ID`): its surface and its instance's name.
    pub id: &'static str,
    /// What the person calls it (the `Name=` of its `.desktop` file), as every refusal says it.
    pub name: &'static str,
    /// A Mind may be given a window of it (`App::VIEWABLE`).
    pub viewable: bool,
    /// Its window can show a secret (a password, a passphrase, a stored secret). Its window's app id
    /// (`program`) must then be on `private=` of `<yantrik>` in `config/labwc/rc.xml`, so the
    /// window locator names it without a title and never pictures it (the test below).
    pub takes_secret: bool,
    /// It publishes actions of its own (a table of intents). One with none has nothing to ask before, so the Ask me first
    /// words do not name it; the ratchet test checks this against the app's source.
    pub has_actions: bool,
}

const fn app(program: &'static str, id: &'static str, name: &'static str) -> FrameworkApp {
    FrameworkApp { program, id, name, viewable: false, takes_secret: false, has_actions: true }
}

/// An app whose window can show a secret: see [`FrameworkApp::takes_secret`].
const fn secret_app(program: &'static str, id: &'static str, name: &'static str) -> FrameworkApp {
    FrameworkApp { program, id, name, viewable: false, takes_secret: true, has_actions: true }
}

/// An app whose window can show a secret and that has no action at all: it only shows what it is given.
const fn secret_app_without_actions(program: &'static str, id: &'static str, name: &'static str) -> FrameworkApp {
    FrameworkApp { program, id, name, viewable: false, takes_secret: true, has_actions: false }
}

/// Every app of the framework. None is viewable under step 1 of design #978.
pub const FRAMEWORK_APPS: &[FrameworkApp] = &[
    app("yantrik-arcade", "arcade", "Arcade"),
    app("yantrik-calendar", "calendar", "Calendar"),
    app("yantrik-container-manager", "containers", "Containers"),
    app("yantrik-document-editor", "documents", "yDoc"),
    app("yantrik-download-manager", "download-manager", "Downloads"),
    secret_app("yantrik-email", "email", "Email"),
    app("yantrik-image-viewer", "image-viewer", "Photos"),
    app("yantrik-mind-desk", "mind-desk", "Mind Desk"),
    app("yantrik-music-player", "music", "Music"),
    secret_app("yantrik-network-manager", "network", "Network"),
    app("yantrik-notes", "notes", "Notes"),
    app("yantrik-presentation", "presentation", "yPresent"),
    // Its window draws the person's day: titles of events and promises. Never pictured, never named by title.
    secret_app_without_actions("yantrik-resident", "resident", "Resident"),
    secret_app("yantrik-snippet-manager", "snippets", "Snippets"),
    app("yantrik-spreadsheet", "spreadsheet", "ySheets"),
    app("yantrik-studio", "studio", "Studio"),
    app("yantrik-system-monitor", "system-monitor", "System Monitor"),
    app("yantrik-terminal", "terminal", "Terminal"),
    app("yantrik-text-editor", "editor", "Editor"),
    app("yantrik-weather", "weather", "Weather"),
];

/// The app of the framework that `program` (a name, or a path to it) is.
pub fn by_program(program: &str) -> Option<&'static FrameworkApp> {
    let name = std::path::Path::new(program.trim()).file_name().and_then(|n| n.to_str())?;
    FRAMEWORK_APPS.iter().find(|a| a.program == name)
}

/// The app of the framework whose id is `id`, as its surface and its socket name it.
pub fn by_id(id: &str) -> Option<&'static FrameworkApp> {
    FRAMEWORK_APPS.iter().find(|a| a.id == id)
}

/// The first number a Mind's window has: 1 is the person's.
pub const FIRST_INSTANCE: u32 = 2;

/// The number in a Mind's window spelling, as `terminal#2` and `terminal.i2` both carry it: ASCII
/// digits only, no sign, no leading zero, `2..=9999`. The one rule everywhere a window is named.
pub fn window_number(digits: &str) -> Option<u32> {
    if digits.is_empty() || digits.len() > 4 || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (FIRST_INSTANCE..=9999).contains(&n).then_some(n)
}

/// The Wayland app id of the windows of `app` run under `profile`: its program, and for a Mind's numbered instance the
/// number behind it (`yantrik-terminal.i2`). With the program alone two Terminals could not be told apart, and the
/// wrong one came forward (#2083). An app that can show a secret keeps its plain id: the compositor's `private=` list
/// names it by that.
pub fn window_id(app: &FrameworkApp, profile: &str) -> String {
    match profile.strip_prefix('i').and_then(window_number) {
        Some(n) if !app.takes_secret => format!("{}.i{n}", app.program),
        _ => app.program.to_string(),
    }
}

/// The instance a window that declares `declared` belongs to, as the shell registers it (`terminal.i2`): the other way
/// round of [`window_id`]. `None` for every other window.
pub fn instance_of_window(declared: &str) -> Option<String> {
    let declared = declared.trim().to_lowercase();
    let (program, n) = declared.rsplit_once(".i")?;
    let app = FRAMEWORK_APPS.iter().find(|a| a.program == program)?;
    window_number(n).map(|n| format!("{}.i{n}", app.id))
}

/// The app behind a numbered instance, by whichever name `id` is: `yantrik-terminal` for the window's `yantrik-terminal.i2`,
/// `terminal` for the shell's `terminal.i2`. Any other id is itself. For every question about what the app IS (its icon, what
/// it may show, whether it is one of ours): the number says whose it is, and nothing else.
pub fn without_instance(id: &str) -> &str {
    match id.rsplit_once(['.']) {
        Some((app, n)) if n.strip_prefix(['i', 'I']).and_then(window_number).is_some()
            && FRAMEWORK_APPS.iter().any(|a| a.program.eq_ignore_ascii_case(app.trim()) || a.id.eq_ignore_ascii_case(app.trim())) => app,
        _ => id,
    }
}

/// What a Mind's describe is told while the app is starting. Word for word; the apps that say it
/// themselves (Email's first describe) build it from here.
pub fn describe_while_starting(name: &str) -> String {
    format!("{name} is starting; ask again in a moment.")
}

/// What the person calls the app with surface id `id`; the id itself for one not in the list.
pub fn name_of(id: &str) -> &str {
    by_id(id).map_or(id, |a| a.name)
}

/// The compositor's own `rc.xml`, compiled in: the one place the private list lives.
const COMPOSITOR_RC: &str = include_str!("../../../config/labwc/rc.xml");

/// The app ids `private=` of `<yantrik>` in the compositor's `rc.xml` names (the locator names them
/// without a title and never pictures them). Empty when the list cannot be read: callers treat
/// that as "everything is private".
pub fn private_programs() -> Vec<&'static str> {
    private_list(COMPOSITOR_RC)
}

/// The `private=` list of the `<yantrik>` element in `xml`: the compiled `rc.xml`, or the installed one.
pub fn private_list(xml: &str) -> Vec<&str> {
    // The element, not the comment above it that quotes the attribute.
    let Some(start) = xml.find("<yantrik locator=") else { return Vec::new() };
    let rest = &xml[start..];
    let tag = &rest[..rest.find("/>").unwrap_or(rest.len())];
    let Some(from) = tag.find("private=\"").map(|i| i + "private=\"".len()) else { return Vec::new() };
    let list = &tag[from..];
    list.split('"').next().unwrap_or("").split_whitespace().collect()
}

#[cfg(test)]
mod private_list_tests {
    use super::{FRAMEWORK_APPS, by_id};
    use super::private_programs;

    #[test]
    fn every_framework_app_that_takes_a_secret_is_on_the_private_list() {
        let private = private_programs();
        let missing: Vec<&str> = FRAMEWORK_APPS
            .iter()
            .filter(|a| a.takes_secret && !private.contains(&a.program))
            .map(|a| a.program)
            .collect();
        assert!(
            missing.is_empty(),
            "these apps take a secret but are missing from private= in config/labwc/rc.xml: {missing:?}"
        );
    }

    #[test]
    fn the_apps_known_to_take_a_secret_are_marked() {
        for id in ["email", "network", "snippets"] {
            assert!(by_id(id).expect("framework app").takes_secret, "{id} takes a secret");
        }
    }

    #[test]
    fn the_private_list_is_read_whole() {
        let private = private_programs();
        for id in ["yantrik-email", "yantrik-ui", "yantrik-lock", "labwc", "pinentry"] {
            assert!(private.contains(&id), "{id} is on private=");
        }
        assert!(!private.contains(&"yantrik-calendar"));
        assert!(super::private_list("<x/>").is_empty());
    }
}

#[cfg(test)]
mod window_id_tests {
    use super::*;

    #[test]
    fn a_numbered_instance_says_so_and_is_read_back() {
        let of = |id: &str, profile: &str| window_id(by_id(id).unwrap(), profile);
        assert_eq!(of("terminal", "i2"), "yantrik-terminal.i2");
        assert_eq!(instance_of_window("yantrik-terminal.i2").as_deref(), Some("terminal.i2"));
        assert_eq!(instance_of_window("Yantrik-Terminal.I17").as_deref(), Some("terminal.i17"));
        for plain in ["default", "work", "i1", "i02", "i", "i99999", "i-3"] {
            assert_eq!(of("terminal", plain), "yantrik-terminal", "{plain}");
        }
        for other in ["yantrik-terminal", "yantrik-terminal.i1", "terminal.i2", "foot.i2", ".i2", ""] {
            assert_eq!(instance_of_window(other), None, "{other}");
        }
    }

    #[test]
    fn the_app_behind_a_number_is_named_either_way_and_nobody_elses_id_is_cut() {
        assert_eq!(without_instance("yantrik-terminal.i2"), "yantrik-terminal");
        assert_eq!(without_instance("Yantrik-Terminal.I2"), "Yantrik-Terminal");
        assert_eq!(without_instance("terminal.i2"), "terminal");
        for other in ["yantrik-terminal", "terminal.i1", "org.gnome.i3", "foot.i2", "yantrik-terminal.x2", "", ".i2"] {
            assert_eq!(without_instance(other), other);
        }
    }

    /// `private=` in the compositor's rc.xml names a program: with a number behind it, its window would be pictured.
    #[test]
    fn an_app_that_can_show_a_secret_never_leaves_the_private_list() {
        let private = private_programs();
        for app in FRAMEWORK_APPS.iter().filter(|a| a.takes_secret) {
            assert!(private.contains(&window_id(app, "i2").as_str()), "{}", app.id);
        }
    }
}
