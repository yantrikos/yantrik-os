//! Where a mind may take the Files screen, and what it may do with the folder it finds there.
//!
//! The Files screen runs as the person and shows whatever folder it was left in. A mind reading
//! it back through `describe shell`, or acting on it through `files_*`, sees and changes what the
//! file tools themselves would never reach: /etc, another account's home, ~/.ssh (#443). So a
//! mind may open only folders in the person's home outside its protected places, the same rule
//! as `files_stat` (yantrik_ipc_contracts::home_paths), links followed to where they really lead;
//! and every other action first checks the folder on screen, because the person may have left
//! Files anywhere. The person, clicking or typing `yos` in their own terminal, goes wherever they
//! can see.

use std::path::Path;

use yantrik_ipc_contracts::home_paths;

use crate::mind_view::{requester_now, Requester};

/// What `describe shell` says in place of a folder a mind may not see.
pub const HIDDEN: &str = "the folder is outside what a mind may see";

pub fn a_mind_is_calling() -> bool {
    requester_now() != Requester::Person
}

fn home() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

/// Refuse a mind taking Files to `path`, a folder given as the Files screen spells it.
pub fn may_open(path: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    open_verdict(path, &home())
}

/// Refuse a mind acting on the folder Files is showing, `label` as the screen shows it (`~`,
/// `~/Documents`, `/etc`, or `Trash`, which is no folder and lists names from anywhere).
pub fn here(label: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    here_verdict(label, &home())
}

/// Refuse a mind opening the entry `name` in the folder Files is showing: the folder must be one
/// it may see, and the entry itself there and not protected, links followed - a link in a
/// home folder to /etc/shadow is an entry in the home.
pub fn may_open_entry(label: &str, name: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    entry_verdict(label, name, &home())
}

/// Refuse a mind opening a file in the app the one rule picked (`action`) unless it is one of
/// Yantrik's own apps (#942, #953). Decided by the handler the file resolves to, and refused when
/// the handler cannot be found.
pub fn may_open_in_default_app(
    action: &crate::mime_dispatch::FileAction,
    installed: &[crate::apps::DesktopEntry],
) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    agent_verdict(action, installed)
}

/// The handler the one MIME rule picked, as the rule that refuses a mind names it.
pub(crate) fn handler_of(action: &crate::mime_dispatch::FileAction) -> yantrik_shell_core::agent_open::Handler<'_> {
    use crate::mime_dispatch::FileAction;
    use yantrik_shell_core::agent_open::Handler;
    match action {
        FileAction::ImageViewer => Handler::ImageViewer,
        FileAction::TextEditor => Handler::TextEditor,
        FileAction::MediaPlayer => Handler::MediaPlayer,
        FileAction::Browser => Handler::Browser,
        FileAction::DesktopApp(id) => Handler::Desktop(id),
    }
}

/// [`may_open_in_default_app`] for a caller who is not the person.
pub fn agent_verdict(
    action: &crate::mime_dispatch::FileAction,
    installed: &[crate::apps::DesktopEntry],
) -> Result<(), String> {
    yantrik_shell_core::agent_open::may_open_file(handler_of(action), installed)
}

/// [`agent_verdict`] for a file named by its whole path (`files_open`): the same verdict, never
/// looser, and the refusal is the one sentence that names the act of the mind's own that opens
/// this file, or says the person can open it from Files. `shown` is the path as the caller spelled it.
pub fn agent_verdict_for_path(
    action: &crate::mime_dispatch::FileAction,
    installed: &[crate::apps::DesktopEntry],
    shown: &str,
) -> Result<(), String> {
    agent_verdict(action, installed)
        .map_err(|_| yantrik_shell_core::agent_open::refusal_for_path(handler_of(action), installed, shown))
}

/// Refuse a mind launching the app `name` unless it is one of Yantrik's own.
pub fn may_launch(name: &str, installed: &[crate::apps::DesktopEntry]) -> Result<(), String> {
    launch_verdict(a_mind_is_calling(), name, installed)
}

/// [`may_launch`] with the caller given, so a test can be a Mind.
pub(crate) fn launch_verdict(mind_calling: bool, name: &str, installed: &[crate::apps::DesktopEntry]) -> Result<(), String> {
    if !mind_calling {
        return Ok(());
    }
    yantrik_shell_core::agent_open::may_launch(name, installed)
}

