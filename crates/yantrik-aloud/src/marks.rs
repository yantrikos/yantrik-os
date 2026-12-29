//! Which reads of a chat may be answered aloud: the ones that are named here, and no others.
//!
//! A chat's marks (`taint_scope`: `calendar.list`, `email.search`, `os_describe`, ...) are names of what it read, written by
//! the bridge or the shell where the read happened. The list below is the safe reads, by name. Everything else keeps the
//! chat's answers on the screen: mail, a vault, a card, a screen, notes, the mind's memory, another agent's session, a name
//! nobody has met yet, and a name that cannot be read. The list names what is safe and never what is dangerous, so a read
//! added tomorrow is private until someone puts it here. A list of marks that is full counts as private: what came after
//! the last one kept is not known. The marks are the only judge of a mind that writes them; the answer is never judged by
//! its words (that is `codes`, a second and separate line), and step lines are never judged at all.

/// Apps whose acts (`<app>.<action>`) read only what the person may hear: the calendar, the clock, the weather, the music
/// player. Only when the app is one we ship ([`ours_only`]).
pub const SAFE_APPS: &[&str] = &["calendar", "clock", "weather", "music"];

/// The shell's own settings, which only answer with the value that was set, and opening an app (`shell.<action>`).
pub const SAFE_SHELL: &[&str] = &[
    "set_volume", "set_mute", "set_brightness", "set_mic_mute", "mute_mic", "set_theme", "set_dark_style", "set_do_not_disturb",
    "set_power_profile", "set_auto_lock", "open_app",
];

/// Reads known by their own name: web search and page, the weather, the list of apps, and remembering something
/// (`memory_remember`, as `mind_memory.py` writes it). Recalling it is not here: what a memory holds is private.
pub const SAFE_NAMES: &[&str] = &["web_search", "web_fetch", "get_weather", "os_apps", "memory_remember"];

/// What a read that is not on the list is turned into by [`ours_only`]: a name nobody has met.
const NOT_OURS: &str = "not-ours";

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

/// Whether this one read keeps the answers of its chat on the screen.
pub fn keeps_on_screen(read: &str) -> bool {
    !is_safe(read)
}

/// Whether any read of the chat does, or the list is full (`kept` is how many marks the shell keeps for a chat).
pub fn any_keeps_on_screen<S: AsRef<str>>(reads: &[S], kept: usize) -> bool {
    reads.len() >= kept || reads.iter().any(|r| keeps_on_screen(r.as_ref()))
}

/// An app entry of the safe list counts only for the app that we ship: `ours` says whether an app of this name is one. An entry of
/// another app by the same name is turned into a read that is not safe.
pub fn ours_only<S: AsRef<str>>(reads: &[S], ours: impl Fn(&str) -> bool) -> Vec<String> {
    reads
        .iter()
        .map(|read| {
            let read = read.as_ref();
            match read.trim().to_ascii_lowercase().split_once('.') {
                Some((app, _)) if SAFE_APPS.contains(&app) && !ours(app) => format!("{NOT_OURS}.{read}"),
                _ => read.to_string(),
            }
        })
        .collect()
}
