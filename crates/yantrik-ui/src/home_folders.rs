//! The person's standard folders (#1569): Downloads, Pictures, Music and Videos did not exist on
//! an installed system, and `~/.config/user-dirs.dirs` was never written, because nothing ran
//! `xdg-user-dirs-update`. Browsers, the Files sidebar and every "save to Downloads" flow expect them.
//!
//! Made once, after the first unlock (the session itself reads nothing in the home before the
//! lock, #548): while `user-dirs.dirs` is missing. After that the person's own choices stand, so a
//! renamed or deleted folder is not made again. `xdg-user-dirs-update` writes the file and makes
//! the folders in the person's language; where it is missing or fails the English ones are made,
//! and the Files sidebar reads them without the file (`filebrowser::places`).

use std::path::Path;

/// The folders made when `xdg-user-dirs-update` cannot.
const STANDARD: [&str; 6] = ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"];

/// Make the standard folders of this account's home, if this is the first time.
pub fn make_once() {
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else { return };
    make_in(&home, || std::process::Command::new("xdg-user-dirs-update").status().is_ok_and(|s| s.success()));
}

/// `update` is `xdg-user-dirs-update` (true when it ran and succeeded).
fn make_in(home: &Path, update: impl FnOnce() -> bool) {
    if home.join(".config/user-dirs.dirs").exists() || update() {
        return;
    }
    tracing::warn!("xdg-user-dirs-update did not run; making the standard folders directly");
    for dir in STANDARD {
        if let Err(e) = std::fs::create_dir_all(home.join(dir)) {
            tracing::warn!(folder = dir, error = %e, "a standard folder was not made");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("home-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_first_login_runs_the_update_and_makes_nothing_itself() {
        let h = home("first");
        let ran = std::cell::Cell::new(false);
        make_in(&h, || {
            ran.set(true);
            true
        });
        assert!(ran.get());
        assert!(!h.join("Downloads").exists(), "that is the tool's job when it ran");
    }

    #[test]
    fn a_later_login_changes_nothing() {
        let h = home("later");
        std::fs::create_dir_all(h.join(".config")).unwrap();
        std::fs::write(h.join(".config/user-dirs.dirs"), "XDG_DOWNLOAD_DIR=\"$HOME/Herunterladen\"\n").unwrap();
        make_in(&h, || panic!("not asked again"));
        assert!(!h.join("Downloads").exists(), "a folder the person does not have is not made");
    }

    #[test]
    fn without_the_tool_the_standard_folders_are_made_and_an_existing_one_is_kept() {
        let h = home("fallback");
        std::fs::create_dir_all(h.join("Documents")).unwrap();
        std::fs::write(h.join("Documents/keep"), "x").unwrap();
        make_in(&h, || false);
        for d in STANDARD {
            assert!(h.join(d).is_dir(), "{d}");
        }
        assert!(h.join("Documents/keep").exists());
        // What the Files sidebar then offers.
        let ids: Vec<_> = crate::filebrowser::places(&h).into_iter().map(|p| p.id).collect();
        for id in ["downloads", "pictures", "music", "videos"] {
            assert!(ids.contains(&id), "{id}");
        }
    }
}
