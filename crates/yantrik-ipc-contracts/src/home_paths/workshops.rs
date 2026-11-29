//! Where a Mind's workshops live, the one check that keeps in-process tools out of them, and the
//! view a program a Mind drives gets of the machine (#1120, #1124).
//!
//! A workshop is `/var/lib/yantrik/workshops/<uid>/<mind>/<name>`, and nowhere else:
//!
//! - `/var/lib/yantrik/workshops` is `root:root 0755` (a tmpfiles.d file the ISO and the bundle
//!   ship), so the person cannot rename it or anything above it;
//! - `<uid>/` is `0700`, owned by the person. The updater's root postinst makes it for every login
//!   account, and so does the first-run wizard. **The shell never creates it** ([`open_root`]): a
//!   root that is missing or not the person's means no workshop is granted;
//! - the shell holds an `O_PATH` descriptor for `<uid>/` and refuses if its (device, inode) moves.
//!
//! The first design put the root under `~/.local/share/yantrik`, and an unsealed job renamed an
//! ancestor (the person's own folders) and took the mount mask with it (round 5, finding 1). With
//! the root out of the person's writable tree there is no ancestor to rename.
//!
//! What a Mind builds there can hold anything a program reads or runs (a git filter, a package
//! hook, a script), so every program a Mind drives is in one of two mount views:
//!
//! - **sealed** (`yantrik_agent_terminal::Sealed`): sees its workshop and nothing else;
//! - **outside** ([`outside_command`]): sees the host, but the home holds only the visible folders and a
//!   named toolchain list (`outside_view`), `/tmp` is private, with a tmpfs over the whole of
//!   `/var/lib/yantrik/workshops` (every account's, not just this one) and over `/run/user/<uid>`,
//!   nothing bound back. The second hides the session bus, `systemd/private`, the Yantrik control
//!   sockets and PipeWire, so `systemd-run --user` and a token-less `yos act` do not reach the
//!   person's session from a Mind's job. The price, and it is decided (Fable, 8 Nov): a Mind's
//!   unsealed job (`agent_run`, `terminal.run`, a Mind's Terminal tab, `claude`, the coder's
//!   interpreter) **cannot call `yos`**, which needs the shell's socket in `/run/user`. A token is
//!   not bound back in. A Mind reaches the shell through its own tool calls, not through a job.
//!
//! The person's Browser and Mind View's browser run in a third view ([`browser_command`]): the
//! outside view with only the base hidden, since a browser needs its sockets in `/run/user`. A job
//! reaches a browser's DevTools port over loopback, so a driven browser must not be able to read
//! a workshop either.
//!
//! The companion's own tools run in the shell's process and cannot be given a view. They refuse
//! any path for which [`Root::holds`] is true, which is a prefix test on where the path really is
//! and an inode test on every folder above it: one check, with no walk below the root and no
//! pattern to match, so a link, a `..`, a second mount of the root or a name the check has never
//! seen all land on the same answer.

use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::held::Held;
use super::resolved;

/// The folder every account's root is in: root's, `0755`.
pub const BASE: &str = "/var/lib/yantrik/workshops";

/// Where the runtime folder of account `uid` is: hidden from the outside view.
pub fn run_user(uid: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{uid}"))
}

/// A test's roots live in the test's own home instead of `/var/lib`, which a test cannot make.
/// Called by tests only; nothing a Mind drives can call it.
static UNDER_HOME: AtomicBool = AtomicBool::new(false);

#[doc(hidden)]
pub fn roots_under_home_for_tests() {
    UNDER_HOME.store(true, Ordering::SeqCst);
}

/// The folder all roots are in, for a person whose home is `home`.
pub fn base(home: &Path) -> PathBuf {
    match UNDER_HOME.load(Ordering::SeqCst) {
        true => home.join(".test-workshops"),
        false => PathBuf::from(BASE),
    }
}

fn euid() -> u32 {
    unsafe { libc::geteuid() }
}