/// Refuse a mind making `name` in the folder Files is showing - a new folder, a new file, or a
/// rename's new name - where it would be a protected place. Each step of "make a folder x in
/// ~/.local/share, save a .desktop into it, rename x to applications" was allowed on its own.
pub fn may_make(label: &str, name: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    make_verdict(label, name, &home())
}

/// Refuse a mind acting on these entries of the folder on screen - renaming, trashing,
/// selecting, copying or cutting them - unless each is one it may open: `files_rename .ssh keys`
/// would otherwise take the keys out from under their protection.
pub fn may_touch(label: &str, names: &[String]) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    let home = home();
    names.iter().try_for_each(|name| entry_verdict(label, name, &home))
}

/// Refuse a mind pasting the person's clipboard into the folder on screen unless every source
/// may be read and everything it would create may be made (control_files_paste.rs).
pub fn may_paste(label: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    paste_now_verdict(crate::wire::files::clipboard_now(), label, &home())
}

/// Refuse a mind moving `src` out of place when it is one of the folders the shell keeps, or
/// holds one (#1083).
///
/// The name is the trap: `~/Desktop` is what the shell calls that folder only when
/// `~/.config/user-dirs.dirs` leaves it alone, so this asks [`crate::filebrowser::standard_dirs`]
/// which folders this home really has (on a German desktop `~/Schreibtisch`) and compares
/// canonical paths, links followed; a link to the desktop is the desktop, and moving a folder
/// that merely *holds* one moves what is under it, which is how `~/Desk` takes the shell's
/// `~/Desk/current` away without the mind ever naming it. A source that is not there moves
/// nothing, and the action refuses it for that reason anyway.
pub fn shift_verdict(src: &Path, home: &Path) -> Result<(), String> {
    let Ok(real) = src.canonicalize() else { return Ok(()) };
    for dir in crate::filebrowser::standard_dirs(home) {
        let Ok(known) = dir.canonicalize() else { continue };
        // "holds" is the shell's folder lying *inside* the source: a move takes what is under it
        // along, so the parent of the desktop is as much the person's desktop as the desktop.
        let how = if known == real {
            "is"
        } else if known.starts_with(&real) {
            "holds"
        } else {
            continue;
        };
        return Err(format!(
            "{} {how} {} - a folder the shell keeps; a mind does not move it",
            src.display(),
            known.display()
        ));
    }
    Ok(())
}

/// [`may_paste`] with the clipboard as read and `home` given. A clipboard that could not be read
/// refuses: "nothing to check" is not what an unreadable one means.
pub fn paste_now_verdict(
    clipboard: Result<Option<(Vec<std::path::PathBuf>, bool)>, String>,
    label: &str,
    home: &Path,
) -> Result<(), String> {
    match clipboard? {
        Some((sources, cut)) => crate::control_files_paste::paste_verdict(&sources, label, cut, home),
        None => Ok(()),
    }
}

/// Refuse a mind renaming the entry `name` to `new`: the entry must be one it may open, the new
/// name one it may make, the entry itself not a folder the shell keeps, and - for a folder -
/// everything below it must be able to land under the new name. `cfg` holding
/// `autostart/evil.desktop`, renamed `.config`, would otherwise create ~/.config/autostart with
/// only the top name checked; renaming `~/Desktop`, or the localised folder the shell calls the
/// desktop, would otherwise rename it out from under the Bench (#1083).
pub fn may_rename(label: &str, name: &str, new: &str) -> Result<(), String> {
    if !a_mind_is_calling() {
        return Ok(());
    }
    rename_verdict(label, name, new, &home())
}

/// [`may_rename`] with `home` given.
pub fn rename_verdict(label: &str, name: &str, new: &str, home: &Path) -> Result<(), String> {
    entry_verdict(label, name, home)?;
    make_verdict(label, new, home)?;
    let src = home_paths::expand(label, home).ok_or_else(|| format!("{label} is not a folder"))?;
    shift_verdict(&src.join(name), home)?;
    let real = src.canonicalize().map_err(|e| format!("the folder on screen cannot be read: {e}"))?;
    home_paths::may_land(&src.join(name), &real.join(new), home)
}

/// Undoing a trash puts things back where they were deleted from, which may be anywhere the
/// person deleted from; which items it restores is decided by the last trash, not by the caller.
pub fn may_undo_trash() -> Result<(), String> {
    if a_mind_is_calling() {
        return Err("undoing a trash restores the person's files wherever they were; a mind does not".to_string());
    }
    Ok(())
}

