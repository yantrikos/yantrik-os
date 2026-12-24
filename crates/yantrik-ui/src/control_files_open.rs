//! `files_open` with a whole path (#1907): `~/site/index.html`, `/home/<user>/site/index.html`, or
//! `path`, or `parent` with `name`, in place of a bare `name` in the folder on the Files screen.
//!
//! The path is split by the one splitter `files_new_file` uses (`control_files_cursor::make_target`
//! and `split_whole`) and then judged by the checks `files_open` has always made for a Mind, in
//! their order and unchanged: the folder (`here`), the app the file would open in
//! (`may_open_in_default_app`), the entry itself with links followed (`may_open_entry`). Nothing
//! here reads or moves the person's Files screen: a whole path needs none. What it adds is only
//! stricter: no `.` or `..` and no hidden name at any level, and the entry must be a file.
//!
//! A Mind is never let through the app rule (`agent_verdict`: no window of any kind, #942, #953,
//! #978); a whole path changes nothing there. What it gets is one sentence naming the act of its own
//! that opens this file (the editor's `open path`, the image viewer's, the browser's `go` for the types it opens: a web page or SVG, not a PDF), taken from
//! the rule that refuses (`yantrik_shell_core::agent_open::refusal_for_path`), or that the person can
//! open it from Files. The folder is judged first, so that sentence says nothing of a folder it may
//! not see.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::control_files_cursor::{make_target, Make};
use crate::control_files_mind as mind;
use crate::mime_dispatch::{classify_with, FileAction, MimeDefaults};

/// A file named by its whole path.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Whole {
    /// The folder as the caller spelled it (`~/site`).
    pub label: String,
    /// The file's own name.
    pub name: String,
    /// The folder and the name, `~` expanded.
    pub full: PathBuf,
}

fn given(args: &Value, key: &str) -> bool {
    args[key].as_str().is_some_and(|v| !v.trim().is_empty())
}

/// `None` for a bare `name`, which is a name in the folder on the Files screen as it always was;
/// otherwise the folder and the name, or the sentence that says what is wrong with the form.
pub(crate) fn whole_of(args: &Value, home: &Path) -> Result<Option<Whole>, String> {
    let name = args["name"].as_str().unwrap_or_default().trim();
    let whole_name = name.starts_with("~/") || name.starts_with('/');
    if !whole_name && !given(args, "path") && !given(args, "parent") {
        return Ok(None);
    }
    if name.is_empty() && !given(args, "path") {
        return Err("give `path` (the file's whole path, like ~/site/index.html), or `parent` and `name`".into());
    }
    let Make::In { dir, label, name } = make_target(args, false, "", home)? else {
        return Err("give the file's whole path, like ~/site/index.html".into());
    };
    crate::fileops::name(&name)?;
    if let Some(bad) = label.split('/').chain(std::iter::once(name.as_str())).find(|p| matches!(*p, "." | "..")) {
        return Err(format!("`{label}/{name}` has `{bad}` in it; name the folders plainly"));
    }
    // Hidden at any level below the home (a home that itself lives under a dot-folder is the
    // machine's business, not the file's).
    let full = dir.join(&name);
    let below = full.strip_prefix(home).unwrap_or(&full);
    if below.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("a hidden file or folder is not opened by its path".into());
    }
    Ok(Some(Whole { label, name, full }))
}

/// The refusals, then that the entry is a file: the app it opens in, when all pass. `for_mind` is
/// who is asking, given (the three Mind checks are the ones `control_files_mind` holds, with `home`
/// and `installed` as they are on this machine).
pub(crate) fn check(
    whole: &Whole,
    for_mind: bool,
    home: &Path,
    installed: &[crate::apps::DesktopEntry],
    defaults: &MimeDefaults,
) -> Result<FileAction, String> {
    // The one rule `classify` is, with the person's defaults and the catalogue given.
    let action = classify_with(&whole.name, defaults, installed);
    if for_mind {
        mind::here_verdict(&whole.label, home)?;
        mind::agent_verdict_for_path(&action, installed, &format!("{}/{}", whole.label, whole.name))?;
        mind::entry_verdict(&whole.label, &whole.name, home)?;
    }
    match std::fs::metadata(&whole.full) {
        Ok(m) if m.is_file() => Ok(action),
        Ok(_) => Err(format!("`{}` in {} is not a file; files_open opens files", whole.name, whole.label)),
        Err(_) => Err(format!("nothing called `{}` in {}", whole.name, whole.label)),
    }
}

