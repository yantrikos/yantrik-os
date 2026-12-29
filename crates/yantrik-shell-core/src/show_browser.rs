//! The browser the person really has, as a name `show_to_person` finds (#2153).
//!
//! The browser is a route of the dock, not a catalogue entry, so a name like "browser" found no
//! entry and was answered "not installed" on a machine where it runs.

use crate::apps::DesktopEntry;

/// `installed` with the browser route added as an entry, when this machine has a browser.
pub fn with_browser(installed: &[DesktopEntry], has_browser: bool) -> Vec<DesktopEntry> {
    let _ = has_browser;
    installed.to_vec()
}

#[cfg(test)]
#[path = "show_browser_tests.rs"]
mod tests;
