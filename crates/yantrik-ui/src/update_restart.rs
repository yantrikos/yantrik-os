//! An update that is installed but has not restarted the desktop (#1676).
//!
//! Restarting the session closes every window in it, so `yantrik-update apply` does not do that
//! while the person has windows open: it leaves a root-owned file, `restart-waiting`, naming the
//! build and the windows. This module reads it and asks the person, once, in a notification:
//! **Restart now** / **Later**. Nothing here runs on a timer: the file is read when an apply this
//! shell started finishes, and once after unlock.
//!
//! The restart is the person's press on the desktop's own notice. The buttons are touch areas, which
//! the accessibility default action cannot press; [`press`] is reached only from the notification
//! callbacks, and only for a notice the desktop itself filed ([`allowed`]); no control-surface action
//! calls it (a test below holds that to the source). A process that runs as the person can still
//! run `sudo -n yantrik-update apply --restart-now`, which restarts only a restart that is waiting;
//! that is the power such a process has anyway (it can end the session).

use std::path::Path;
use std::sync::OnceLock;
use std::time::SystemTime;

use yantrik_app_runtime::notify::{self, Level, Notification};

/// The file `yantrik-update` writes, in the updater's own state directory, which is root's.
const WAITING: &str = "/opt/yantrik/update-state/restart-waiting";
const MAX_BYTES: u64 = 4096;

pub const RESTART: &str = "update:restart";
pub const LATER: &str = "update:later";
const RESTART_ANYWAY: &str = "update:restart-anyway";

/// Whether a notification button is one of this module's.
pub fn handles(action_id: &str) -> bool {
    matches!(action_id, RESTART | LATER | RESTART_ANYWAY)
}

/// Whether a press is carried out: one of these buttons, on a notice the desktop filed itself. Any
/// session client can post a notification with a button of any id and any label, and the
/// notifications service files it under the desktop's name; only `from_desktop` says the shell made
/// it. A press that fails this is dropped, and never forwarded to the sender.
pub fn allowed(action_id: &str, from_desktop: bool) -> bool {
    from_desktop && handles(action_id)
}

static STARTED: OnceLock<SystemTime> = OnceLock::new();

/// Remember when this shell started. A waiting file older than that was written for a build this
/// shell already is: the person chose Later, logged out, and the new build is what they are on.
pub fn note_start() {
    let _ = STARTED.set(SystemTime::now());
}

/// One window the updater saw: the app's id and the title it shows.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Window {
    pub app: String,
    pub title: String,
}

/// What the file says.
#[derive(Debug, PartialEq, Eq)]
pub struct Waiting {
    pub build: String,
    /// False when the updater could not count the open windows (the screen was locked, the shell
    /// did not answer): the notice then says so, and the restart still waits for the person.
    pub counted: bool,
    pub windows: Vec<Window>,
}

fn plain(text: &str, cap: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(cap).collect::<String>().trim().to_string()
}

pub fn parse(text: &str) -> Option<Waiting> {
    let mut build = None;
    let mut counted = true;
    let mut windows = Vec::new();
    for line in text.lines() {
        if let Some(b) = line.strip_prefix("build=") {
            let b = b.trim();
            if !b.is_empty() && b.len() <= 64 && b.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
                build = Some(b.to_string());
            }
        } else if line.trim() == "counted=no" {
            counted = false;
        } else if let Some(w) = line.strip_prefix("window=") {
            // `app|title`: somebody's text, so one plain capped line each, and a few of them.
            let (app, title) = w.split_once('|').unwrap_or(("", w));
            let (app, title) = (plain(app, 40).to_lowercase(), plain(title, 60));
            if (!app.is_empty() || !title.is_empty()) && windows.len() < 12 {
                let title = if title.is_empty() { app.clone() } else { title };
                windows.push(Window { app, title });
            }
        }
    }
    Some(Waiting { build: build?, counted, windows })
}