/// The root for the person whose home is `home`: `<base>/<uid>`. Where it should be, not proof
/// that it is there or theirs: that is [`open_root`].
pub fn root(home: &Path) -> PathBuf {
    base(home).join(euid().to_string())
}

/// The root as it is shown to a person.
pub fn root_shown(home: &Path) -> String {
    root(home).display().to_string()
}

/// The workshops root, as a place and as a folder (device and inode).
pub struct Root {
    path: PathBuf,
    id: Option<(u64, u64)>,
}

impl Root {
    /// The root at `path`, as it is now: where it really is, and which folder it is.
    pub fn at(path: &Path) -> Root {
        let real = resolved(path).unwrap_or_else(|| path.to_path_buf());
        let id = std::fs::metadata(&real).ok().map(|m| (m.dev(), m.ino()));
        Root { path: real, id }
    }

    /// Where the root really is.
    pub(super) fn real(&self) -> &Path {
        &self.path
    }

    /// Is `path` the root or anything under it? True when it resolves (through every link, the
    /// part not made yet included) to a place under the root, or when any folder on the way to it
    /// is the root itself, which is how a second mount of the root is caught.
    pub fn holds(&self, path: &Path) -> bool {
        self.holds_at(path, 0)
    }

    /// The folders that are the root, an account's folder, a Mind's folder or a workshop, by
    /// device and inode. A second view of any of them (a bind or FUSE mount) is as much the root
    /// as a second view of the root is (#1124, L2); this reads three levels and follows no link.
    pub(super) fn folder_ids(&self) -> Vec<(u64, u64)> {
        let mut out: Vec<(u64, u64)> = self.id.into_iter().collect();
        let mut level = vec![self.path.clone()];
        for (depth, cap) in [(0, 64usize), (1, 256), (2, 64)] {
            let mut next = Vec::new();
            for dir in &level {
                let Ok(entries) = std::fs::read_dir(dir) else { continue };
                for e in entries.flatten().take(cap) {
                    let Some(m) = e.metadata().ok().filter(|m| m.is_dir()) else { continue };
                    out.push((m.dev(), m.ino()));
                    if depth < 2 {
                        next.push(e.path());
                    }
                }
            }
            level = next;
        }
        out
    }

    fn holds_at(&self, path: &Path, depth: u8) -> bool {
        let Some(real) = resolved(path) else { return false };
        if real.starts_with(&self.path) {
            return true;
        }
        let ids = self.folder_ids();
        if !ids.is_empty() && real.ancestors().any(|a| std::fs::metadata(a).is_ok_and(|m| ids.contains(&(m.dev(), m.ino())))) {
            return true;
        }
        // A link on the way that leads nowhere yet (a write through it would make the file there)
        // is judged by where it points.
        let dangling = path.ancestors().find(|a| a.symlink_metadata().is_ok_and(|m| m.is_symlink()) && a.canonicalize().is_err());
        let Some(link) = dangling.filter(|_| depth < 8) else { return false };
        let (Ok(target), Ok(rest)) = (std::fs::read_link(link), path.strip_prefix(link)) else { return false };
        let target = link.parent().map_or(target.clone(), |p| p.join(&target));
        self.holds_at(&target.join(rest), depth + 1)
    }
}

/// Is `path` in a workshop of anyone on this machine? The whole base is held, so another
/// account's workshops are as out of reach as the person's own.
pub fn holds(path: &Path, home: &Path) -> bool {
    Root::at(&base(home)).holds(path)
}

/// The environment variable that makes a live-`bwrap` test fail instead of returning early. Set on
/// the project runner's `test` job (`ci.yml`), where `bwrap` and user namespaces are there.
pub const REQUIRE_BWRAP: &str = "YANTRIK_REQUIRE_BWRAP";

/// Whether live-`bwrap` tests must run, not skip.
pub fn bwrap_required() -> bool {
    std::env::var_os(REQUIRE_BWRAP).is_some_and(|v| v == "1")
}

