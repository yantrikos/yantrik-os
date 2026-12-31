//! A look at an app counts as that app, and a look at the screen counts as what is open (#2179). Decided when the read happens, by the shell,
//! from what the shell knows (is the app one it knows, which windows are open), and kept with the mark. What cannot be told is of the third kind.

use crate::marks::{is_safe, kind_of, Kind, OWN_APPS, SAFE_APPS};
use crate::windows::{is_harmless, only_harmless_open};

/// What the shell knows at the moment of a read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    /// The shell knows an app of the name that was given (what the app says of itself is not enough).
    pub known: bool,
    /// The app ids of the windows that are open now; `None` when that cannot be told.
    pub open: Option<&'a [String]>,
    /// Who sent the notifications that a describe of the desktop lists, as the shell knows them; `None` when that cannot be told.
    pub notices: Option<&'a [String]>,
    /// For a command's output: which kind of command it was, as the bridge says (`plain` or anything else).
    pub command: Option<&'a str>,
}

fn fold(app: &str) -> String {
    let name = app.trim().to_ascii_lowercase();
    name.strip_prefix("app-").unwrap_or(&name).to_string()
}

/// Our own apps whose describe gives state of the machine and nothing of the person's text: only the answer of its turn stays on the screen.
/// By the id the shell resolves (`system-monitor`) and by the id of its windows (`sysmonitor`).
pub const MACHINE_APPS: &[&str] = &["system-monitor", "sysmonitor", "network", "network-manager", "download-manager", "downloads", "studio"];

/// The describe of the desktop itself lists the windows and the last notifications by their titles, no text. A title can be a mail's subject: a
/// notification of a mail app or of an app that is not ours makes it the whole chat; windows of mail or a browser make it this answer (a browser is
/// open nearly always: were it the whole chat the voice would be gone for good after an hour).
fn desktop_kind(seen: &Seen) -> Kind {
    let ours = |id: &String| id == "shell" || is_harmless(id);
    match (seen.notices, seen.open) {
        (Some(notices), Some(_)) if notices.iter().all(ours) => {}
        _ => return Kind::WholeChat,
    }
    if only_harmless_open(seen.open) { Kind::Said } else { Kind::ThisAnswer }
}

/// A describe of `app`: `seen.known` is whether the shell knows an app of that name (what it says of itself is not enough). What cannot be told
/// is of the third kind.
pub fn describe_kind(app: Option<&str>, seen: &Seen) -> Kind {
    let Some(app) = app.map(fold).filter(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) else {
        return Kind::WholeChat;
    };
    if !seen.known {
        return Kind::WholeChat;
    }
    if SAFE_APPS.contains(&app.as_str()) || OWN_APPS.contains(&app.as_str()) {
        Kind::Said
    } else if MACHINE_APPS.contains(&app.as_str()) {
        Kind::ThisAnswer
    } else if app == "shell" {
        desktop_kind(seen)
    } else {
        Kind::WholeChat
    }
}

/// A read of the whole screen: only the answer of its turn, unless a window that is not harmless is open (or it cannot be told).
pub fn screen_kind(open: Option<&[String]>) -> Kind {
    if only_harmless_open(open) { Kind::ThisAnswer } else { Kind::WholeChat }
}

/// Whether this read is one of the whole screen.
pub fn is_screen_read(name: &str) -> bool {
    matches!(name.trim().to_ascii_lowercase().as_str(), "os_perception" | "os_screen" | "shell.read_screen" | "shell.read_mind_view")
}

/// The kind of a read at the moment it is made. Any read but those that need a look goes by its name alone, whatever app is named.
pub fn kind_when_read(read: &str, app: Option<&str>, seen: &Seen) -> Kind {
    let name = read.trim().to_ascii_lowercase();
    match name.as_str() {
        "os_describe" => describe_kind(app, seen),
        // A command that saw the visible folders and no mail, settings or keys; any other, and one that cannot be told, is of the whole chat.
        "a command's output" if seen.command == Some("plain") => Kind::ThisAnswer,
        // The title of a window can be a mail's subject.
        "shell.focus_window" => if only_harmless_open(seen.open) { Kind::ThisAnswer } else { Kind::WholeChat },
        _ if is_screen_read(&name) => screen_kind(seen.open),
        _ if is_safe(&name) => Kind::Said,
        _ => kind_of(&name),
    }
}