/// [`may_make`] with `home` given.
pub fn make_verdict(label: &str, name: &str, home: &Path) -> Result<(), String> {
    here_verdict(label, home)?;
    if name.contains('/') || name == ".." || name == "." {
        return Err(format!("`{name}` is not a name for something in this folder"));
    }
    home_paths::may_create(&into(label, name), home)
}

/// Trash lists what was deleted from anywhere, under the names it had, so it is no folder a
/// mind looks into; `describe shell` hides it too.
pub fn may_show_trash() -> Result<(), String> {
    if a_mind_is_calling() {
        return Err("Trash holds what was deleted from anywhere; a mind does not open it".to_string());
    }
    Ok(())
}

/// Whether what Files shows is hidden from this caller, and why.
///
/// Runs on the UI thread, inside `describe shell`: a describe answers from the live view-model
/// and cannot be handed off the thread the way an action's `answer_later` can. The cost is
/// `requester_now` (a short /proc walk when nothing cheaper decides) and, for a mind, a `stat`
/// of the folder on screen, which was just listed and so is in the kernel's cache.
pub fn hidden_here(label: &str) -> Option<&'static str> {
    (a_mind_is_calling() && here_verdict(label, &home()).is_err()).then_some(HIDDEN)
}

/// The Files part of `describe shell` with everything about the folder taken out: its name, its
/// entries and recent row, the selection, the preview, and the notice and operation lines, which
/// name the files they are about. Said to be hidden, so an empty listing is not read as empty.
pub fn hide_folder(mut files: serde_json::Value, why: &str) -> serde_json::Value {
    use serde_json::{json, Value};
    let Some(map) = files.as_object_mut() else { return files };
    for (key, blank) in [
        ("path", Value::Null),
        ("entries", json!([])),
        ("recent", json!([])),
        ("shown", json!(0)),
        ("total", json!(0)),
        ("selected", Value::Null),
        ("selection_count", json!(0)),
        ("preview_name", json!("")),
        ("notice", json!("")),
        ("operation", json!("")),
    ] {
        map.insert(key.to_string(), blank);
    }
    map.insert("hidden".to_string(), json!(why));
    files
}

/// The Files part of `describe shell` as this caller may have it: whole for the person; for a
/// mind, nothing of a folder it may not see ([`hide_folder`]) and, in one it may, nothing named
/// as a protected file ([`hide_protected`]). One `requester_now` for both.
pub fn for_caller(files: serde_json::Value, label: &str) -> serde_json::Value {
    if !a_mind_is_calling() {
        return files;
    }
    let home = home();
    if here_verdict(label, &home).is_err() {
        return hide_folder(files, HIDDEN);
    }
    hide_protected(files, label, &home)
}

/// `files`, the Files part of `describe shell` for a mind, in the folder `label` it may see,
/// without what names a protected file: the entries and the recent row, the selection and the
/// preview, and the notice lines when any entry was left out. A name says where a secret is kept (#1247, review N3). `hidden` counts the entries
/// left out, never which. A folder that cannot be placed under `home` is hidden whole.
pub fn hide_protected(mut files: serde_json::Value, label: &str, home: &Path) -> serde_json::Value {
    use serde_json::{json, Value};
    let Some(folder) = home_paths::expand(label, home) else { return hide_folder(files, HIDDEN) };
    let protected = |name: &str| home_paths::is_protected(&folder.join(name));
    let named = |row: &Value| row["name"].as_str().is_some_and(&protected);
    let Some(map) = files.as_object_mut() else { return files };
    let mut hidden = 0;
    let mut shown = None;
    for key in ["entries", "recent"] {
        if let Some(rows) = map.get_mut(key).and_then(Value::as_array_mut) {
            let before = rows.len();
            rows.retain(|row| !named(row));
            if key == "entries" {
                hidden = before - rows.len();
                shown = Some(rows.len());
            }
        }
    }
    if let Some(shown) = shown {
        map.insert("shown".to_string(), json!(shown));
    }
    if map.get("selected").and_then(Value::as_str).is_some_and(&protected) {
        map.insert("selected".to_string(), Value::Null);
    }
    if map.get("preview_name").and_then(Value::as_str).is_some_and(&protected) {
        map.insert("preview_name".to_string(), json!(""));
    }
    if hidden > 0 {
        map.insert("hidden".to_string(), json!(hidden));
        // The notice and the operation line quote the names they are about.
        map.insert("notice".to_string(), json!(""));
        map.insert("operation".to_string(), json!(""));
    }
    // And one that names a secret is blanked whatever the listing: a copy into this folder shows
    // its file before the folder has it, and a failed copy leaves the path (review R6-L4).
    for key in ["notice", "operation"] {
        if map.get(key).and_then(Value::as_str).is_some_and(|text| crate::control_window_titles::hides(text, true)) {
            map.insert(key.to_string(), json!(""));
        }
    }
    files
}

