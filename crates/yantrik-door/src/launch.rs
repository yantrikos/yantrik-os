//! Open a door and run the apps in it: the dev entry point's engine.
//!
//! Order matters here, and is the reason for the shape of [`open`]:
//!
//! 1. `bwrap` is looked for **first**. With none, nothing is copied, no compositor starts and
//!    nothing runs, and the reason is returned. There is no unsealed fallback anywhere in this
//!    crate: the only way an app is started is [`spawn_sealed`], which always builds the sealed
//!    command.
//! 2. The files are frozen into a door ([`Door::open`]).
//! 3. The door's compositor starts, outside the sandbox, as the person's own process: it has to
//!    reach the person's display to draw its window there.
//! 4. The apps start inside bubblewrap, on the work copies.
//!
//! A door is closed by pid: each app's bwrap, then the compositor. The door's files stay.

use crate::freeze::Door;
use crate::seal::{self, INNER_BIN, INNER_HOME};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use yantrik_sandbox::{find_tool_in, sealing_descriptors, seccomp, TOOL_DIRS};

/// Where the door's labwc configuration is installed, and in a checkout.
pub const INSTALLED_CONFIG: &str = "/opt/yantrik/share/labwc-door";
const CHECKOUT_CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/labwc-door");
/// The name of the seat file the compositor's startup script writes, and the script itself.
const SEAT_FILE: &str = "door.seat";
const SEAT_SCRIPT: &str = "door-seat.sh";
/// How long the nested labwc has to come up.
const START_BUDGET: Duration = Duration::from_secs(8);
/// How long an app or the compositor gets to stop on SIGTERM before SIGKILL.
const GRACE: Duration = Duration::from_secs(3);

/// The apps a door runs in slice 1: the program (a binary of the checkout or the install) and
/// which of the door's files it is given.
pub struct App {
    pub name: &'static str,
    pub binary: &'static str,
    wants: fn(&str) -> bool,
}

pub const TEXT_EDITOR: App = App {
    name: "editor",
    binary: "yantrik-text-editor",
    wants: |_| true,
};
pub const SHEETS: App = App {
    name: "spreadsheet",
    binary: "yantrik-spreadsheet",
    wants: |f| f.ends_with(".csv") || f.ends_with(".tsv"),
};

/// An open door with its processes.
pub struct Open {
    pub door: Door,
    pub wayland: String,
    compositor: Child,
    apps: Vec<(&'static str, Child)>,
}

/// `bwrap`, or the reason there is none. `dirs` are where to look ([`TOOL_DIRS`] outside tests).
pub fn require_bwrap(dirs: &[&str]) -> Result<String, String> {
    find_tool_in(dirs, "bwrap").ok_or_else(|| {
        "a door runs its apps sealed, and this machine has no bubblewrap (bwrap); nothing was started and nothing was copied.".to_string()
    })
}

/// Make a door on `files`, start its compositor and both apps in it.
pub fn open(files: &[PathBuf], tool_dirs: &[&str]) -> Result<Open, String> {
    let bwrap = require_bwrap(tool_dirs)?;
    let door = Door::open(files).map_err(|r| r.to_string())?;
    // The door's files stay for the person (slice 2) if its compositor or an app did not start.
    start_in(door, &bwrap)
}

fn start_in(door: Door, bwrap: &str) -> Result<Open, String> {
    let (compositor, wayland) = start_compositor(&door)?;
    let mut me = Open {
        door,
        wayland,
        compositor,
        apps: Vec::new(),
    };
    for app in [&TEXT_EDITOR, &SHEETS] {
        let names: Vec<String> = me
            .door
            .manifest
            .files
            .iter()
            .map(|e| e.name.clone())
            .filter(|n| (app.wants)(n))
            .collect();
        // The editor takes every file; ySheets only a sheet, and no file is no window of its own.
        if app.name != TEXT_EDITOR.name && names.is_empty() {
            continue;
        }
        match spawn_app(&me.door, bwrap, &me.wayland, app, &names) {
            Ok(child) => me.apps.push((app.name, child)),
            Err(e) => {
                me.close();
                return Err(e);
            }
        }
    }
    Ok(me)
}

impl Open {
    pub fn pids(&self) -> Vec<(String, u32)> {
        let mut v = vec![("compositor".to_string(), self.compositor.id())];
        v.extend(self.apps.iter().map(|(n, c)| (n.to_string(), c.id())));
        v
    }

