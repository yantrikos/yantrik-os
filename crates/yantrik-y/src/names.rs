//! What the window is called in the bubble (#1481): the app's own name from its desktop entry
//! (`Name=`), else the window's title, else the app id. Never for a private window.
//!
//! The entries are read only from the system's application directories, which root owns. The
//! person's own folder is never looked in (this program cuts `HOME` and the XDG variables, and
//! a name from a file the person, or a program of theirs, can write would be a name a window
//! chose for itself).

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::flow::{self, Located};

/// The directories an app's entry is looked for in, in order.
pub const DIRS: [&str; 2] = ["/usr/share/applications", "/opt/yantrik/share/applications"];
/// The most of an entry that is read: a name is in its first lines.
const MOST_READ: u64 = 64 * 1024;
/// The longest name or title shown.
const MOST_NAME: usize = 40;

/// What `located` is called, looking in the system directories.
pub fn window_label(located: &Located) -> String {
    label_in(located, &DIRS.map(Path::new))
}

/// [`window_label`] over the directories given (the tests' own).
pub fn label_in(located: &Located, dirs: &[&Path]) -> String {
    if located.private {
        // Never named: nothing about a private window is read, not even its entry.
        return "this window".into();
    }
    if let Some(name) = desktop_name(&located.app, dirs) {
        return name;
    }
    let title = clean(&located.title);
    if !title.is_empty() {
        return title;
    }
    flow::app_name(&located.app)
}

/// The `Name=` of the `[Desktop Entry]` for an app id, from the first directory that has one.
pub fn desktop_name(app: &str, dirs: &[&Path]) -> Option<String> {
    // An id is one file name's stem: nothing that could walk out of the directory.
    if app.is_empty()
        || app.len() > 128
        || app.starts_with('.')
        || app
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '\0') || c.is_control())
    {
        return None;
    }
    let lower = app.to_lowercase();
    let mut stems = vec![app];
    if lower != app {
        stems.push(&lower);
    }
    for dir in dirs {
        for stem in &stems {
            let path = dir.join(format!("{stem}.desktop"));
            // A plain file only: not a link (wherever it points), a FIFO or a device.
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
                continue;
            }
            let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&path)
            else {
                continue;
            };
            if !file.metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            let mut text = String::new();
            if file.take(MOST_READ).read_to_string(&mut text).is_err() {
                continue;
            }
            if let Some(name) = name_in(&text) {
                return Some(name);
            }
        }
    }
    None
}

/// The plain `Name=` of the `[Desktop Entry]` group (not a `Name[xx]=`, not another group's).
fn name_in(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some(value) = line.strip_prefix("Name=") {
                let name = clean(value);
                return (!name.is_empty()).then_some(name);
            }
        }
    }
    None
}

/// One short line of printable text.
fn clean(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > MOST_NAME {
        let mut cut: String = s.chars().take(MOST_NAME).collect();
        cut.push('…');
        cut
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn located(app: &str, title: &str, private: bool) -> Located {
        Located {
            id: 1,
            app: app.into(),
            title: title.into(),
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            private,
            pid: 0,
        }
    }

    fn dir(files: &[(&str, &str)]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!(
            "yantrik-y-names-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&d).unwrap();
        for (name, body) in files {
            std::fs::write(d.join(name), body).unwrap();
        }
        d
    }

    #[test]
    fn the_name_is_the_entrys_own() {
        let d = dir(&[(
            "yantrik-editor.desktop",
            "[Desktop Entry]\nName[de]=Texteditor\nName=Editor\nExec=x\n[Desktop Action a]\nName=Other\n",
        )]);
        let w = located("yantrik-editor", "notes.md", false);
        assert_eq!(label_in(&w, &[&d]), "Editor");
    }

    #[test]
    fn a_name_in_another_group_is_not_the_apps() {
        let d = dir(&[(
            "a.desktop",
            "[Desktop Action x]\nName=Nope\n[Desktop Entry]\nExec=x\n",
        )]);
        assert_eq!(desktop_name("a", &[&d]), None);
    }

    #[test]
    fn no_entry_falls_to_the_title_then_the_app_id() {
        let d = dir(&[]);
        assert_eq!(
            label_in(&located("foot", "  my\nterm ", false), &[&d]),
            "my term"
        );
        assert_eq!(label_in(&located("foot", " ", false), &[&d]), "Foot");
        assert_eq!(label_in(&located("", "", false), &[&d]), "this window");
    }

    #[test]
    fn the_first_directory_with_the_entry_wins_and_later_ones_fill_in() {
        let a = dir(&[]);
        let b = dir(&[("x.desktop", "[Desktop Entry]\nName=Ex\n")]);
        assert_eq!(desktop_name("x", &[&a, &b]).as_deref(), Some("Ex"));
    }

    #[test]
    fn the_app_id_cannot_leave_the_directory() {
        let d = dir(&[("x.desktop", "[Desktop Entry]\nName=Ex\n")]);
        let inner = d.join("sub");
        std::fs::create_dir_all(&inner).unwrap();
        for bad in ["../x", "/etc/passwd", ".hidden", "a/../x", ""] {
            assert_eq!(desktop_name(bad, &[&inner]), None, "{bad}");
        }
    }

    #[test]
    fn a_private_window_is_never_looked_up() {
        let d = dir(&[("secret.desktop", "[Desktop Entry]\nName=Vault\n")]);
        let w = located("secret", "my passwords", true);
        assert_eq!(label_in(&w, &[&d]), "this window");
    }

    #[test]
    fn the_directories_are_the_systems_and_never_the_persons() {
        assert_eq!(
            DIRS,
            ["/usr/share/applications", "/opt/yantrik/share/applications"]
        );
        let src = include_str!("names.rs");
        for banned in ["HO\u{4d}E", "XDG_DATA", "home_dir", "env::var"] {
            let code = src.split("#[cfg(test)]").next().unwrap();
            assert!(
                !code
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .any(|l| l.contains(banned)),
                "{banned}"
            );
        }
    }

    #[test]
    fn a_long_name_is_cut() {
        let d = dir(&[(
            "l.desktop",
            &format!("[Desktop Entry]\nName={}\n", "n".repeat(100)),
        )]);
        let n = desktop_name("l", &[&d]).unwrap();
        assert_eq!(n.chars().count(), MOST_NAME + 1);
    }

    #[test]
    fn a_symlinked_entry_is_not_followed() {
        let real = dir(&[("real.desktop", "[Desktop Entry]\nName=Real\n")]);
        let d = dir(&[]);
        std::os::unix::fs::symlink(real.join("real.desktop"), d.join("x.desktop")).unwrap();
        assert_eq!(desktop_name("x", &[&d]), None);
        assert_eq!(label_in(&located("x", "A title", false), &[&d]), "A title");
    }
}