/// "Terminal (2 windows), Notes": the same title once, with how many.
pub fn names(windows: &[Window]) -> String {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for w in windows {
        match seen.iter_mut().find(|(t, _)| *t == w.title.as_str()) {
            Some((_, n)) => *n += 1,
            None => seen.push((w.title.as_str(), 1)),
        }
    }
    seen.iter()
        .map(|(t, n)| if *n > 1 { format!("{t} ({n} windows)") } else { (*t).to_string() })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The sentence the notice carries.
pub fn sentence(w: &Waiting, private: bool) -> String {
    // In Private mode `describe` withholds the windows, so every apply waits: said, so it is not a mystery.
    if !w.counted && private {
        return "Yantrik OS is updated. Private mode is on, so the update waits until you restart it yourself.".to_string();
    }
    if !w.counted {
        return "Yantrik OS is updated. Restarting the desktop may close windows you have open; they could not be counted just now.".to_string();
    }
    if w.windows.is_empty() {
        return "Yantrik OS is updated. Restarting the desktop starts the new build.".to_string();
    }
    format!("Yantrik OS is updated. Restarting the desktop closes your open windows: {}.", names(&w.windows))
}

/// Whether the restart ends something that cannot be kept. The Terminal cannot keep its shells, so
/// it always counts; Notes and the editor save as they go. Matched on the APP, not the title: a
/// terminal's title is its working directory or whatever runs in it. A window count that is unknown
/// is asked about too.
pub fn holds_unsaved_work(w: &Waiting) -> bool {
    !w.counted
        || w.windows.iter().any(|x| {
            let (a, t) = (x.app.as_str(), x.title.to_lowercase());
            a.contains("terminal") || a == "term" || a.contains("konsole") || a.contains("xterm") || a.contains("shell") || t.contains("terminal")
        })
}

/// The file, when it is root's own plain file and was written after this shell started.
fn read_waiting(path: &Path, started: Option<SystemTime>) -> Option<Waiting> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BYTES {
        return None;
    }
    // Only root's file counts: anything else is somebody asking the desktop to say something.
    if meta.uid() != 0 && !cfg!(test) {
        return None;
    }
    if let (Some(started), Ok(written)) = (started, meta.modified()) {
        if written < started {
            return None;
        }
    }
    parse(&std::fs::read_to_string(path).ok()?)
}

fn waiting_now() -> Option<Waiting> {
    read_waiting(Path::new(WAITING), STARTED.get().copied())
}

/// Ask the person, if a restart is waiting. Called when an apply this shell started has ended,
/// and once after unlock; never on a timer.
pub fn ask_if_waiting() {
    let Some(w) = waiting_now() else { return };
    notify::send(
        Notification::new("Yantrik", "Yantrik OS is updated")
            .body(format!(
                "{} Later restarts nothing: the new build runs from your next login, and is checked then.",
                sentence(&w, crate::private_mode::is_on()).trim_start_matches("Yantrik OS is updated. ")
            ))
            .action(RESTART, "Restart now")
            .action(LATER, "Later")
            .urgency(Level::Normal),
    );
    tracing::info!(version = %w.build, windows = w.windows.len(), counted_count = w.counted, "told the person a restart is waiting");
}

/// One of the buttons, pressed. UI thread, from `wire::notifications::invoke_action` only, after
/// [`allowed`]. Both restart buttons read the file again: with no restart waiting (an old notice,
/// a forged one) they do nothing.
pub fn press(action_id: &str) {
    match action_id {
        RESTART | RESTART_ANYWAY => {
            let Some(w) = waiting_now() else {
                tracing::info!(action_id, "no restart is waiting; the press did nothing");
                return;
            };
            if action_id == RESTART && holds_unsaved_work(&w) {
                // One more line, since something here cannot be kept.
                notify::send(
                    Notification::new("Yantrik", "Restart and end what cannot be kept?")
                        .body("The Terminal cannot keep its running shells; they end when the desktop restarts.")
                        .action(RESTART_ANYWAY, "Restart anyway")
                        .action(LATER, "Not now")
                        .urgency(Level::Normal),
                );
            } else {
                restart();
            }
        }
        _ => tracing::info!("the restart was left for later; the new build runs from the next login"),
    }
}