    /// Stop the apps, then the compositor, each by its pid. The door's files are kept.
    pub fn close(&mut self) {
        for (_, child) in self.apps.iter_mut() {
            stop(child);
        }
        stop(&mut self.compositor);
        // The placeholder files bwrap made as mount points for the one socket.
        let _ = std::fs::remove_file(self.door.run_dir().join(&self.wayland));
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.close();
    }
}

/// SIGTERM, a grace period, then SIGKILL, and reap. By the pid of a child this process started.
fn stop(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    // SAFETY: kill(2) on the pid of our own child, which has not been reaped.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let until = Instant::now() + GRACE;
    while Instant::now() < until {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The door's own labwc, in its own `seat/` runtime directory, drawing on the person's display.
fn start_compositor(door: &Door) -> Result<(Child, String), String> {
    let display = std::env::var("WAYLAND_DISPLAY")
        .map_err(|_| "there is no Wayland display to put the door's window on.".to_string())?;
    // The nested labwc's own runtime directory is the door's, so its socket is made there; the
    // person's display is then named by its full path, which a Wayland client accepts.
    let outer = if display.starts_with('/') {
        display
    } else {
        let rt = std::env::var_os("XDG_RUNTIME_DIR")
            .ok_or("there is no XDG_RUNTIME_DIR to find the person's display in.")?;
        Path::new(&rt).join(display).display().to_string()
    };
    let labwc = find_labwc().ok_or("labwc is not installed, so a door has nowhere to draw.")?;
    let config = door_config_dir().ok_or("the door's labwc configuration is missing.")?;
    let seat = door.seat_dir();
    let up = yantrik_nested_labwc::start(
        &yantrik_nested_labwc::Start {
            what: "the door",
            labwc,
            config,
            outer: outer.clone(),
            runtime: seat.clone(),
            dir: seat.clone(),
            script_name: SEAT_SCRIPT,
            seat_name: SEAT_FILE,
            size_percent: (60, 70),
            budget: START_BUDGET,
            env: vec![
                ("XDG_RUNTIME_DIR".into(), seat.display().to_string()),
                ("WAYLAND_DISPLAY".into(), outer),
            ],
            // Its own Xwayland sets DISPLAY for what it starts; the person's must not leak in.
            env_remove: vec!["DISPLAY", "SLINT_FULLSCREEN"],
        },
        &|labwc, argv| (labwc, argv),
    )?;
    Ok((up.child, up.wayland))
}

/// The door's own labwc configuration (`config/labwc-door`), never Mind View's: the installed one,
/// or the checkout's in a development tree.
pub fn door_config_dir() -> Option<PathBuf> {
    [INSTALLED_CONFIG, CHECKOUT_CONFIG]
        .iter()
        .map(PathBuf::from)
        .find(|dir| dir.join("rc.xml").is_file() && dir.join("menu.xml").is_file())
}

fn find_labwc() -> Option<PathBuf> {
    find_in(&program_dirs(), "labwc")
}

/// Where a program is looked for (#1444 L3): next to this program, the install, and the places a
/// system installs tools ([`TOOL_DIRS`]). Never the person's `PATH`, which can hold folders they
/// can write (`~/.local/bin`): labwc runs as them, outside the sandbox.
fn program_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    dirs.extend(
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf)),
    );
    dirs.push(PathBuf::from("/opt/yantrik/bin"));
    dirs.extend(TOOL_DIRS.iter().map(PathBuf::from));
    dirs
}

/// The first file called `name` in `dirs`.
fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// The nested display's name, as a running door's compositor reported it.
pub fn wayland_of(door: &Door) -> Result<String, String> {
    let file = yantrik_nested_labwc::seat_path(&door.seat_dir(), SEAT_FILE);
    let text = std::fs::read_to_string(&file)
        .map_err(|e| format!("{}: {e} (is the door open?)", file.display()))?;
    yantrik_nested_labwc::parse_seat(&text)
        .map(|(w, _)| w)
        .ok_or_else(|| format!("{} does not name a display", file.display()))
}

