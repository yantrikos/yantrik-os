//! What an agent or the Mind may open or launch, decided in one place (#942, #953).
//!
//! A person opens a file in whatever app handles it. A non-person caller does not: a browser
//! that opens a local page shows other local files on screen (a frame of `file:///home/…/.ssh/…`
//! renders though script cannot read it), and LibreOffice evaluates links and macros with all of
//! the person's rights. Only Yantrik's own framework apps apply `home_paths` and Private mode
//! themselves, so they are the only apps an agent may reach at all. Even they give a Mind no
//! window (#978 step 1): the refusal says to use the app's actions and `os_describe`, which start
//! the app on demand with no window. Every shell route that opens a file or starts an app asks
//! here, so no handler is a gap to close one type at a time.
//!
//! Anything that cannot be told is refused: a handler that is not installed may be anything.

use crate::apps::{exec_argv, DesktopEntry};
use crate::framework;
use crate::office::{is_libreoffice, CLOSED_TO_AGENTS};

/// Names that mean LibreOffice to a caller, whether or not an entry is installed under them.
const OFFICE_NAMES: &[&str] = &["libreoffice", "soffice", "writer", "calc", "impress", "draw", "office"];

/// What the shell's one MIME rule picked to open a file in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Handler<'a> {
    /// `yantrik-image-viewer`.
    ImageViewer,
    /// `yantrik-text-editor`.
    TextEditor,
    /// The shell's media route, which is mpv.
    MediaPlayer,
    /// The machine's web browser.
    Browser,
    /// An installed app, by desktop entry id (with or without `.desktop`).
    Desktop(&'a str),
}

fn canon(s: &str) -> String {
    s.trim().to_lowercase().replace([' ', '-'], "_")
}

/// The program an entry runs, by its file name.
fn program(entry: &DesktopEntry) -> String {
    exec_argv(&entry.exec, None)
        .first()
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_string())
        .unwrap_or_default()
}

fn shown(entry: &DesktopEntry) -> &str {
    if entry.name.is_empty() { &entry.app_id } else { &entry.name }
}

/// Whether `entry` is one of Yantrik's framework apps: listed, and running its own program.
pub fn is_yantrik_app(entry: &DesktopEntry) -> bool {
    !is_libreoffice(entry)
        && framework::FRAMEWORK_APPS.iter().any(|a| a.program == entry.app_id && program(entry) == a.program)
}

/// The refusal for a Mind asking for a window of the framework app that runs `program`: its name
/// as the catalogue shows it, and the surface to use instead (#978 step 1).
fn no_window_for_minds(program: &str, installed: &[DesktopEntry]) -> String {
    let app = framework::by_program(program).expect("a framework program");
    let name = installed
        .iter()
        .find(|e| e.app_id == app.program && !e.name.is_empty())
        .map_or_else(|| app.name.to_string(), |e| e.name.clone());
    framework::refused_for_minds(&name, app.id)
}

/// [`no_window_for_minds`] for a launch. A refused Terminal never points a Mind at the person's
/// window: `open_app terminal` gives it its own, `terminal#N` (#1742).
fn no_window_for_launch(program: &str, installed: &[DesktopEntry]) -> String {
    if framework::by_program(program).is_some_and(|a| a.id == "terminal") {
        return "The person's Terminal is theirs and is not yours to open or drive; `open_app terminal` gives you your own window, `terminal#N`.".to_string();
    }
    no_window_for_minds(program, installed)
}

fn not_a_yantrik_app(what: &str) -> String {
    format!("Agents can open files only in Yantrik's own apps; {what} isn't one of them. Nothing was opened.")
}

/// The apps whose own surface opens a file by its path, as (program, surface id, act, argument).
/// The one list a refusal points from; a test holds each to the app's own source.
pub(crate) const OPENS_BY_PATH: &[(&str, &str, &str, &str)] = &[
    ("yantrik-text-editor", "editor", "open", "path"),
    ("yantrik-image-viewer", "image-viewer", "open", "path"),
    ("yantrik-document-editor", "documents", "open", "path"),
    ("yantrik-spreadsheet", "spreadsheet", "open", "path"),
    ("yantrik-presentation", "presentation", "open", "path"),
];

/// The local file types the browser's `go` opens (`WEB_TYPES` in its `local_files.py`; a test holds
/// the two together). A type not here, a PDF among them, is refused by `go`, so a Mind is not sent there.
pub(crate) const BROWSER_GO_TYPES: &[&str] = &[
    ".html", ".htm", ".xhtml", ".svg", ".txt", ".md", ".css", ".js", ".mjs", ".json", ".map", ".xml", ".csv", ".png",
    ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".ico", ".woff", ".woff2", ".ttf", ".otf", ".wasm", ".mp3",
    ".ogg", ".wav", ".mp4", ".webm",
];

/// Whether the browser's `go` opens a local file named `path`, by its type.
fn browser_go_opens(path: &str) -> bool {
    let lower = path.to_lowercase();
    BROWSER_GO_TYPES.iter().any(|t| lower.ends_with(t))
}