fn restart() {
    match crate::control_update::spawn_restart() {
        Ok(()) => tracing::info!("the person asked for the restart; the updater restarts the desktop"),
        Err(e) => tracing::warn!(error = %e, "could not start the restart"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(app: &str, title: &str) -> Window {
        Window { app: app.into(), title: title.into() }
    }
    fn waiting(windows: Vec<Window>) -> Waiting {
        Waiting { build: "abc".into(), counted: true, windows }
    }

    #[test]
    fn the_sentence_names_the_open_windows_once_each() {
        let w = waiting(vec![win("terminal", "Terminal"), win("notes", "Notes"), win("terminal", "Terminal")]);
        assert_eq!(
            sentence(&w, false),
            "Yantrik OS is updated. Restarting the desktop closes your open windows: Terminal (2 windows), Notes."
        );
        assert!(sentence(&waiting(vec![]), false).contains("starts the new build"));
        assert!(!sentence(&waiting(vec![]), true).contains("Private"), "private only matters when the windows were not counted");
    }

    #[test]
    fn windows_that_could_not_be_counted_are_said_so() {
        let w = parse("build=abc\ncounted=no\n").unwrap();
        assert!(!w.counted);
        assert!(sentence(&w, false).contains("could not be counted"));
        assert!(sentence(&w, true).contains("Private mode is on, so the update waits until you restart it yourself"));
        assert!(holds_unsaved_work(&w), "an unknown count is asked about");
    }

    #[test]
    fn the_file_is_read_as_text_and_capped() {
        let w = parse("build=bffacd6e\nwindow=terminal|~/src\nwindow=notes|No\u{7}tes\nwindow=\n").unwrap();
        assert_eq!(w, Waiting { build: "bffacd6e".into(), counted: true, windows: vec![win("terminal", "~/src"), win("notes", "Notes")] });
        assert_eq!(parse("window=Terminal\n"), None, "no build, no notice");
        assert_eq!(parse("build=a b\n"), None, "a build is one word");
        let many: String = (0..40).map(|i| format!("window=a|W{i}\n")).collect();
        assert_eq!(parse(&format!("build=x\n{many}")).unwrap().windows.len(), 12);
    }

    /// A Terminal titled with its directory is still a Terminal: the check is on the app.
    #[test]
    fn a_terminal_is_unsaved_work_whatever_its_title_and_notes_is_not() {
        assert!(holds_unsaved_work(&waiting(vec![win("notes", "Notes"), win("terminal", "~/src")])));
        assert!(holds_unsaved_work(&waiting(vec![win("terminal", "vim foo")])));
        assert!(!holds_unsaved_work(&waiting(vec![win("notes", "Notes"), win("files", "Files")])));
    }

    #[test]
    fn a_file_from_before_this_shell_started_is_not_waiting() {
        let dir = std::env::temp_dir().join(format!("yantrik-restart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("restart-waiting");
        std::fs::write(&f, "build=abc\nwindow=notes|Notes\n").unwrap();
        let before = SystemTime::now() - std::time::Duration::from_secs(60);
        let after = SystemTime::now() + std::time::Duration::from_secs(60);
        assert!(read_waiting(&f, Some(before)).is_some());
        assert!(read_waiting(&f, Some(after)).is_none(), "the person already runs the new build");
        std::fs::remove_file(&f).unwrap();
        assert!(read_waiting(&f, None).is_none(), "nothing waiting");
        let real = dir.join("real");
        std::fs::write(&real, "build=abc\n").unwrap();
        std::os::unix::fs::symlink(&real, &f).unwrap();
        assert!(read_waiting(&f, None).is_none(), "a link is not the updater's file, even to a file that parses");
    }

    /// Any session client can post a notification with a button called `update:restart`; only the
    /// desktop's own notice may restart anything, and a press from anyone else is dropped.
    #[test]
    fn only_the_desktops_own_notice_can_restart() {
        for id in [RESTART, RESTART_ANYWAY, LATER] {
            assert!(allowed(id, true), "{id}");
            assert!(!allowed(id, false), "{id} from a notice somebody else filed");
        }
        assert!(!allowed("open", true), "another button is not this module's");
        let notifications = include_str!("wire/notifications.rs");
        let at = notifications.find("update_restart::allowed(action_id, from_desktop)").expect("invoke_action checks who filed it");
        let after = &notifications[at..];
        let branch = &after[..after.find("capture::notice::handles").unwrap()];
        assert!(!branch.contains("forward_to_app"), "a refused press is never forwarded to its sender");
    }

    /// The restart is the person's press. Only the notification callbacks reach `press`; no
    /// control-surface file (what a mind can call) names this module or its starter, and the
    /// buttons are touch areas, which the accessibility default action cannot press.
    #[test]
    fn the_restart_is_pointer_only() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(&src).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with("control") && name.ends_with(".rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                // control_update.rs defines the starter and the apply that asks about it; what a
                // caller can reach there is its actions, from the first `Action::new` on.
                let text = if name == "control_update.rs" {
                    let code = text.split("#[cfg(test)]").next().unwrap();
                    code[code.find("Action::new(").expect("the update actions")..].to_string()
                } else {
                    text
                };
                assert!(!text.contains("update_restart"), "{name} reaches the restart");
                assert!(!text.contains("spawn_restart"), "{name} reaches the restart");
            }
        }
        let own = include_str!("update_restart.rs");
        let own = &own[..own.find("#[cfg(test)]").unwrap()];
        assert_eq!(own.matches("spawn_restart()").count(), 1, "the one place that starts the restart");
        let toast = include_str!("../../yantrik-ui-kit/slint/toast_banner.slint");
        assert!(toast.contains("action-ta := TouchArea") && !toast.contains("accessible-action-default"));
    }
}
