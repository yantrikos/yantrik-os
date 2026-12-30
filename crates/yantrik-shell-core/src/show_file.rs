//! A made or named file, shown on the person's own screen (#2153, part of #2150).

use crate::agent_open::{is_yantrik_app, Handler, BROWSER_GO_TYPES};
use crate::apps::DesktopEntry;
use crate::office::is_libreoffice;
use crate::page_place::MAX_PAGES;
use crate::show_app::{gate, Situation};

/// What the file system says of the file, read by the caller.
#[derive(Debug, Clone, Copy)]
pub struct FileFacts {
    pub regular: bool,
    pub executable: bool,
    /// Another name leads to the same file (`st_nlink` above 1): as the mind's own browser, we do not follow it.
    pub linked: bool,
}

/// What to show, and what to tell the person about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub receipt: String,
    pub answer: String,
}

/// What runs, or unpacks into what runs: never opened, whatever app the person has for it.
const RUNS: &[&str] = &[
    "desktop", "sh", "bash", "zsh", "fish", "command", "run", "bin", "appimage", "exe", "msi", "bat", "cmd", "com", "scr", "jar",
    "py", "pl", "rb", "php", "lua", "ps1", "vbs", "deb", "rpm", "snap", "flatpakref", "apk", "so", "service", "timer", "socket",
    "zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "iso", "dmg",
];

/// Local types that open in the editor, the viewers or the office apps, beside the browser's own.
const OTHER_TYPES: &[&str] = &[
    "pdf", "log", "tsv", "yaml", "yml", "toml", "ini", "rtf", "docx", "doc", "odt", "xlsx", "xls", "ods", "pptx", "ppt", "odp",
    "tif", "tiff",
];

/// The types the browser runs or loads from, which can send what is written in them (#2153): the one list the
/// card, the grade and the browser's own opening go by. `.xml` and `.xhtml` open in the editor and are not here.
pub const PAGE_TYPES: &[&str] = &[".html", ".htm", ".svg"];

/// The one line the card says of such a page.
pub const PAGE_CARD_LINE: &str = "Opens in your browser. The page can show the pictures beside it and can take you to another address by itself.";

/// Whether a file of this name is a page for the browser.
pub fn is_page(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    PAGE_TYPES.iter().any(|t| lower.ends_with(t))
}

/// Why a name is refused whatever it is: it spells a dot as `%2e`, or holds a character that cannot be seen where
/// writing does not need it ("می‌خواهم.txt" and "I ❤️ cats.html" are names a person gives).
pub fn odd_name(name: &str) -> Option<&'static str> {
    if name.to_ascii_lowercase().contains("%2e") {
        return Some("it spells a dot as `%2e`");
    }
    let hides = name.chars().any(char::is_control) || yantrik_invisible::hides_in_text(name);
    hides.then_some("it holds a character that cannot be seen")
}

/// Whether this file would run, or unpack into what runs: by its last extension, or the execute bit.
pub fn would_run(file: &str, facts: FileFacts) -> bool {
    facts.executable || extension(file).is_some_and(|ext| RUNS.contains(&ext.as_str()))
}

fn extension(file: &str) -> Option<String> {
    let (stem, ext) = file.trim().rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
}

fn known(ext: &str) -> bool {
    OTHER_TYPES.contains(&ext) || BROWSER_GO_TYPES.iter().any(|t| t.trim_start_matches('.') == ext)
}

fn refused(file: &str, why: &str) -> String {
    format!("{why} so nothing was opened; the person can open {file} from Files.")
}

/// An installed app that is neither LibreOffice nor a shell or a terminal, which may open a PDF.
fn plain_viewer(entry: &DesktopEntry) -> bool {
    let program = entry.exec.split_whitespace().next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    !is_libreoffice(entry)
        && !entry.categories.to_lowercase().contains("terminalemulator")
        && !matches!(program, "sh" | "bash" | "zsh" | "env" | "xterm" | "foot" | "x-terminal-emulator" | "python" | "python3")
}

/// Whether a file may be shown now, by the app the person's own rule picked. `file` is its name,
/// `handler` that app, `s` the shell's own record of the turn.
pub fn decide(file: &str, facts: FileFacts, handler: Handler, s: &Situation) -> Result<Opened, String> {
    gate(s)?;
    let Some(ext) = extension(file) else {
        return Err(refused(file, "This file has no type a mind may open for the person,"));
    };
    if would_run(file, facts) {
        return Err(refused(file, "This file would run, and nothing that runs is opened for the person,"));
    }
    if !known(&ext) {
        return Err(refused(file, &format!("`.{ext}` is a type that is not known to be safe to open,")));
    }
    if !facts.regular {
        return Err(refused(file, "This is not a regular file,"));
    }
    if facts.linked {
        return Err(refused(file, "This file has another name leading to it, which is not followed,"));
    }
    let entry = |id: &str| {
        let stem = id.trim().strip_suffix(".desktop").unwrap_or(id.trim());
        s.installed.iter().find(|e| e.app_id.eq_ignore_ascii_case(stem))
    };
    let allowed = match handler {
        Handler::ImageViewer | Handler::TextEditor | Handler::Browser => true,
        Handler::MediaPlayer => false,
        Handler::Desktop(id) => entry(id).is_some_and(|e| is_yantrik_app(e) || (ext == "pdf" && plain_viewer(e))),
    };
    if !allowed {
        return Err(refused(file, "No app of the person's that is safe for a mind to start opens this,"));
    }
    let mut answer = format!("{file} is coming up in {} now; nothing more to do for that.", app_words(handler, s.installed));
    if matches!(handler, Handler::Browser) && is_page(file) {
        answer += &format!(" The address lives until the desktop restarts, or until {MAX_PAGES} newer pages were shown; then show it again.");
    }
    Ok(Opened { receipt: format!("Opened {file} for you"), answer })
}

/// The name of an app as the answer says it.
pub fn app_words(handler: Handler, installed: &[DesktopEntry]) -> String {
    match handler {
        Handler::Browser => "the browser".into(),
        Handler::ImageViewer => "Images".into(),
        Handler::TextEditor => "the editor".into(),
        Handler::MediaPlayer => "the media player".into(),
        Handler::Desktop(id) => {
            let stem = id.trim().strip_suffix(".desktop").unwrap_or(id.trim());
            installed
                .iter()
                .find(|e| e.app_id.eq_ignore_ascii_case(stem) && !e.name.is_empty())
                .map_or_else(|| stem.to_string(), |e| e.name.clone())
        }
    }
}

#[cfg(test)]
#[path = "show_file_tests.rs"]
mod tests;