/// For a test of a live view that cannot run here (`why`: no `bwrap`, or `bwrap` printed an error):
/// returns on a machine that does not require it, and **fails** where [`REQUIRE_BWRAP`] is `1`, so a
/// test that was skipped cannot count as passed.
pub fn skip_live_test(why: &str) {
    assert!(!bwrap_required(), "{REQUIRE_BWRAP}=1 but a live-view test could not run: {why}");
}

/// `Err(why)` for a tool to return as is when `dir` is in a workshop of this session's home (`$HOME`):
/// a program is not started with its working directory there, because a program keeps a
/// directory it starts in whatever is mounted over its path.
pub fn refuse(dir: &str) -> Result<(), String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match holds(Path::new(dir), &home) {
        true => Err("Error: that is in a Mind's workshop; a program is not started there. Nothing was run.".to_string()),
        false => Ok(()),
    }
}

/// The `bwrap` words of the outside view: the host as it is (devices included), a tmpfs over each
/// place in `hidden` with nothing bound back, a fresh `/proc` of a pid namespace so no host
/// process's `/proc/<pid>/root` shows them, and no capability left to take a tmpfs off. Up to and
/// including the `--`.
pub fn outside_args(hidden: &[PathBuf], die_with_parent: bool) -> Vec<String> {
    args_with(hidden, &[], &[], die_with_parent)
}

/// [`outside_args`] with the words that make the home of the view (`outside_view::view_args`)
/// after the masks.
fn args_with(hidden: &[PathBuf], env: &[String], view: &[String], die_with_parent: bool) -> Vec<String> {
    let mut a: Vec<String> = ["--dev-bind", "/", "/"].map(String::from).to_vec();
    for h in hidden {
        a.extend(["--tmpfs".to_string(), h.to_string_lossy().into_owned()]);
    }
    a.extend(env.iter().cloned());
    a.extend(view.iter().cloned());
    a.extend(["--proc", "/proc", "--unshare-pid"].map(String::from));
    // A job ends with the shell that started it. The person's Browser and Mind View's do not: a
    // shell restart (an update, a crash) must not close the window they are using, and the pid
    // namespace still ends with its init (round 7, finding 8).
    if die_with_parent {
        a.push("--die-with-parent".to_string());
    }
    a.extend(["--cap-drop", "ALL", "--"].map(String::from));
    a
}

/// Where `bwrap` is on this machine, if it is.
pub fn find_bwrap() -> Option<&'static str> {
    ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"].into_iter().find(|p| Path::new(p).exists())
}

fn unready(path: &Path, why: &str) -> String {
    format!(
        "the workshops folder {} {why}. The installer and the updater make it (the shell never does), so no workshop is granted: ask the person to run `sudo yantrik-update`.",
        path.display()
    )
}

/// One pinned root: the folder's (device, inode) and the `O_PATH` descriptor that holds it.
type Pin = (PathBuf, (u64, u64), Arc<OwnedFd>);
static PINS: Mutex<Vec<Pin>> = Mutex::new(Vec::new());

fn stat_fd(fd: i32) -> Result<libc::stat, String> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    match unsafe { libc::fstat(fd, &mut st) } {
        0 => Ok(st),
        _ => Err(std::io::Error::last_os_error().to_string()),
    }
}

fn open_path(path: &Path) -> Result<OwnedFd, std::io::Error> {
    let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a NUL in the path"))?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    match fd {
        -1 => Err(std::io::Error::last_os_error()),
        fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
    }
}

/// The first folder above `path` that is not root's, or that group or others can write to: someone
/// who can write there can rename what is below it.
fn writable_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).find_map(|a| {
        let m = std::fs::metadata(a).ok();
        m.is_none_or(|m| m.uid() != 0 || m.mode() & 0o022 != 0).then(|| a.to_path_buf())
    })
}

/// Where first-boot setup (cloud-init's kernel swap) leaves a note that the machine must restart to
/// finish. The updater does not write it: an update is covered by the folder's birth time.
pub const REBOOT_MARKER: &str = "/var/lib/yantrik/.reboot-needed";

