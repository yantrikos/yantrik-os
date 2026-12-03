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
}

const fn app(program: &'static str, id: &'static str, name: &'static str) -> FrameworkApp {
    FrameworkApp { program, id, name, viewable: false, takes_secret: false }
}

/// An app whose window can show a secret: see [`FrameworkApp::takes_secret`].
const fn secret_app(program: &'static str, id: &'static str, name: &'static str) -> FrameworkApp {
    FrameworkApp { program, id, name, viewable: false, takes_secret: true }
}

/// Every app of the framework. None is viewable under step 1 of design #978.
pub const FRAMEWORK_APPS: &[FrameworkApp] = &[
    app("yantrik-arcade", "arcade", "Arcade"),
    app("yantrik-calendar", "calendar", "Calendar"),
    app("yantrik-container-manager", "containers", "Containers"),
    app("yantrik-document-editor", "documents", "yDoc"),
    app("yantrik-download-manager", "download-manager", "Downloads"),
    secret_app("yantrik-email", "email", "Email"),
    app("yantrik-image-viewer", "image-viewer", "Images"),
    app("yantrik-mind-desk", "mind-desk", "Mind Desk"),
    app("yantrik-music-player", "music", "Music"),
    secret_app("yantrik-network-manager", "network", "Network"),
    app("yantrik-notes", "notes", "Notes"),
    app("yantrik-presentation", "presentation", "yPresent"),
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

/// What a Mind's describe is told while the app is starting. Word for word; the apps that say it
/// themselves (Email's first describe) build it from here.
pub fn describe_while_starting(name: &str) -> String {
    format!("{name} is starting; ask again in a moment.")
}

/// What the person calls the app with surface id `id`; the id itself for one not in the list.
pub fn name_of(id: &str) -> &str {
    by_id(id).map_or(id, |a| a.name)
}

#[cfg(test)]
mod private_list_tests {
    use super::{FRAMEWORK_APPS, by_id};
    use std::path::Path;

    /// The app ids `private=` of `<yantrik>` in the compositor's rc.xml names.
    fn private_ids() -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/labwc/rc.xml");
        let xml = std::fs::read_to_string(&path).expect("config/labwc/rc.xml");
        // The element, not the comment above it that quotes the attribute.
        let start = xml.find("<yantrik locator=").expect("the <yantrik locator=...> element");
        let tag = &xml[start..start + xml[start..].find("/>").expect("the element ends")];
        let from = tag.find("private=\"").expect("private= on <yantrik>") + "private=\"".len();
        let list = &tag[from..from + tag[from..].find('"').expect("private= closes")];
        list.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn every_framework_app_that_takes_a_secret_is_on_the_private_list() {
        let private = private_ids();
        let missing: Vec<&str> = FRAMEWORK_APPS
            .iter()
            .filter(|a| a.takes_secret && !private.iter().any(|p| p == a.program))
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
}
