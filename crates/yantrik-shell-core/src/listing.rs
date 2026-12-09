//! Which entries the launcher grid lists, and what it calls them.
//!
//! The grid is for apps. The desktop's own screens (About, Permissions, Recipes and so on) and
//! system tools (Htop, Print Settings) are still entries in the catalogue: typing their name in
//! the launcher finds them, Settings reaches them, and `describe shell` lists every one for
//! agents. They are only left out of the grid a person scrolls through.

use crate::apps::DesktopEntry;

/// Built-in screens that are not apps, by `app_id`.
const UNLISTED_BUILTINS: &[&str] = &[
    "about",
    "bond",
    "personality",
    "permissions",
    "recipes",
    "notifications",
    "devices",
    "packages",
    "problems",
    "memory",
    "system",
    "agents",
];

/// System tools that arrive as `.desktop` files, by `app_id`.
const UNLISTED_TOOLS: &[&str] = &["htop", "system-config-printer", "hplip", "hp-uiscan"];

/// Whether `entry` is a system tool or a screen of the desktop rather than an app.
fn is_unlisted(entry: &DesktopEntry) -> bool {
    let id = entry.app_id.as_str();
    let builtin = entry.exec == "__builtin__" && UNLISTED_BUILTINS.contains(&id);
    let name = entry.name.to_lowercase();
    builtin
        || UNLISTED_TOOLS.contains(&id)
        || name == "htop"
        || name == "print settings"
        || id.starts_with("system-config-printer")
}

/// Mark the entries the grid does not list. Called wherever entries are made.
pub fn mark_unlisted(entries: &mut [DesktopEntry]) {
    for entry in entries {
        entry.unlisted = is_unlisted(entry);
    }
}

/// The name the grid shows. Everything keeps its own name except the stock browser.
pub fn grid_name(entry: &DesktopEntry) -> String {
    let is_browser =
        entry.categories.contains("WebBrowser") || entry.app_id.to_lowercase().contains("chromium");
    if is_browser && entry.name.to_lowercase().contains("chromium") {
        "Browser".into()
    } else {
        entry.name.clone()
    }
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