thread_local! {
    /// A test's own login-session start (ns since the epoch) and reboot marker.
    static GATE_FOR_TESTS: std::cell::Cell<Option<(Option<u64>, bool)>> = const { std::cell::Cell::new(None) };
}

/// Called by tests only: this thread's session began at the first value, and the reboot marker is
/// the second. `None` ends it.
#[doc(hidden)]
pub fn gate_for_tests(gate: Option<(Option<u64>, bool)>) {
    GATE_FOR_TESTS.set(gate);
}

/// When the folder `fd` was born (ns since the epoch), if the filesystem says.
fn born_ns(fd: i32) -> Option<u64> {
    let mut stx: libc::statx = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::statx(fd, c"".as_ptr(), libc::AT_EMPTY_PATH, libc::STATX_BTIME, &mut stx) };
    let ok = r == 0 && stx.stx_mask & libc::STATX_BTIME != 0;
    ok.then(|| (stx.stx_btime.tv_sec.max(0) as u64) * 1_000_000_000 + stx.stx_btime.tv_nsec as u64)
}

/// When this login session began (ns since the epoch), from logind's own record of it.
fn session_start_ns(uid: u32) -> Option<u64> {
    let read = |path: String| {
        let text = std::fs::read_to_string(path).ok()?;
        text.lines().find_map(|l| l.strip_prefix("REALTIME=")?.trim().parse::<u64>().ok())
    };
    let id = std::env::var("XDG_SESSION_ID").ok().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()));
    let usec = id.and_then(|id| read(format!("/run/systemd/sessions/{id}"))).or_else(|| read(format!("/run/systemd/users/{uid}")))?;
    usec.checked_mul(1000)
}

/// The one rule behind round 7, finding 2: a program started before the workshops folder was
/// there has no mask over it, and the folder shows up in it once made. So no workshop is granted
/// while the account's folder is younger than the login session, or the machine needs a restart.
/// It fails closed: what cannot be read (no birth time, no logind record) refuses, naming the
/// input. The gate exists for the one case it cannot see without them, and every supported image
/// has both (`PAMName=login`, an ext4 root); a machine without logind gets no workshop.
pub fn session_gate(root_born_ns: Option<u64>, session_start_ns: Option<u64>, reboot_needed: bool) -> Result<(), String> {
    let missing = match (root_born_ns, session_start_ns) {
        (None, None) => Some("the workshops folder's birth time and logind's record of this login session"),
        (None, Some(_)) => Some("the workshops folder's birth time (this filesystem does not report one)"),
        (Some(_), None) => Some("logind's record of this login session"),
        _ => None,
    };
    if let Some(what) = missing {
        return Err(format!("no workshop is granted because {what} could not be read, so the check that the running programs have the workshops hidden cannot be made."));
    }
    let younger = matches!((root_born_ns, session_start_ns), (Some(born), Some(session)) if born > session);
    match (younger, reboot_needed) {
        (false, false) => Ok(()),
        (true, _) => Err("the workshops folder was made after you logged in, so programs that are already running (the browser, Terminal tabs) may not have it hidden. No workshop is granted until you log out and back in.".to_string()),
        (false, true) => Err("an update is waiting for a restart, so programs that are already running may not have the workshops hidden. No workshop is granted until you log out and back in (or restart).".to_string()),
    }
}

fn gate(fd: i32) -> Result<(), String> {
    let inputs = match GATE_FOR_TESTS.get() {
        Some(t) => Some(t),
        None if UNDER_HOME.load(Ordering::SeqCst) => None,
        None => Some((session_start_ns(euid()), Path::new(REBOOT_MARKER).exists())),
    };
    let Some((session, marker)) = inputs else { return Ok(()) };
    let born = born_ns(fd);
    session_gate(born, session, marker)
}

/// The person's root, held. Names are resolved relative to the descriptor ([`OpenRoot::via`]).
pub struct OpenRoot {
    path: PathBuf,
    fd: Arc<OwnedFd>,
}

