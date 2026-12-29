//! The browser the person really has, as a name `show_to_person` finds (#2153).
//!
//! The browser is a route of the dock, not a catalogue entry, so a name like "browser" found no
//! entry and was answered "not installed" on a machine where it runs.

use crate::apps::DesktopEntry;

/// The names a person says for the browser they have.
const NAMES: &[&str] = &["browser", "web-browser", "the-browser", "my-browser", "chromium", "chrome", "google-chrome", "firefox"];

/// Whether `name` is one of the words a person says for their browser.
pub fn names_the_browser(name: &str) -> bool {
    let want = name.trim().to_lowercase().replace([' ', '_'], "-");
    NAMES.contains(&want.as_str())
}

/// `installed` with the browser route added as an entry, when this machine has a browser. It goes
/// last, so an entry the catalogue has under a name is found first and launched as it always was.
pub fn with_browser(installed: &[DesktopEntry], has_browser: bool) -> Vec<DesktopEntry> {
    let mut all = installed.to_vec();
    if has_browser && !all.iter().any(|e| e.app_id == "browser") {
        all.push(DesktopEntry {
            app_id: "browser".into(),
            name: "Browser".into(),
            aliases: NAMES.iter().map(|n| (*n).to_string()).collect(),
            ..Default::default()
        });
    }
    all
}

#[cfg(test)]
#[path = "show_browser_tests.rs"]
mod tests;
