//! A look at an app counts as that app, and a look at the screen counts as what is open (#2179). Decided when the read happens, by the shell,
//! from what the shell knows (is the app one it knows, which windows are open), and kept with the mark. What cannot be told is of the third kind.

use crate::marks::{is_safe, kind_of, Kind, OWN_APPS, SAFE_APPS};

/// Windows whose text must not be read aloud by a look at the screen: mail, the vault, a browser (by what the shell calls them, folded).
const PRIVATE_WINDOWS: &[&str] = &[
    "mail", "vault", "browser", "firefox", "chrom", "brave", "epiphany", "falkon", "thunderbird", "evolution", "keepass", "bitwarden", "password",
];

fn fold(app: &str) -> String {
    let name = app.trim().to_ascii_lowercase();
    name.strip_prefix("app-").unwrap_or(&name).to_string()
}

fn is_private_window(id: &str) -> bool {
    let id = fold(id);
    PRIVATE_WINDOWS.iter().any(|p| id.contains(p))
}

/// Whether the windows that are open are known and none of them is of mail, the vault or a browser.
fn nothing_private_open(open: Option<&[String]>) -> bool {
    open.is_some_and(|ids| !ids.iter().any(|id| is_private_window(id)))
}

/// A describe of `app`: `known` is whether the shell knows an app of that name (what it says of itself is not enough), `open` the app ids of
/// the windows that are open now, `None` when they cannot be told.
pub fn describe_kind(app: Option<&str>, known: bool, open: Option<&[String]>) -> Kind {
    let Some(app) = app.map(fold).filter(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) else {
        return Kind::WholeChat;
    };
    if !known {
        return Kind::WholeChat;
    }
    if SAFE_APPS.contains(&app.as_str()) || OWN_APPS.contains(&app.as_str()) {
        return Kind::Said;
    }
    // The desktop tells which windows there are, and their titles, and no text of theirs. A title can be a mail's subject: then this
    // answer only. A browser is open nearly always: were it the whole chat, the voice would be gone for good after an hour.
    if app == "shell" && open.is_some() {
        return if nothing_private_open(open) { Kind::Said } else { Kind::ThisAnswer };
    }
    Kind::WholeChat
}

/// A read of the whole screen: only the answer of its turn, unless a window of mail, the vault or a browser is open (or it cannot be told).
pub fn screen_kind(open: Option<&[String]>) -> Kind {
    if nothing_private_open(open) { Kind::ThisAnswer } else { Kind::WholeChat }
}

/// Whether this read is one of the whole screen.
pub fn is_screen_read(name: &str) -> bool {
    matches!(name.trim().to_ascii_lowercase().as_str(), "os_perception" | "os_screen" | "shell.read_screen" | "shell.read_mind_view")
}

/// The kind of a read at the moment it is made. Any read but a describe and a screen goes by its name alone, whatever app is named.
pub fn kind_when_read(read: &str, app: Option<&str>, known: bool, open: Option<&[String]>) -> Kind {
    let name = read.trim().to_ascii_lowercase();
    if name == "os_describe" {
        describe_kind(app, known, open)
    } else if is_screen_read(&name) {
        screen_kind(open)
    } else if is_safe(&name) {
        Kind::Said
    } else {
        kind_of(&name)
    }
}