impl OpenRoot {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The root opened for reading, from the pinned descriptor.
    pub fn open_dir(&self) -> Result<OwnedFd, std::io::Error> {
        let fd = unsafe { libc::openat(self.fd.as_raw_fd(), c".".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        match fd {
            -1 => Err(std::io::Error::last_os_error()),
            fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
        }
    }

    /// `path` (the root or something under it, as a path) reached through the descriptor, so a
    /// lookup follows the folder that was pinned and not whatever the name leads to now.
    pub fn via(&self, path: &Path) -> PathBuf {
        let rest = path.strip_prefix(&self.path).unwrap_or(Path::new(""));
        PathBuf::from(format!("/proc/self/fd/{}", self.fd.as_raw_fd())).join(rest)
    }
}

/// The root for `home`, if it is there and is the person's. Never made here. `Err(why)` (to be
/// returned as a refusal and raised as a notice) when:
///
/// - `BASE` is not root's, or is writable by anyone else;
/// - the root is missing, is a link, is not the person's, or has any group or other permission;
/// - the root is not the folder it was the first time (device and inode), or is not where its
///   descriptor says it is: it was moved, or replaced;
/// - the root is younger than the login session, or the machine needs a restart ([`session_gate`]).
pub fn open_root(home: &Path) -> Result<OpenRoot, String> {
    let path = root(home);
    if !UNDER_HOME.load(Ordering::SeqCst) {
        let b = open_path(Path::new(BASE)).map_err(|e| unready(Path::new(BASE), &format!("cannot be opened ({e})")))?;
        let st = stat_fd(b.as_raw_fd())?;
        if st.st_uid != 0 || st.st_mode & 0o022 != 0 {
            return Err(unready(Path::new(BASE), "is not root's, or others can write to it"));
        }
        if let Some(above) = writable_ancestor(Path::new(BASE)) {
            return Err(unready(&above, "is above the workshops and is not root's, or others can write to it"));
        }
    }
    let fd = open_path(&path).map_err(|e| unready(&path, &format!("is missing or is a link ({e})")))?;
    let st = stat_fd(fd.as_raw_fd())?;
    if st.st_uid != euid() || st.st_mode & 0o077 != 0 {
        return Err(unready(&path, "is not the person's alone (it must be owned by them, mode 0700)"));
    }
    let here = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).unwrap_or_default();
    if here != path {
        return Err(unready(&path, &format!("is not where it was (it is at {})", here.display())));
    }
    gate(fd.as_raw_fd())?;
    let id = (st.st_dev as u64, st.st_ino as u64);
    let mut pins = PINS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, pinned, held)) = pins.iter().find(|(p, _, _)| *p == path) {
        if *pinned != id {
            return Err(unready(&path, "is not the folder it was (it was moved or replaced since the shell first saw it); restart the shell once it is put right"));
        }
        return Ok(OpenRoot { path, fd: held.clone() });
    }
    let held = Arc::new(fd);
    pins.push((path.clone(), id, held.clone()));
    Ok(OpenRoot { path, fd: held })
}

/// What a job still reaches on the host's loopback, for the text of every tool that starts one.
pub const LOOPBACK_REACH: &str = "A job shares the host's network and loopback: it reaches the egress ports 7450 and 7451, \
    the gateway on 7460 (with a token), the local model on 11434 \
    and anything the person runs on this machine.";

/// What a command sees of the person's home, for the text of every tool that starts one (#1265).
pub const STARTUP_REACH: &str = super::outside_view::VIEW_TEXT;