/// The answer for a file opened by its whole path. A Mind is never told which screen the person is
/// on (that is the person's, #443): `screen` is asked for, and put in, only for the person.
pub(crate) fn answered(whole: &Whole, app: &str, for_mind: bool, screen: impl FnOnce() -> String) -> Value {
    let mut answer = serde_json::json!({
        "opened": whole.name,
        "path": whole.full.display().to_string(),
        "app": app,
    });
    if !for_mind {
        answer["screen"] = serde_json::json!(screen());
    }
    answer
}

/// What a name that is not in the folder on screen is told, beside which folder that is.
pub(crate) fn not_here(name: &str, label: &str) -> String {
    format!(
        "nothing called `{name}` in {label}; to open a file in another folder, give its whole path \
         as `path` (like ~/site/index.html)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        std::fs::create_dir_all(site.join("sub")).unwrap();
        std::fs::write(site.join("index.html"), "hi").unwrap();
        std::fs::write(site.join("notes.txt"), "hi").unwrap();
        std::fs::create_dir_all(dir.path().join(".ssh")).unwrap();
        std::fs::write(dir.path().join(".ssh/id"), "k").unwrap();
        std::fs::write(dir.path().join(".hidden.txt"), "k").unwrap();
        dir
    }

    fn whole(args: Value, home: &Path) -> Result<Option<Whole>, String> {
        whole_of(&args, home)
    }

    #[test]
    fn a_bare_name_is_left_to_the_files_screen() {
        let h = home();
        assert_eq!(whole(json!({ "name": "index.html" }), h.path()), Ok(None));
        assert_eq!(whole(json!({}), h.path()), Ok(None));
    }

    #[test]
    fn each_path_form_names_the_same_file() {
        let h = home();
        let abs = format!("{}/site/index.html", h.path().display());
        let parent = format!("{}/site", h.path().display());
        for args in [
            json!({ "name": abs }),
            json!({ "path": abs }),
            json!({ "name": abs, "path": abs }),
            json!({ "parent": parent, "name": "index.html" }),
            json!({ "path": parent, "name": "index.html" }),
        ] {
            let w = whole(args.clone(), h.path()).unwrap().unwrap_or_else(|| panic!("{args}"));
            assert_eq!((w.name.as_str(), w.full.clone()), ("index.html", h.path().join("site/index.html")), "{args}");
            assert!(check(&w, false, h.path(), &[], &MimeDefaults::default()).is_ok(), "{args}");
        }
        let w = whole(json!({ "name": "~/site/index.html" }), h.path()).unwrap().unwrap();
        assert_eq!((w.label.as_str(), w.name.as_str()), ("~/site", "index.html"));
    }

    #[test]
    fn dots_hidden_names_and_mixed_forms_are_refused() {
        let h = home();
        let abs = |rest: &str| format!("{}/{rest}", h.path().display());
        for args in [
            json!({ "name": abs("site/../site/index.html") }),
            json!({ "path": abs("site/../site/index.html") }),
            json!({ "name": "~/site/./index.html" }),
            json!({ "name": "~/../index.html" }),
            json!({ "path": abs("site/..") }),
            json!({ "name": abs(".hidden.txt") }),
            json!({ "path": abs(".ssh/id") }),
            json!({ "name": "~/.ssh/id" }),
            json!({ "parent": abs(".ssh"), "name": "id" }),
            json!({ "name": "~/site/index.html", "parent": abs("site") }),
            json!({ "name": "~/site/index.html", "path": "~/site/notes.txt" }),
            json!({ "path": "relative/x.txt" }),
            json!({ "parent": abs("site") }),
        ] {
            assert!(whole(args.clone(), h.path()).is_err(), "{args}");
        }
    }

    /// The catalogue a desktop has: every app of the framework, and LibreOffice for the office types.
    fn catalogue() -> Vec<crate::apps::DesktopEntry> {
        let mut all: Vec<crate::apps::DesktopEntry> = yantrik_ipc_contracts::framework_apps::FRAMEWORK_APPS
            .iter()
            .map(|a| crate::apps::DesktopEntry {
                app_id: a.program.into(),
                exec: format!("/opt/yantrik/bin/{}", a.program),
                name: a.name.into(),
                ..Default::default()
            })
            .collect();
        all.push(crate::apps::DesktopEntry {
            app_id: "yantrik-libreoffice".into(),
            exec: "yantrik-libreoffice %U".into(),
            surface: Some("libreoffice".into()),
            mime_types: [
                "application/vnd.oasis.opendocument.text",
                "application/msword",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ]
            .map(String::from)
            .to_vec(),
            ..Default::default()
        });
        all
    }

    /// The order the checks really run in for a Mind: the folder (`here_verdict`), then the app the
    /// file opens in (`agent_verdict_for_path`), then the entry (`entry_verdict`), then that it is a
    /// file. Every kind is refused at the app, with one sentence that names the way for that file.
    #[test]
    fn a_mind_is_refused_every_kind_by_the_app_rule_with_the_way_for_that_file() {
        let h = home();
        let installed = catalogue();
        // (name, what the sentence must hold)
        let table: [(&str, &[&str]); 12] = [
            ("f.txt", &["os_act editor `open` path="]),
            ("f.xyz", &["os_act editor `open` path="]),
            ("f.png", &["os_act image-viewer `open` path="]),
            ("f.mp3", &["the person can open it from Files"]),
            ("f.mp4", &["the person can open it from Files"]),
            ("f.html", &["os_act browser `go` url="]),
            ("f.svg", &["os_act browser `go` url="]),
            ("f.pdf", &["the person can open it from Files"]),
            ("f.odt", &["the person can open it from Files"]),
            ("f.docx", &["the person can open it from Files"]),
            ("f.csv", &["os_act editor `open` path="]),
            ("f.xlsx", &["the person can open it from Files"]),
        ];
        for (name, holds) in table {
            let path = format!("{}/site/{name}", h.path().display());
            std::fs::write(h.path().join("site").join(name), "x").unwrap();
            let w = whole(json!({ "path": path }), h.path()).unwrap().unwrap();
            let err = check(&w, true, h.path(), &installed, &MimeDefaults::default()).expect_err(name);
            for want in holds {
                assert!(err.contains(want), "{name}: {err}");
            }
            assert!(err.contains(&w.label) && err.contains(name), "{name}: {err}");
            assert_eq!(err.matches(". ").count(), 0, "one sentence: {err}");
            // The person is not held to the app rule at all.
            assert!(check(&w, false, h.path(), &installed, &MimeDefaults::default()).is_ok(), "{name}");
        }
    }

    /// The folder is judged before the app: a Mind told "the person can open it from Files" or an
    /// act for a file in a folder it may not see would learn the folder is there.
    #[test]
    fn a_minds_folder_is_judged_before_the_app_and_says_nothing_of_the_file() {
        let h = home();
        let installed = catalogue();
        // (not `tempdir()`: its `.tmpXXXX` name is hidden, which `whole_of` refuses before any check)
        let outside = tempfile::Builder::new().prefix("outside").tempdir().unwrap();
        std::fs::write(outside.path().join("f.txt"), "x").unwrap();
        for dir in [outside.path().display().to_string(), "/etc".to_string(), "/home/someone-else".to_string()] {
            let w = whole(json!({ "path": format!("{dir}/f.txt") }), h.path()).unwrap().unwrap();
            let err = check(&w, true, h.path(), &installed, &MimeDefaults::default()).unwrap_err();
            assert!(err.starts_with("Files is showing a folder outside what a mind may see"), "{dir}: {err}");
            assert!(!err.contains("os_act") && !err.contains("f.txt"), "{dir}: {err}");
        }
        // A file that is not there, a link out of the home, a folder: for a Mind the app rule is
        // first and says the same sentence whether or not the file exists.
        let gone = whole(json!({ "path": format!("{}/site/gone.txt", h.path().display()) }), h.path()).unwrap().unwrap();
        let there = whole(json!({ "path": format!("{}/site/notes.txt", h.path().display()) }), h.path()).unwrap().unwrap();
        let (a, b) = (check(&gone, true, h.path(), &installed, &MimeDefaults::default()).unwrap_err(), check(&there, true, h.path(), &installed, &MimeDefaults::default()).unwrap_err());
        assert_eq!(a.replace("gone.txt", "N"), b.replace("notes.txt", "N"), "existence is not told");
        // The person: a file that is not there, and a folder, are said plainly.
        assert!(check(&gone, false, h.path(), &installed, &MimeDefaults::default()).unwrap_err().contains("gone.txt"));
        let folder = whole(json!({ "path": format!("{}/site/sub", h.path().display()) }), h.path()).unwrap().unwrap();
        assert!(check(&folder, false, h.path(), &installed, &MimeDefaults::default()).unwrap_err().contains("not a file"));
    }

    /// `here_verdict`, `agent_verdict_for_path` and `entry_verdict` are each asked for a Mind: with
    /// the caller forced to the person, the Mind's refusals are gone, so this fails.
    #[test]
    fn each_check_a_mind_is_held_to_is_asked_of_a_mind() {
        let src = include_str!("control_files_open.rs");
        let body = &src[src.find("pub(crate) fn check(").unwrap()..src.find("/// What a name that is not in the folder").unwrap()];
        let mind_part = &body[body.find("if for_mind {").unwrap()..body.find("match std::fs::metadata").unwrap()];
        for call in ["mind::here_verdict(", "mind::agent_verdict_for_path(", "mind::entry_verdict("] {
            assert!(mind_part.contains(call), "{call} is not asked of a Mind");
        }
        let (a, b, c) = (mind_part.find("here_verdict").unwrap(), mind_part.find("agent_verdict_for_path").unwrap(), mind_part.find("entry_verdict").unwrap());
        assert!(a < b && b < c, "the order is folder, app, entry");
        assert!(!mind_part.contains("agent_verdict(&"), "the whole-path check never uses the looser sentence");
    }

    #[test]
    fn a_link_out_of_the_home_and_a_link_through_a_folder_are_refused_for_a_mind() {
        // Reached only by `entry_verdict`, which the app rule precedes for a Mind; held by itself.
        let h = home();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "s").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), h.path().join("site/link.txt")).unwrap();
        assert!(mind::entry_verdict("~/site", "link.txt", h.path()).is_err(), "a link out of the home");
        std::os::unix::fs::symlink(outside.path(), h.path().join("site/out")).unwrap();
        assert!(mind::entry_verdict("~/site/out", "secret.txt", h.path()).is_err(), "a folder that is a link out");
        assert!(mind::here_verdict("~/site/out", h.path()).is_err());
        // The folder rule alone refuses these (the app rule precedes it in `check`, so `check` does
        // not show it): another account's home, and places outside the home.
        for outside in ["/etc", "/home/someone-else", "/tmp"] {
            assert!(mind::here_verdict(outside, h.path()).is_err(), "{outside}");
        }
        let site = format!("{}/site", h.path().display());
        assert!(mind::here_verdict(&site, h.path()).and_then(|()| mind::entry_verdict(&site, "index.html", h.path())).is_ok());
    }

    #[test]
    fn a_minds_answer_never_says_which_screen_the_person_is_on() {
        let h = home();
        let w = whole(json!({ "path": format!("{}/site/index.html", h.path().display()) }), h.path()).unwrap().unwrap();
        let mut asked = false;
        let mind = answered(&w, "browser", true, || {
            asked = true;
            "files".into()
        });
        assert!(!asked, "the screen is not even read for a Mind");
        assert!(mind.get("screen").is_none(), "{mind}");
        assert!(!mind.to_string().contains("files"), "{mind}");
        assert_eq!((mind["opened"].clone(), mind["app"].clone()), (json!("index.html"), json!("browser")));
        let person = answered(&w, "browser", false, || "files".into());
        assert_eq!(person["screen"], "files");
        // The handler asks who is calling the one way every other check does, and gives that answer
        // to the check and to the answer (not `Requester::Mind(_)` by hand, not forced).
        let src = include_str!("control_files.rs");
        let at = src.find("let whole = files_open::whole_of(").unwrap();
        let handler = &src[at..src[at..].find("answer_later(wait)").unwrap() + at];
        assert!(handler.contains("let for_mind = mind::a_mind_is_calling();"), "who is calling");
        assert!(handler.contains("files_open::check(&whole, for_mind, &home,"), "the caller is given to the check");
        assert!(handler.contains("files_open::answered(&whole, &app, for_mind,"), "and to the answer");
        assert!(!handler.contains("\"screen\": crate::control::screen_name(ui.get_current_screen()) });\n                    (answer, app)\n                } else"), "no screen in the whole-path answer");
        assert!(!handler.contains("for_mind = false") && !handler.contains("check(&whole, false"), "never forced");
    }

    #[test]
    fn the_refusal_for_another_folder_says_which_and_that_a_whole_path_works() {
        let said = not_here("x.txt", "~/Documents");
        assert!(said.starts_with("nothing called `x.txt` in ~/Documents"), "{said}");
        assert!(said.contains("whole path") && said.contains("~/site/index.html"), "{said}");
    }

    /// No screen is read or moved by anything that decides a whole path.
    #[test]
    fn a_whole_path_never_reaches_the_screen() {
        let src = include_str!("control_files_open.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        for token in ["get_current_screen", "set_current_screen", "ensure_files_screen", "invoke_", "get_file_browser", "ui."] {
            assert!(!src.contains(token), "control_files_open must not touch the screen: `{token}`");
        }
    }
}