/// Where an app's program is: next to this program, then the install, then the system's tool
/// folders. Never the `PATH`.
pub fn find_program(binary: &str) -> Option<PathBuf> {
    find_in(&program_dirs(), binary)
}

fn share_dir() -> Option<PathBuf> {
    Some(PathBuf::from(seal::INNER_SHARE)).filter(|p| p.is_dir())
}

/// Start `program` (a path inside the sandbox) with `words` in the door's sandbox: the same
/// arguments an app gets, which is also what the leak test runs its probes under. `io` sets the
/// child's standard streams. There is no unsealed path through this function.
pub fn spawn_sealed(
    door: &Door,
    bwrap: &str,
    wayland: &str,
    mounts: &[(PathBuf, String)],
    program: &str,
    words: &[String],
    io: impl FnOnce(&mut Command),
) -> Result<Child, String> {
    let mut args = seal::bwrap_args(
        door,
        Path::new("/"),
        wayland,
        mounts,
        share_dir().as_deref(),
    )?;
    args.push(program.to_string());
    args.extend(words.iter().cloned());
    let filter = seccomp::as_pipe()?;
    let mut command = Command::new(bwrap);
    // bwrap itself gets an empty environment too: the sandbox's own is built by --setenv.
    command.args(args).env_clear().stdin(Stdio::null());
    // fd 4 is the filter; every other descriptor this process holds closes at exec (#1444 H1).
    sealing_descriptors(&mut command, filter.as_raw_fd());
    io(&mut command);
    // `filter` closes here, once the child holds its own copy as fd 4.
    command
        .spawn()
        .map_err(|e| format!("could not start {program} in the door: {e}"))
}

/// The only way an app is started: sealed, on the work copies.
fn spawn_app(
    door: &Door,
    bwrap: &str,
    wayland: &str,
    app: &App,
    names: &[String],
) -> Result<Child, String> {
    let program = find_program(app.binary)
        .ok_or_else(|| format!("{} was not found, so the door cannot run it.", app.binary))?;
    let words: Vec<String> = names.iter().map(|n| format!("{INNER_HOME}/{n}")).collect();
    let log = std::fs::File::create(door.dir.join(format!("{}.log", app.name)))
        .map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mounts = [(program, app.binary.to_string())];
    spawn_sealed(
        door,
        bwrap,
        wayland,
        &mounts,
        &format!("{INNER_BIN}/{}", app.binary),
        &words,
        |c| {
            c.stdout(log).stderr(err);
        },
    )
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod config_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_never_looked_for_on_the_path() {
        let dirs = program_dirs();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let on_path: Vec<PathBuf> = std::env::split_paths(&path).collect();
        for d in &dirs {
            let allowed = d == Path::new("/opt/yantrik/bin")
                || TOOL_DIRS.iter().any(|t| d == Path::new(t))
                || std::env::current_exe().is_ok_and(|e| e.parent() == Some(d.as_path()));
            assert!(allowed, "{d:?} is not an install folder");
        }
        // A person's folder on PATH is found only if it is also one of the install folders.
        let dir = std::env::temp_dir().join(format!("door-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("labwc-planted"), "").unwrap();
        assert!(find_in(&dirs, "labwc-planted").is_none());
        assert!(!dirs.iter().any(|d| d == &dir));
        let _ = (on_path, std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn the_first_folder_with_the_name_wins() {
        let a = std::env::temp_dir().join(format!("door-find-a-{}", std::process::id()));
        let b = std::env::temp_dir().join(format!("door-find-b-{}", std::process::id()));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("tool"), "").unwrap();
        }
        assert_eq!(
            find_in(&[a.clone(), b.clone()], "tool"),
            Some(a.join("tool"))
        );
        assert_eq!(find_in(std::slice::from_ref(&b), "missing"), None);
        for d in [a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}