/// `program` and `args` as a program a Mind drives should be started: in the outside view, run in
/// `cwd`. The view hides the whole of [`BASE`] and the person's `/run/user/<uid>`, and the home
/// holds only the visible folders, the working directory and the named toolchain list
/// (`outside_view`); `reach` names places the person was asked for, bound read-only for this job
/// from descriptors, which the third answer holds: the door keeps them open across the `exec` and
/// closes every other descriptor (`Held::seal`), whichever door it is. With no `bwrap` nothing is
/// started: the home is what the view protects (#1265).
///
/// `home` is checked here, for every door at once: it must be the home of the account this process
/// runs as (`account_home`), so a door that took it from `$HOME` or from a caller is refused.
pub fn outside_command(home: &Path, cwd: &Path, reach: &[PathBuf], program: &str, args: &[String]) -> Result<(String, Vec<String>, Held), String> {
    let env = super::view_env::process_env(home, &[]);
    outside_command_with(home, cwd, reach, &env, program, args)
}

/// [`outside_command`] with the environment the door builds (`view_env::allowed`): `--clearenv`
/// and one `--setenv` per entry, nothing else. Every door calls this, or `outside_command`, which
/// builds the same from this process's own.
pub fn outside_command_with(home: &Path, cwd: &Path, reach: &[PathBuf], env: &[(String, String)], program: &str, args: &[String]) -> Result<(String, Vec<String>, Held), String> {
    let account = super::view_places::account_home()?;
    if !super::view_places::same_folder(home, &account) {
        return Err(format!(
            "Error: the home {} is not this account's home ({}); a command is not started over a home that is not the account's. Nothing was run.",
            home.display(),
            account.display()
        ));
    }
    let (view, held) = super::outside_view::view_args(&account, cwd, reach)?;
    let hidden = existing_dirs(&[base(&account), run_user(euid())]);
    let Some(bwrap) = find_bwrap() else {
        return Err("this machine has no bubblewrap (bwrap), which is what keeps a program out of the person's settings, keys and the Minds' workshops; nothing was run.".to_string());
    };
    let (program, argv) = assemble(bwrap, args_with(&hidden, &super::view_env::words(env), &view, true), program, args);
    Ok((program, argv, held))
}

/// The same view for the person's Browser and Mind View's browser, with the base hidden and
/// nothing else: a browser needs its Wayland, PipeWire and bus sockets in `/run/user/<uid>`, and
/// its profile in the home. A browser's DevTools port is on the host's loopback where a job can
/// drive it, and without this view the browser it drives could read every workshop (`file://`) as
/// the person.
pub fn browser_command(home: &Path, program: &str, args: &[String]) -> Result<(String, Vec<String>), String> {
    browser_command_with(home, program, args, false)
}

/// [`browser_command`] for a browser that has no window of the person's: the headless one a web
/// search reads a results page with. It ends with the shell that started it (`--die-with-parent`),
/// which the person's Browser and Mind View's must not.
pub fn browser_command_dying_with_parent(home: &Path, program: &str, args: &[String]) -> Result<(String, Vec<String>), String> {
    browser_command_with(home, program, args, true)
}

fn browser_command_with(home: &Path, program: &str, args: &[String], die_with_parent: bool) -> Result<(String, Vec<String>), String> {
    let hidden = existing_dirs(&[base(home)]);
    let holds_any = std::fs::read_dir(root(home)).is_ok_and(|mut d| d.next().is_some());
    let Some(bwrap) = find_bwrap() else {
        return match holds_any {
            true => Err("this machine holds Minds' workshops and has no bubblewrap (bwrap) to hide them from a program; nothing was run.".to_string()),
            false => Ok((program.to_string(), args.to_vec())),
        };
    };
    Ok(assemble(bwrap, args_with(&hidden, &[], &[], die_with_parent), program, args))
}

fn existing_dirs(places: &[PathBuf]) -> Vec<PathBuf> {
    places.iter().filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir())).cloned().collect()
}

fn assemble(bwrap: &str, mut argv: Vec<String>, program: &str, args: &[String]) -> (String, Vec<String>) {
    argv.push(program.to_string());
    argv.extend(args.iter().cloned());
    (bwrap.to_string(), argv)
}

#[cfg(all(test, unix))]
#[path = "workshops_tests.rs"]
mod tests;
