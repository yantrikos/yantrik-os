//! `files_open` with a whole path (#1907): `~/site/index.html`, `/home/<user>/site/index.html`, or
//! `path`, or `parent` with `name`, in place of a bare `name` in the folder on the Files screen.
//!
//! The path is split by the one splitter `files_new_file` uses (`control_files_cursor::make_target`
//! and `split_whole`) and then judged by the checks `files_open` has always made for a Mind, in
//! their order and unchanged: the folder (`here`), the app the file would open in
//! (`may_open_in_default_app`), the entry itself with links followed (`may_open_entry`). Nothing
//! here reads or moves the person's Files screen: a whole path needs none. What it adds is only
//! stricter: no `.` or `..` and no hidden name at any level, and the entry must be a file.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::control_files_cursor::{make_target, Make};
use crate::control_files_mind as mind;
use crate::mime_dispatch::{classify, FileAction};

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
) -> Result<FileAction, String> {
    let action = classify(&whole.name);
    if for_mind {
        mind::here_verdict(&whole.label, home)?;
        mind::agent_verdict(&action, installed)?;
        mind::entry_verdict(&whole.label, &whole.name, home)?;
    }
    match std::fs::metadata(&whole.full) {
        Ok(m) if m.is_file() => Ok(action),
        Ok(_) => Err(format!("`{}` in {} is not a file; files_open opens files", whole.name, whole.label)),
        Err(_) => Err(format!("nothing called `{}` in {}", whole.name, whole.label)),
    }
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
            assert!(check(&w, false, h.path(), &[]).is_ok(), "{args}");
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

    #[test]
    fn a_mind_is_held_to_the_checks_it_always_was() {
        let h = home();
        let get = |p: &str| whole(json!({ "path": p }), h.path()).unwrap().unwrap();
        // Another account's home, and a place outside the home: never opened for a Mind.
        for outside in ["/etc/hostname", "/home/someone-else/x.txt", "/tmp/x.txt"] {
            assert!(check(&get(outside), true, h.path(), &[]).is_err(), "{outside}");
        }
        // A file that is not there, a folder, and a link out of the home.
        let missing = get(&format!("{}/site/gone.html", h.path().display()));
        // For a Mind with no installed handler the app check refuses first (that is today's order);
        // the missing file is told to whoever gets that far.
        assert!(check(&missing, true, h.path(), &[]).is_err());
        assert!(check(&missing, false, h.path(), &[]).unwrap_err().contains("gone.html"));
        let folder = get(&format!("{}/site/sub", h.path().display()));
        assert!(check(&folder, false, h.path(), &[]).unwrap_err().contains("not a file"));
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "s").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), h.path().join("site/link.txt")).unwrap();
        let link = get(&format!("{}/site/link.txt", h.path().display()));
        assert!(check(&link, true, h.path(), &[]).is_err(), "a link out of the home");
        std::os::unix::fs::symlink(outside.path(), h.path().join("site/out")).unwrap();
        let through = get(&format!("{}/site/out/secret.txt", h.path().display()));
        assert!(check(&through, true, h.path(), &[]).is_err(), "a folder that is a link out");
        // With no installed handler `check` refuses a Mind at the app step first, so the folder and
        // entry rules are asked of themselves: they alone must refuse these.
        for outside in ["/etc/hostname", "/home/someone-else/x.txt", "/tmp/x.txt"] {
            let w = get(outside);
            assert!(mind::here_verdict(&w.label, h.path()).is_err(), "{outside}");
        }
        for w in [&link, &through] {
            assert!(
                mind::here_verdict(&w.label, h.path()).and_then(|()| mind::entry_verdict(&w.label, &w.name, h.path())).is_err(),
                "{}",
                w.full.display()
            );
        }
        let fine = get(&format!("{}/site/index.html", h.path().display()));
        assert!(mind::here_verdict(&fine.label, h.path()).and_then(|()| mind::entry_verdict(&fine.label, &fine.name, h.path())).is_ok());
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
