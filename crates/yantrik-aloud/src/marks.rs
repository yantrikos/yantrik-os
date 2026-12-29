//! Which reads of a chat may be answered aloud: the ones that are named here, and no others.
//!
//! A chat's marks (`taint_scope`: `calendar.list`, `email.search`, `os_describe`, ...) are names of what it read, written by
//! the bridge or the shell where the read happened. The list below is the safe reads, by name. Everything else keeps the
//! chat's answers on the screen: mail, a vault, a card, a screen, notes, the mind's memory, another agent's session, a name
//! nobody has met yet, and a name that cannot be read. The list names what is safe and never what is dangerous, so a read
//! added tomorrow is private until someone puts it here. A list of marks that is full counts as private: what came after
//! the last one kept is not known. The marks are the only judge of a mind that writes them; the answer is never judged by
//! its words (that is `codes`, a second and separate line), and step lines are never judged at all. Which minds write marks is not
//! decided here, by name: a mind says so when it attaches (`marks_recall`, #2111), and the shell asks the host.

/// Apps whose acts (`<app>.<action>`) read only what the person may hear: the calendar, the clock, the weather, the music
/// player. An app that calls itself "calendar" counts as one: the shell does not check whether it is ours, and nothing here pretends to.
pub const SAFE_APPS: &[&str] = &["calendar", "clock", "weather", "music"];

/// The shell's own settings, which only answer with the value that was set, and opening an app (`shell.<action>`).
pub const SAFE_SHELL: &[&str] = &[
    "set_volume", "set_mute", "set_brightness", "set_mic_mute", "mute_mic", "set_theme", "set_dark_style", "set_do_not_disturb",
    "set_power_profile", "set_auto_lock", "open_app",
];

/// Reads known by their own name: web search and page, the weather, the list of apps, and remembering something
/// (`memory_remember`, as `mind_memory.py` writes it). Recalling it is not here: what a memory holds is private.
pub const SAFE_NAMES: &[&str] = &["web_search", "web_fetch", "get_weather", "os_apps", "memory_remember"];

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// Whether this one read is on the safe list.
pub fn is_safe(read: &str) -> bool {
    let name = read.trim().to_ascii_lowercase();
    match name.split_once('.') {
        Some((app, action)) => is_name(app) && is_name(action) && (SAFE_APPS.contains(&app) || (app == "shell" && SAFE_SHELL.contains(&action))),
        None => SAFE_NAMES.contains(&name.as_str()),
    }
}

/// Whether any read of the chat is not on the safe list, or the list is full (`kept` is how many marks the shell keeps for a chat).
pub fn any_keeps_on_screen<S: AsRef<str>>(reads: &[S], kept: usize) -> bool {
    reads.len() >= kept || reads.iter().any(|r| !is_safe(r.as_ref()))
}
