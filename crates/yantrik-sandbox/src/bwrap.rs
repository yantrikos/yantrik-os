//! The bubblewrap arguments common to every sealed thing.
//!
//! # What it denies
//!
//! `--unshare-all` (network, IPC, pids, user, hostname, cgroup), `--die-with-parent`,
//! `--new-session` (no TIOCSTI into the person's terminals), `--clearenv`, `--disable-userns` (no
//! further user namespaces; bubblewrap 0.8 or newer) and a seccomp filter on fd 4
//! ([`crate::seccomp`]). The system is mounted read-only, and only the named files of `/etc`;
//! there is no `$HOME`, no `/run`, no session bus, no Wayland or X socket and no portal. `/tmp`
//! is a fresh tmpfs. The caller names the few things it adds back.

use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;

/// The descriptor bubblewrap reads its syscall filter from (`--seccomp 4`).
pub const FILTER_FD: i32 = 4;

/// Directories of the system mounted read-only. A merged-usr `/bin` is a symlink, and is
/// recreated as one.
const SYSTEM_DIRS: [&str; 6] = ["usr", "bin", "sbin", "lib", "lib32", "lib64"];

/// The parts of `/etc` a program needs (certificates, the loader, users, locale), and no more.
const ETC_FILES: [&str; 13] = [
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "alternatives",
    "ssl",
    "ca-certificates",
    "passwd",
    "group",
    "nsswitch.conf",
    "localtime",
    "mime.types",
    "os-release",
    // Fontconfig's configuration, so Chromium (Remotion's renderer) and the apps find the fonts
    // under /usr/share.
    "fonts",
];

/// The `PATH` inside: the system's, and nothing of the person's.
pub const SYSTEM_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Every denial, the read-only system, `/proc`, `/dev` and an empty `/tmp`. `root` is where the
/// system is read from (`/`; a test gives its own). No writable path, no variable, no `--chdir`
/// and no `--`: those are the caller's.
///
/// `--unshare-user` stands beside `--unshare-all` (which only tries it) because
/// `--disable-userns` needs a user namespace of ours, and a machine that cannot make one runs
/// nothing.
pub fn base_args(root: &Path) -> Result<Vec<String>, String> {
    let mut a: Vec<String> = [
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--seccomp",
        "4",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--cap-drop",
        "ALL",
    ]
    .map(String::from)
    .to_vec();
    for dir in SYSTEM_DIRS {
        let host = root.join(dir);
        match std::fs::symlink_metadata(&host) {
            Ok(m) if m.file_type().is_symlink() => {
                let target =
                    std::fs::read_link(&host).map_err(|e| format!("cannot read /{dir}: {e}"))?;
                a.extend([
                    "--symlink".into(),
                    path_str(&target)?.to_string(),
                    format!("/{dir}"),
                ]);
            }
            Ok(_) => a.extend([
                "--ro-bind".into(),
                path_str(&host)?.to_string(),
                format!("/{dir}"),
            ]),
            Err(_) => {}
        }
    }
    for name in ETC_FILES {
        let host = root.join("etc").join(name);
        if std::fs::symlink_metadata(&host).is_ok() {
            a.extend([
                "--ro-bind".into(),
                path_str(&host)?.to_string(),
                format!("/etc/{name}"),
            ]);
        }
    }
    a.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(String::from));
    Ok(a)
}

/// `p` as text, refusing a path with a control character in it (it would be an argument that
/// means something else to a reader of the log, and nothing sensible to a mount).
pub fn path_str(p: &Path) -> Result<&str, String> {
    p.to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| format!("{} is not a plain path.", p.display()))
}

/// The absolute path of a tool in the places a system installs them, never searched for on the
/// person's `PATH`.
pub fn find_tool(name: &str) -> Option<String> {
    find_tool_in(&TOOL_DIRS, name)
}

/// Where tools are looked for.
pub const TOOL_DIRS: [&str; 3] = ["/usr/bin", "/bin", "/usr/local/bin"];

/// [`find_tool`] in the named directories, so a test can look where there is no `bwrap`.
pub fn find_tool_in(dirs: &[&str], name: &str) -> Option<String> {
    dirs.iter()
        .map(|d| format!("{d}/{name}"))
        .find(|p| Path::new(p).exists())
}

/// Make `command` start with `filter` as its fd 4, where `--seccomp 4` reads it. Runs between
/// fork and exec, so it only calls `dup2` and `fcntl`.
pub fn handing_over_filter(command: &mut std::process::Command, filter: &OwnedFd) {
    let fd = filter.as_raw_fd();
    // SAFETY: only async-signal-safe calls (dup2, fcntl) between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if fd == FILTER_FD {
                // Already in place, and close-on-exec: clear that, or bwrap would not have it.
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            } else if libc::dup2(fd, FILTER_FD) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_denial_is_there_and_nothing_is_shared() {
        let a = base_args(Path::new("/")).unwrap();
        for flag in [
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
        ] {
            assert!(a.iter().any(|x| x == flag), "{flag} missing from {a:?}");
        }
        assert!(a.windows(2).any(|w| w == ["--seccomp", "4"]));
        assert!(a.windows(2).any(|w| w == ["--cap-drop", "ALL"]));
        for banned in [
            "--share-net",
            "--unshare-all-try",
            "--dev-bind",
            "--bind",
            "--bind-try",
            "--setenv",
        ] {
            assert!(
                !a.iter().any(|x| x == banned),
                "{banned} must not be in the base"
            );
        }
    }
}
