//! Which reads of a chat may be answered aloud: the ones that are named here, and no others.
//!
//! A chat's marks (`taint_scope`: `calendar.list`, `email.search`, `os_describe`, ...) are names of what it read, written by
//! the bridge or the shell where the read happened. The list below is the safe reads, by name. Everything else keeps the
//! chat's answers on the screen: mail, a vault, a card, a screen, another agent's session, a name nobody has met yet, and a
//! name that cannot be read. The list names what is safe and never what is dangerous, so a read added tomorrow is private
//! until someone puts it here. The answer is never judged by its words (that is `codes`, a second and separate line).

/// Apps whose acts (`<app>.<action>`) read only what the person may hear: the calendar, the clock, the weather, the music
/// player, notes.
pub const SAFE_APPS: &[&str] = &["calendar", "clock", "weather", "music", "notes"];

/// The shell's own settings, which only answer with the value that was set, and web search and page (`shell.<action>`).
pub const SAFE_SHELL: &[&str] = &[
    "set_volume", "set_mute", "set_brightness", "set_mic_mute", "mute_mic", "set_theme", "set_dark_style", "set_do_not_disturb",
    "set_power_profile", "set_auto_lock", "web_search", "web_fetch",
];

/// Reads known by their own name: web search and page, the weather, the list of open apps, and the mind's own memory
/// (`memory_` and the tool's name, as `mind_memory.py` writes it).
pub const SAFE_NAMES: &[&str] = &[
    "web_search", "web_fetch", "get_weather", "list_apps", "memory_remember", "memory_recall", "memory_beliefs", "memory_explain", "memory_forget",
];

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

/// Whether any read of the chat does.
pub fn any_keeps_on_screen<S: AsRef<str>>(reads: &[S]) -> bool {
    reads.iter().any(|r| keeps_on_screen(r.as_ref()))
}

/// The read a step line of a mind stands for (`⚙️ os_act calendar.list {...}` is `calendar.list`, `⚙ web_search...` is
/// `web_search`), or `None` when the line is no step. A step that names nothing is the empty read, which is not safe.
pub fn tool_read(line: &str) -> Option<String> {
    let rest = line.trim_start();
    let rest = rest.strip_prefix('\u{2699}')?;
    let rest = rest.trim_start_matches('\u{fe0f}').trim_start();
    let word = |s: &str| s.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')).collect::<String>().trim_end_matches('.').to_string();
    let name = word(rest);
    let name = name.strip_prefix("mcp_yantrik_os_").unwrap_or(&name).to_string();
    if name == "os_act" {
        let after = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')).trim_start();
        return Some(word(after));
    }
    Some(name)
}
