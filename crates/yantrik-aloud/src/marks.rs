//! Which reads of a chat may be answered aloud: the ones that are named here, and no others.
//!
//! A chat's marks (`taint_scope`: `calendar.list`, `email.search`, `os_describe`, ...) are names of what it read, written by
//! the bridge or the shell where the read happened. The list below is the safe reads, by name. Everything else keeps the
//! chat's answers on the screen: mail, a vault, a card, a screen, another agent's session, a name nobody has met yet, and a name
//! that cannot be read. The person's own notes, files and memory are read to them when they ask aloud (the owner's word, 30 December). The list names what is safe and never what is dangerous, so a read
//! added tomorrow is private until someone puts it here. A list of marks that is full counts as private: what came after
//! the last one kept is not known. The marks are the only judge of a mind that writes them; the answer is never judged by
//! its words (that is `codes`, a second and separate line), and step lines are never judged at all. Which minds write marks is not
//! decided here, by name: a mind says so when it attaches (`marks_recall`, #2111), and the shell asks the host.

/// Apps whose acts (`<app>.<action>`) read only what the person may hear: the calendar, the clock, the weather, the music
/// player. An app that calls itself "calendar" counts as one: the shell does not check whether it is ours, and nothing here pretends to.
pub const SAFE_APPS: &[&str] = &["calendar", "clock", "weather", "music"];

/// The shell's own settings, which only answer with the value that was set, opening an app, and the clock of another place (`shell.<action>`).
pub const SAFE_SHELL: &[&str] = &[
    "set_volume", "set_mute", "set_brightness", "set_mic_mute", "mute_mic", "set_theme", "set_dark_style", "set_do_not_disturb",
    "set_power_profile", "set_auto_lock", "open_app", "time_in",
];

/// Reads known by their own name: web search and page, the weather, the list of apps, and remembering something
/// (`memory_remember`, as `mind_memory.py` writes it). Recalling it is in [`OWN_READS`].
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

/// Acts that only show something and hand nothing back but what the mind itself gave and the shell's word about that very call
/// (`shell.show_screen` answers `{showing, section, raised}`). Not `focus_window`: it answers with the window's title.
pub const SAID_SHELL_SHOWS: &[&str] = &["show_screen", "show_web_page"];

/// The apps that hold what the person wrote or keeps: their notes and their files. What these answer is read to the person who asks aloud;
/// secrets in it are for `codes`, as everywhere. Not the snippets (people keep keys there), and not mail, which is no file of theirs.
pub const OWN_APPS: &[&str] = &["notes", "editor", "documents", "spreadsheet", "presentation", "image-viewer"];

/// The other reads of the same: a file looked at or opened for the person, the names of their files (`yos-mcp` leaves no mark for those, a
/// mind asked from a phone names them, #2211), and what the mind remembers of them.
pub const OWN_READS: &[&str] = &["shell.files_look", "shell.files_open", "shell.files_list", "shell.files_find", "memory_recall", "memory_beliefs", "memory_explain"];

/// How long a read keeps the voice quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Nothing.
    Said,
    /// The answer of the turn in which it was read.
    ThisAnswer,
    /// Every answer of the chat, until New chat.
    WholeChat,
}

/// The kind of a read known by its name alone. The lists name what is let through; a name on none of them is of the third kind.
/// (`os_describe`, a command's output, the title of a window and the reads of the whole screen are decided where the read happens, by `looked`: here they cannot be told. Of this answer by its name is only [`MEMORY_UNSURE`].)
pub fn kind_of(read: &str) -> Kind {
    let name = read.trim().to_ascii_lowercase();
    let act = name.split_once('.').filter(|(app, action)| is_name(app) && is_name(action));
    let shows = act.is_some_and(|(app, action)| app == "shell" && SAID_SHELL_SHOWS.contains(&action));
    let own = act.is_some_and(|(app, _)| OWN_APPS.contains(&app)) || OWN_READS.contains(&name.as_str());
    if is_safe(&name) || shows || own {
        Kind::Said
    } else if name == MEMORY_UNSURE {
        Kind::ThisAnswer
    } else {
        Kind::WholeChat
    }
}

/// The second mark that goes with a recalled note made in a chat that had read mail, a password or a page (`sayable.py`): no list names it as said.
pub const MEMORY_NOT_PLAIN: &str = "memory_recall_not_plain";

/// The same for a recalled note of which that is not known: an older one, another mind's, a belief. The owner's word is that what is remembered is
/// read aloud and mail is not (30 December): what may be either stays on the screen for its own answer, and the chat is not silenced by it (#2209).
pub const MEMORY_UNSURE: &str = "memory_recall_unsure";

/// Marks that are only for the voice: they refine `memory_recall`, and cards and commands never see them.
pub const ONLY_FOR_THE_VOICE: &[&str] = &[MEMORY_NOT_PLAIN, MEMORY_UNSURE];