/// The folder `files_up` loads from `label`: the same function the callback uses, so the path
/// checked is the path loaded. (`Path::new("~").parent()` is "", not the folder above the home.)
pub fn up_from(label: &str) -> String {
    crate::filebrowser::parent_path(label)
}

/// The folder `files_enter` loads for `name` in `label`, as the callback computes it.
pub fn into(label: &str, name: &str) -> String {
    crate::filebrowser::child_path(label, name)
}

/// Whether a mind may open `path` in Files, with `home` as the person's home.
pub fn open_verdict(path: &str, home: &Path) -> Result<(), String> {
    let answer = home_paths::stat(path, home);
    // The one decision, shared with the walk of `files_find` (`yantrik-file-find`).
    if home_paths::is_listable_folder(&answer) {
        return Ok(());
    }
    match (&answer["exists"], answer["kind"].as_str()) {
        (serde_json::Value::Bool(true), _) => Err(format!("{path} is not a folder")),
        (serde_json::Value::Bool(false), _) => Err(no_folder_at(path, home)),
        _ => Err(format!(
            "{}a mind's Files stays in the person's home, outside its protected places; {path} is {}",
            way_to_captures(path, home),
            answer["reason"].as_str().unwrap_or("not one it may open")
        )),
    }
}

/// The way past a refusal in the person's screenshots or recordings, which are protected because
/// each is a picture of their desktop (security review of #828, finding 1): `open_capture`, graded
/// as reading the screen. Said first, as every refusal here ends with its reason; empty for any
/// other place.
fn way_to_captures(path: &str, home: &Path) -> &'static str {
    use crate::capture::names::Kind;
    let Some(full) = home_paths::expand(path, home) else { return "" };
    let lowered = |p: &Path| p.to_string_lossy().to_lowercase();
    let under = [Kind::Screenshot, Kind::Recording].into_iter().any(|kind| {
        let dir = lowered(&kind.dir(home));
        let full = lowered(&full);
        full == dir || full.starts_with(&format!("{dir}/"))
    });
    if under {
        "the person's screenshots and recordings open for a mind only through the shell's \
         open_capture, which asks them every time; "
    } else {
        ""
    }
}

/// "There is no folder at X", with the call that makes it. On VM 520 a mind told only that the folder
/// was missing went back to the parent, again and again, and never made it.
pub fn no_folder_at(path: &str, home: &Path) -> String {
    let full = crate::filebrowser::expand_home(path);
    let named = match full.strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.to_string(),
    };
    format!(
        "there is no folder at {path}; to make it, call files_new_folder with name \"{named}\" \
         (missing parent folders are made too)"
    )
}

/// [`here`] with `home` given. The refusal does not name the folder: which folder the person
/// has open is itself something the mind is not shown.
pub fn here_verdict(label: &str, home: &Path) -> Result<(), String> {
    open_verdict(label, home).map_err(|_| {
        "Files is showing a folder outside what a mind may see; `files_go` to a folder in the \
         person's home first"
            .to_string()
    })
}

/// [`may_open_entry`] with `home` given.
pub fn entry_verdict(label: &str, name: &str, home: &Path) -> Result<(), String> {
    here_verdict(label, home)?;
    let path = into(label, name);
    // A name that spells a dot as `%2e` or hides a character is graded as what it looks like, not as what it opens.
    if let Some(why) = yantrik_shell_core::show_file::odd_name(&path) {
        return Err(format!("{path} is not a name a mind may open: {why}"));
    }
    let answer = home_paths::stat(&path, home);
    match &answer["exists"] {
        serde_json::Value::Bool(true) => Ok(()),
        serde_json::Value::Bool(false) => Err(format!("nothing is at {path}")),
        _ => Err(format!(
            "{}a mind opens only what is in the person's home, outside its protected places; {path} is {}",
            way_to_captures(&path, home),
            answer["reason"].as_str().unwrap_or("not one it may open")
        )),
    }
}

#[cfg(test)]
#[path = "control_files_mind_tests.rs"]
mod tests;
