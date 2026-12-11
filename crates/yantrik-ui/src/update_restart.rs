//! An update that is installed but has not restarted the desktop (#1676).
//!
//! Restarting the session closes every window in it, so `yantrik-update apply` does not do that
//! while the person has windows open: it leaves a root-owned file, `restart-waiting`, naming the
//! build and the windows. This module reads it and asks the person, once, in a notification:
//! **Restart now** / **Later**. Nothing here runs on a timer: the file is read when an apply this
//! shell started finishes, and once after unlock.
//!
//! The restart is the person's press and nothing else's. The buttons are notification buttons,
//! which are pointer-only touch areas, and [`press`] is reached only from the notification
//! callbacks; no control-surface action calls it (a test below holds that to the source).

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

static STARTED: OnceLock<SystemTime> = OnceLock::new();

/// Remember when this shell started. A waiting file older than that was written for a build this
/// shell already is: the person chose Later, logged out, and the new build is what they are on.
pub fn note_start() {
    let _ = STARTED.set(SystemTime::now());
}

/// What the file says.
#[derive(Debug, PartialEq, Eq)]
pub struct Waiting {
    pub build: String,
    pub windows: Vec<String>,
}

pub fn parse(text: &str) -> Option<Waiting> {
    let mut build = None;
    let mut windows = Vec::new();
    for line in text.lines() {
        if let Some(b) = line.strip_prefix("build=") {
            let b = b.trim();
            if !b.is_empty() && b.len() <= 64 && b.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
                build = Some(b.to_string());
            }
        } else if let Some(w) = line.strip_prefix("window=") {
            // A window's title is somebody's text: one plain capped line, a few of them.
            let w: String = w.chars().filter(|c| !c.is_control()).take(60).collect();
            let w = w.trim();
            if !w.is_empty() && windows.len() < 12 {
                windows.push(w.to_string());
            }
        }
    }
    Some(Waiting { build: build?, windows })
}

/// "Terminal (2 windows), Notes": the same title once, with how many.
pub fn names(windows: &[String]) -> String {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for w in windows {
        match seen.iter_mut().find(|(t, _)| *t == w.as_str()) {
            Some((_, n)) => *n += 1,
            None => seen.push((w.as_str(), 1)),
        }
    }
    seen.iter()
        .map(|(t, n)| if *n > 1 { format!("{t} ({n} windows)") } else { (*t).to_string() })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The sentence the notice carries.
pub fn sentence(windows: &[String]) -> String {
    if windows.is_empty() {
        return "Yantrik OS is updated. Restarting the desktop starts the new build.".to_string();
    }
    format!("Yantrik OS is updated. Restarting the desktop closes your open windows: {}.", names(windows))
}

/// Whether a window cannot keep what it holds across the restart. The Terminal cannot keep its
/// shells, so it always counts; Notes and the editor save as they go.
pub fn holds_unsaved_work(windows: &[String]) -> bool {
    windows.iter().any(|w| {
        let w = w.to_lowercase();
        w.contains("terminal") || w.contains("shell") || w.contains("konsole") || w.contains("xterm")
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

/// Ask the person, if a restart is waiting. Called when an apply this shell started has ended,
/// and once after unlock; never on a timer.
pub fn ask_if_waiting() {
    let Some(w) = read_waiting(Path::new(WAITING), STARTED.get().copied()) else { return };
    notify::send(
        Notification::new("Yantrik", "Yantrik OS is updated")
            .body(format!(
                "{} Later restarts nothing: the new build runs from your next login.",
                sentence(&w.windows).trim_start_matches("Yantrik OS is updated. ")
            ))
            .action(RESTART, "Restart now")
            .action(LATER, "Later")
            .urgency(Level::Normal),
    );
    tracing::info!(build = %w.build, windows = w.windows.len(), "told the person a restart is waiting");
}

/// One of the buttons, pressed. UI thread, from `wire::notifications::invoke_action` only.
pub fn press(action_id: &str) {
    match action_id {
        RESTART => {
            let windows = read_waiting(Path::new(WAITING), STARTED.get().copied()).map(|w| w.windows).unwrap_or_default();
            if holds_unsaved_work(&windows) {
                // One more line, since something here cannot be kept.
                notify::send(
                    Notification::new("Yantrik", "Restart and end your terminal sessions?")
                        .body("The Terminal cannot keep its running shells; they end when the desktop restarts.")
                        .action(RESTART_ANYWAY, "Restart anyway")
                        .action(LATER, "Not now")
                        .urgency(Level::Normal),
                );
            } else {
                restart();
            }
        }
        RESTART_ANYWAY => restart(),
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

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_sentence_names_the_open_windows_once_each() {
        assert_eq!(
            sentence(&v(&["Terminal", "Notes", "Terminal"])),
            "Yantrik OS is updated. Restarting the desktop closes your open windows: Terminal (2 windows), Notes."
        );
        assert!(sentence(&[]).contains("starts the new build"));
    }

    #[test]
    fn the_file_is_read_as_text_and_capped() {
        let w = parse("build=bffacd6e\nwindow=Terminal\nwindow=No\u{7}tes\nwindow=\n").unwrap();
        assert_eq!(w, Waiting { build: "bffacd6e".into(), windows: v(&["Terminal", "Notes"]) });
        assert_eq!(parse("window=Terminal\n"), None, "no build, no notice");
        assert_eq!(parse("build=a b\n"), None, "a build is one word");
        let many: String = (0..40).map(|i| format!("window=W{i}\n")).collect();
        assert_eq!(parse(&format!("build=x\n{many}")).unwrap().windows.len(), 12);
    }

    #[test]
    fn a_terminal_is_unsaved_work_and_notes_is_not() {
        assert!(holds_unsaved_work(&v(&["Notes", "Terminal"])));
        assert!(!holds_unsaved_work(&v(&["Notes", "Files"])));
    }

    #[test]
    fn a_file_from_before_this_shell_started_is_not_waiting() {
        let dir = std::env::temp_dir().join(format!("yantrik-restart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("restart-waiting");
        std::fs::write(&f, "build=abc\nwindow=Notes\n").unwrap();
        let before = SystemTime::now() - std::time::Duration::from_secs(60);
        let after = SystemTime::now() + std::time::Duration::from_secs(60);
        assert!(read_waiting(&f, Some(before)).is_some());
        assert!(read_waiting(&f, Some(after)).is_none(), "the person already runs the new build");
        std::fs::remove_file(&f).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &f).unwrap();
        assert!(read_waiting(&f, None).is_none(), "a link is not the updater's file");
    }

    /// The restart is the person's press. Only the notification callbacks reach `press`; no
    /// control-surface file (what a mind can call) names this module or its buttons, and the
    /// buttons are touch areas, which the accessibility default action cannot press.
    #[test]
    fn the_restart_is_pointer_only() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(&src).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with("control") && name.ends_with(".rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains("update_restart"), "{name} reaches the restart");
                assert!(!text.contains("spawn_restart"), "{name} reaches the restart");
            }
        }
        let own = include_str!("update_restart.rs");
        let own = &own[..own.find("#[cfg(test)]").unwrap()];
        assert_eq!(own.matches("spawn_restart()").count(), 1, "the one place that starts the restart");
        let notifications = include_str!("wire/notifications.rs");
        assert!(notifications.contains("update_restart::handles(action_id)"));
        let toast = include_str!("../../yantrik-ui-kit/slint/toast_banner.slint");
        assert!(toast.contains("action-ta := TouchArea") && !toast.contains("accessible-action-default"));
    }
}
