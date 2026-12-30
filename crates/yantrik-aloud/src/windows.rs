//! Which open windows are harmless to a read of the screen (#2179): ours, by the id the shell gives them, and nothing else. Mail, a browser,
//! the vault, the terminal and the snippets are not among them, and neither is any window of an app nobody here has named (Geary, Outlook,
//! Vivaldi, KWallet): the list names what is harmless and never what is dangerous.

/// Our own apps, by the id the shell gives their windows (`app_names`: `sysmonitor`, `downloads`, `image`), and the names they are known by.
pub const HARMLESS_WINDOWS: &[&str] = &[
    "arcade", "calendar", "clock", "containers", "container-manager", "documents", "document-editor", "downloads", "download-manager", "editor",
    "text-editor", "image", "image-viewer", "music", "music-player", "network", "network-manager", "notes", "presentation", "resident", "spreadsheet",
    "studio", "sysmonitor", "system-monitor", "weather",
];

/// The id as the shell keeps it: lower case, without the `app-` of a surface or the `yantrik-` of a window's own id.
pub fn fold(id: &str) -> String {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_prefix("app-").unwrap_or(&id);
    id.strip_prefix("yantrik-").unwrap_or(id).to_string()
}

pub fn is_harmless(id: &str) -> bool {
    HARMLESS_WINDOWS.contains(&fold(id).as_str())
}

/// Whether the windows that are open are known and every one of them is harmless.
pub fn only_harmless_open(open: Option<&[String]>) -> bool {
    open.is_some_and(|ids| ids.iter().all(|id| is_harmless(id)))
}