/// The act a Mind may use in place of a window: surface, act, argument.
type Way = (&'static str, &'static str, &'static str);

fn way_of(program: &str) -> Option<Way> {
    OPENS_BY_PATH.iter().find(|(p, ..)| *p == program).map(|(_, s, a, g)| (*s, *a, *g))
}

/// The one rule: why a Mind is refused a window for `handler`, and the act of its own it may use
/// instead, if any. Refusing is the first half; nothing here lets a handler through.
fn decide(handler: Handler, installed: &[DesktopEntry]) -> (String, Option<Way>) {
    match handler {
        Handler::ImageViewer => (no_window_for_minds("yantrik-image-viewer", installed), way_of("yantrik-image-viewer")),
        Handler::TextEditor => (no_window_for_minds("yantrik-text-editor", installed), way_of("yantrik-text-editor")),
        // mpv follows playlists to other local files and draws subtitle files on screen, so a
        // protected text file would be readable through it. There is no framework video app.
        Handler::MediaPlayer => (not_a_yantrik_app("the media player"), None),
        // The browser app's own `go` holds a local file to `home_paths` and a web type (#1152).
        Handler::Browser => (not_a_yantrik_app("the browser"), Some(("browser", "go", "url"))),
        Handler::Desktop(id) => {
            let stem = id.trim().strip_suffix(".desktop").unwrap_or(id.trim());
            match installed.iter().find(|e| e.app_id.eq_ignore_ascii_case(stem)) {
                Some(e) if is_libreoffice(e) => (CLOSED_TO_AGENTS.to_string(), None),
                Some(e) if is_yantrik_app(e) => (no_window_for_minds(&e.app_id, installed), way_of(&e.app_id)),
                Some(e) => (not_a_yantrik_app(shown(e)), None),
                None if OFFICE_NAMES.iter().any(|n| canon(stem).contains(n)) => (CLOSED_TO_AGENTS.to_string(), None),
                None => (not_a_yantrik_app(&format!("`{stem}` (not installed, so what it runs cannot be told)")), None),
            }
        }
    }
}

/// The verdict for an agent or the Mind opening a file in `handler`, `installed` being the
/// catalogue. Call it only for a non-person caller.
pub fn may_open_file(handler: Handler, installed: &[DesktopEntry]) -> Result<(), String> {
    Err(decide(handler, installed).0)
}

/// What a Mind's `files_open` by whole path is told, in one sentence: the act of its own that opens
/// this file, from the same rule that refuses it, or that the person can open it from Files.
pub fn refusal_for_path(handler: Handler, installed: &[DesktopEntry], path: &str) -> String {
    let way = decide(handler, installed).1;
    // The browser's `go` opens a local file only of the types it lists: for a PDF it is no way.
    let way = way.filter(|(surface, ..)| *surface != "browser" || browser_go_opens(path));
    match way {
        Some((surface, act, arg)) => format!(
            "files_open opens a window for the person, not for you; to open `{path}` use os_act {surface} `{act}` {arg}={path}"
        ),
        None => format!(
            "files_open opens a window for the person, not for you, and no act of yours opens `{path}`; the person can open it from Files"
        ),
    }
}

/// The verdict for an agent or the Mind launching the app `name` (any spelling `open_app` takes).
/// A name no catalogue entry carries is one of the shell's own screens or routes, which
/// `check_launchable` has already vetted.
pub fn may_launch(name: &str, installed: &[DesktopEntry]) -> Result<(), String> {
    let want = canon(name);
    let bare = want.strip_prefix("yantrik_").unwrap_or(&want);
    if OFFICE_NAMES.contains(&bare) {
        return Err(CLOSED_TO_AGENTS.to_string());
    }
    // The dock routes these to external programs even without a catalogue.
    match bare {
        "browser" => return Err(not_a_yantrik_app("the browser")),
        "blender" => return Err(not_a_yantrik_app("Blender")),
        _ => {}
    }
    let carries = |e: &&DesktopEntry| {
        let id = canon(&e.app_id);
        // Both the surface resolver and the dock accept the displayed name.
        id == want
            || (!e.name.is_empty() && canon(&e.name) == want)
            || id.strip_prefix("yantrik_") == Some(want.as_str())
            || e.surface.as_deref().is_some_and(|s| canon(s) == want)
            || e.aliases.iter().any(|a| canon(a) == want)
    };
    for e in installed.iter().filter(carries) {
        if is_libreoffice(e) {
            return Err(CLOSED_TO_AGENTS.to_string());
        }
        if is_yantrik_app(e) {
            return Err(no_window_for_launch(&e.app_id, installed));
        }
        // A program prefix alone does not make an entry a framework app.
        if e.exec != "__builtin__" {
            return Err(format!(
                "Agents can launch only Yantrik's own apps; {} isn't one of them. Nothing was launched.",
                shown(e)
            ));
        }
    }
    // An app of the framework by its surface id or program, with no catalogue entry to say so.
    if let Some(app) = framework::FRAMEWORK_APPS.iter().find(|a| canon(a.id) == bare || canon(a.program) == want) {
        return Err(no_window_for_launch(app.program, installed));
    }
    Ok(())
}

#[cfg(test)]
#[path = "agent_open_tests.rs"]
mod tests;
