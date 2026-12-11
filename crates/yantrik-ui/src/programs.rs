//! Whether a program is installed: one answer for the whole shell.
//!
//! The harness catalogue and the accounts each used to look for programs their own way. The
//! harnesses looked on `PATH` and in `~/.local/bin`. The accounts looked on `PATH` split with
//! `split_paths`, where an empty entry means the working directory, and in the directories a
//! per-person npm or bun installs to. So the same `claude` could be found by one and not the
//! other. Both ask here now.

use std::path::{Path, PathBuf};

/// Where installers that need no root put their command, which a session's `PATH` usually lacks:
/// a session manager does not read `~/.profile`.
const PERSONAL_BINS: [&str; 4] = [".npm-global/bin", ".local/node/bin", ".bun/bin", ".local/bin"];

/// The directories to look in: `path`'s entries, then the personal ones it did not already name.
/// Empty entries are dropped: they mean the working directory, and a program "found" in
/// whatever directory the shell was started from is not installed.
pub fn search_dirs(path: &str, home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path.split(':').filter(|p| !p.is_empty()).map(PathBuf::from).collect();
    if !home.as_os_str().is_empty() {
        for extra in PERSONAL_BINS {
            let dir = home.join(extra);
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

/// Whether `binary` is an executable file in any of `dirs`.
pub fn found(dirs: &[PathBuf], binary: &str) -> bool {
    !binary.is_empty() && !binary.contains('/') && dirs.iter().any(|d| is_program(&d.join(binary)))
}

/// How long [`found_kept`] keeps an answer. Long: an install or remove through the shell calls
/// [`forget`] at once; only a program put there by hand waits for this.
const KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(60);

type KeptKey = (Vec<PathBuf>, String);
static KEPT: std::sync::Mutex<Option<std::collections::HashMap<KeptKey, (std::time::Instant, bool)>>> = std::sync::Mutex::new(None);
/// How many full searches ran, for the tests.
#[cfg(test)]
static SEARCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// [`found`] for what is shown, kept for [`KEPT_FOR`] (#1615): a draw a second does not search every
/// `PATH` directory a second. Not for deciding to run something: launching goes through the real lookup.
pub fn found_kept(dirs: &[PathBuf], binary: &str) -> bool {
    let key = (dirs.to_vec(), binary.to_string());
    let now = std::time::Instant::now();
    let mut g = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(Default::default);
    if let Some((at, yes)) = map.get(&key) {
        if now.duration_since(*at) < KEPT_FOR {
            return *yes;
        }
    }
    #[cfg(test)]
    SEARCHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let yes = found(dirs, binary);
    map.insert(key, (now, yes));
    yes
}

/// A harness was installed or removed: look again at the next draw.
pub fn forget() {
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// An executable regular file.
pub fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_path_entries_are_not_the_working_directory() {
        let dirs = search_dirs("/usr/bin::/bin:", Path::new("/home/p"));
        assert!(!dirs.iter().any(|d| d.as_os_str().is_empty()), "{dirs:?}");
        assert_eq!(&dirs[..2], [PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
    }

    #[test]
    fn personal_directories_are_searched_once_and_last_is_local_bin() {
        let dirs = search_dirs("/usr/bin:/home/p/.local/bin", Path::new("/home/p"));
        assert_eq!(dirs.iter().filter(|d| d.ends_with(".local/bin")).count(), 1);
        assert!(dirs.contains(&PathBuf::from("/home/p/.npm-global/bin")));
        assert!(dirs.contains(&PathBuf::from("/home/p/.bun/bin")));
    }

    #[test]
    fn a_name_with_a_slash_or_no_name_is_never_found() {
        let dirs = vec![PathBuf::from("/usr/bin")];
        assert!(!found(&dirs, ""));
        assert!(!found(&dirs, "../bin/sh"));
    }

    #[cfg(unix)]
    #[test]
    fn only_an_executable_file_counts() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("yantrik-programs-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("tool"), "#!/bin/sh\n").unwrap();
        std::fs::write(d.join("data"), "x").unwrap();
        std::fs::set_permissions(d.join("tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(d.join("data"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::create_dir_all(d.join("dir")).unwrap();
        let dirs = vec![d.clone()];
        assert!(found(&dirs, "tool"));
        assert!(!found(&dirs, "data"), "not executable");
        assert!(!found(&dirs, "dir"), "a directory");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_searched_for_once_over_many_ticks_and_again_after_forget() {
        use std::sync::atomic::Ordering;
        let d = std::env::temp_dir().join(format!("yantrik-programs-kept-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let dirs = vec![d.clone()];
        let name = "yantrik-kept-probe";
        let before = SEARCHES.load(Ordering::SeqCst);
        for _ in 0..30 {
            assert!(!found_kept(&dirs, name));
        }
        assert_eq!(SEARCHES.load(Ordering::SeqCst) - before, 1, "30 ticks at rest, one search");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(d.join(name), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(d.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(!found_kept(&dirs, name), "kept until forgotten");
        forget();
        assert!(found_kept(&dirs, name), "an install is seen at once");
        let _ = std::fs::remove_dir_all(&d);
    }
}
