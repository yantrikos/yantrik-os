//! The bubblewrap arguments for anything that runs inside a door.
//!
//! Everything that every sealed thing denies comes from [`yantrik_sandbox::base_args`] (no
//! network, no namespaces, the seccomp filter on fd 4, a read-only system, no `$HOME`, no `/run`,
//! no bus, no portal, no outer display). This adds the four things a door gives back, and nothing
//! else:
//!
//! 1. the door's `work/` folder, writable, as the apps' `$HOME`;
//! 2. the door's `run/` folder, writable, as `$XDG_RUNTIME_DIR`. The single-instance lock and
//!    pid file (`yantrik-app`'s `instance.rs`) and the control sockets
//!    (`yantrik_ipc_transport::server::socket_dir`) both start from `$XDG_RUNTIME_DIR/yantrik`, so
//!    inside a door they are the door's own: an editor started here never finds the person's
//!    editor holding the slot, and never presents, hands a launch to, or connects to it;
//! 3. the door's nested compositor's one socket, and only that file: not the folder it is in;
//! 4. read-only the program being run (and the installed share folder, when there is one).
//!
//! The person's runtime directory, home and sockets are never named here. `$DISPLAY`, the session
//! bus and the portal are not set, and nothing they would point to is mounted.

use crate::freeze::Door;
use std::path::{Path, PathBuf};
use yantrik_sandbox::{base_args, path_str, SYSTEM_PATH};

/// What the apps see as `$HOME`: the door's `work/`.
pub const INNER_HOME: &str = "/home/door";
/// What the apps see as `$XDG_RUNTIME_DIR`: the door's `run/`.
pub const INNER_RUN: &str = "/run/door";
/// Where the program is mounted, read-only.
pub const INNER_BIN: &str = "/opt/door/bin";
/// Where the installed share folder (fonts, icons) is mounted, read-only, when there is one.
pub const INNER_SHARE: &str = "/opt/yantrik/share";

/// The bwrap words up to and including the `--` before the command. `root` is where the system
/// is read from (`/`); `wayland` is the name of the nested compositor's socket in the door's
/// `seat/`; `programs` are host files mounted read-only at [`INNER_BIN`]`/<name>`.
pub fn bwrap_args(
    door: &Door,
    root: &Path,
    wayland: &str,
    programs: &[(PathBuf, String)],
    share: Option<&Path>,
) -> Result<Vec<String>, String> {
    // A display is a name, never a path: it is joined to two directories below.
    if wayland.is_empty()
        || wayland.contains('/')
        || wayland.starts_with('.')
        || wayland.chars().any(char::is_control)
    {
        return Err(format!("{wayland:?} is not a display name."));
    }
    let seat_socket = door.seat_dir().join(wayland);
    let mut a = base_args(root)?;
    let mut bind = |flag: &str, host: &Path, inner: String| -> Result<(), String> {
        a.extend([flag.to_string(), path_str(host)?.to_string(), inner]);
        Ok(())
    };
    bind("--bind", &door.work_dir(), INNER_HOME.into())?;
    bind("--bind", &door.run_dir(), INNER_RUN.into())?;
    // Only the socket file; bound after `run/` so it sits inside it, as `$XDG_RUNTIME_DIR/<name>`.
    bind("--bind", &seat_socket, format!("{INNER_RUN}/{wayland}"))?;
    for (host, name) in programs {
        bind("--ro-bind", host, format!("{INNER_BIN}/{name}"))?;
    }
    if let Some(share) = share {
        bind("--ro-bind", share, INNER_SHARE.into())?;
    }
    let xdg = |d: &str| format!("{INNER_RUN}/xdg/{d}");
    for (k, v) in [
        ("HOME", INNER_HOME.to_string()),
        ("USER", "door".to_string()),
        ("PATH", format!("{INNER_BIN}:{SYSTEM_PATH}")),
        ("LANG", "C.UTF-8".to_string()),
        ("TMPDIR", "/tmp".to_string()),
        ("XDG_RUNTIME_DIR", INNER_RUN.to_string()),
        ("XDG_CONFIG_HOME", xdg("config")),
        ("XDG_DATA_HOME", xdg("data")),
        ("XDG_STATE_HOME", xdg("state")),
        ("XDG_CACHE_HOME", xdg("cache")),
        ("WAYLAND_DISPLAY", wayland.to_string()),
        ("XDG_SESSION_TYPE", "wayland".to_string()),
        // Wayland only: with no X display here, a toolkit told it may fall back to X would fail
        // rather than draw anywhere else.
        ("GDK_BACKEND", "wayland".to_string()),
        ("QT_QPA_PLATFORM", "wayland".to_string()),
    ] {
        a.extend(["--setenv".into(), k.into(), v]);
    }
    a.extend(["--chdir".into(), INNER_HOME.into(), "--".into()]);
    Ok(a)
}

#[cfg(test)]
#[path = "seal_tests.rs"]
mod tests;
