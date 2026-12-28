//! The OS's own headless Chromium, for web searches (#1439).
//!
//! It is driven over `--remote-debugging-pipe`: the browser reads DevTools messages on its fd 3
//! and writes them on fd 4, and listens on no port (#1200), so no other process can speak to it.
//! Its rules, each pinned by a test below:
//!
//! * **Its own profile**: a fresh temporary directory (mode 0700) made for each browser start,
//!   never the person's and never Mind View's, with nothing carried in, and removed when the
//!   browser stops or fails to start ([`Profile`]).
//! * **Started through the browser door**, `browser_spawn::walled_dying_with_parent`, with the program taken from the
//!   fixed list [`BROWSERS`] (absolute paths), never from the environment or a setting.
//! * **No downloads, no stray tabs, no stray descriptors.** `Browser.setDownloadBehavior` `deny` is
//!   sent before the first search (a browser that will not take it is an `Error:`), every page the
//!   browser has is closed after each search, and every descriptor above 4 is close-on-exec.
//! * **It ends with the shell** (`--die-with-parent`, and its own process group), and its profile is
//!   removed only after that group is gone ([`end_group`]).
//! * **The sandbox stays on.** There is no `--no-sandbox`: a Chromium that cannot start without it
//!   makes the search an `Error:` that says so.
//! * **It reads one results page and nothing else.** [`read_page`] navigates to a URL the caller
//!   built, evaluates a read-only script and closes the tab. It clicks nothing, types nothing and
//!   follows no result.
//! * **Low priority** (`nice` 10) and **one search at a time**: the lock is held for the whole
//!   search, so an unattended search never competes with itself, and the person's turn is never
//!   behind it for the CPU.
//! * **Started when a search needs it, stopped after a quiet minute** ([`QUIET`]).
//! * A search that is not done within [`BUDGET`] kills the browser and is an error.

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long a search may take, from lock to answer.
pub(super) const BUDGET: Duration = Duration::from_secs(30);
/// How long the browser stays up with nothing to do.
pub(super) const QUIET: Duration = Duration::from_secs(60);
const NICE: libc::c_int = 10;
/// `close_range(2)`'s flag to mark descriptors close-on-exec instead of closing them (Linux 5.11).
const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
/// A DevTools message is never this long; a stream that says so is broken.
const MOST_MESSAGE: usize = 8 * 1024 * 1024;

/// The browsers a search may start: absolute paths, in the order they are tried. Nothing from the
/// environment or the settings is ever added to this list.
pub(super) const BROWSERS: [&str; 6] = [
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/brave-browser",
    "/usr/bin/microsoft-edge",
];

/// The first installed browser of [`BROWSERS`].
fn browser_binary() -> Result<&'static str, String> {
    BROWSERS.into_iter().find(|p| Path::new(p).is_file()).ok_or_else(|| {
        "Error: web search needs a Chromium-based browser (Chrome, Chromium, Brave or Edge) and none is installed.".to_string()
    })
}

/// A browser's profile for one start: a fresh private directory, removed when this is dropped.
pub(super) struct Profile(PathBuf);

static PROFILE_SEQ: AtomicU64 = AtomicU64::new(0);

const PROFILE_PREFIX: &str = "yantrik-search-";

/// Profiles live in the OS temp directory, and the first start of a shell sweeps what a shell that
/// crashed left there ([`sweep_stale`]). `$XDG_RUNTIME_DIR` (cleared at logout) was not chosen: it
/// is a small tmpfs that may be unset or shared with the person's session, a Chromium profile can
/// grow past what it holds, and a sweep also covers a crash in the middle of one login.
static SWEPT: std::sync::Once = std::sync::Once::new();

/// Remove the `yantrik-search-<pid>-*` folders in `base` that belong to this user and whose shell
/// (`<pid>`) is gone. A folder whose pid is alive, or is ours, is never touched, and a name that
/// does not parse, a link and another user's folder are left alone.
pub(super) fn sweep_stale(base: &Path) -> usize {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(base) else { return 0 };
    // SAFETY: geteuid cannot fail.
    let me = unsafe { libc::geteuid() };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(PROFILE_PREFIX)) else { continue };
        let Some(pid) = rest.split('-').next().and_then(|p| p.parse::<i32>().ok()).filter(|p| *p > 1) else { continue };
        if pid as u32 == std::process::id() {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        if !meta.is_dir() || meta.uid() != me {
            continue;
        }
        // SAFETY: signal 0 only asks whether the process exists. EPERM means it does, and is not ours.
        let alive = unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
        if !alive && std::fs::remove_dir_all(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

impl Profile {
    pub(super) fn create() -> Result<Self, String> {
        use std::os::unix::fs::DirBuilderExt;
        SWEPT.call_once(|| {
            sweep_stale(&std::env::temp_dir());
        });
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for _ in 0..8 {
            let seq = PROFILE_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("{PROFILE_PREFIX}{}-{nanos}-{seq}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Error: cannot make the search browser's profile: {e}")),
            }
        }
        Err("Error: cannot make the search browser's profile".into())
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The switches of the search browser. No port, and its own profile.
pub(super) fn args(profile: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--headless=new".into(),
        "--disable-gpu".into(),
        yantrik_browser_ports::PIPE_FLAG.into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-blink-features=AutomationControlled".into(),
        "--window-size=1280,900".into(),
        "--user-agent=Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36".into(),
    ];
    yantrik_browser_ports::append_quiet(&mut args);
    args.push("about:blank".into());
    args
}

struct Running {
    child: Child,
    /// Our end of the browser's fd 3: what we send.
    to: File,
    /// Our end of its fd 4: what it says.
    from: File,
    next_id: u64,
    last_used: Instant,
    /// The tabs it started with, which a search leaves open.
    keep: Vec<String>,
    /// Dropped after the browser is gone (fields drop after `drop`), which removes the profile.
    _profile: Profile,
}

impl Drop for Running {
    fn drop(&mut self) {
        end_group(&mut self.child);
    }
}

/// How long to wait for a killed browser's processes to be gone before the profile is removed anyway.
const GROUP_GONE_WITHIN: Duration = Duration::from_secs(2);

/// Kill the browser and everything it started (its process group, which is also the `bwrap` and
/// the pid namespace under it) and wait, for a bounded time, until none is left. The caller removes
/// the profile only after this returns. The browser is its own group leader (`process_group(0)`).
fn end_group(child: &mut Child) {
    let group = child.id() as libc::pid_t;
    // The group is signalled only while its leader is still unreaped: an unreaped leader (running
    // or a zombie) keeps the pgid ours, so the number cannot have gone to anyone else. If the
    // leader was already reaped (`try_wait` saw it exit), the number may be reused and the group
    // is not signalled. What that leaves running: any member that outlived the leader. With `bwrap`
    // the leader is the namespace's init, whose end takes every member with it; without it
    // Chromium's helpers exit when their pipe to it closes. Acceptable, and the alternative is a
    // SIGKILL that could land on a stranger's group.
    if leader_unreaped(group) {
        // SAFETY: a signal to the group this process made, whose leader has not been reaped.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
    // Only signal 0 (an existence check, harmless to anyone) is sent from here on.
    let until = Instant::now() + GROUP_GONE_WITHIN;
    // SAFETY: signal 0 only asks whether any member is left.
    while unsafe { libc::kill(-group, 0) } == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether `pid` is still our unreaped child, running or a zombie: `waitid(.., WNOWAIT)` looks
/// without reaping, and answers `ECHILD` once the child has been reaped.
fn leader_unreaped(pid: libc::pid_t) -> bool {
    // SAFETY: an all-zero siginfo is a valid value to pass; waitid fills it in.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is valid for writes; WNOHANG|WNOWAIT leaves the child as it is.
    let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
    r == 0
}

/// The one browser, and the lock that makes searches one at a time.
static BROWSER: Mutex<Option<Running>> = Mutex::new(None);

fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` has room for the two descriptors pipe2 writes.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: pipe2 just made both, and nothing else owns them.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Mark every descriptor from 5 up close-on-exec (`close_range(5, ~0, CLOSE_RANGE_CLOEXEC)`),
/// leaving 0 to 4 as they are. Async-signal-safe; fails on a kernel without it (before 5.11).
fn mark_cloexec_from_5() -> std::io::Result<()> {
    // SAFETY: close_range takes no pointers.
    match unsafe { libc::syscall(libc::SYS_close_range, 5 as libc::c_uint, !0 as libc::c_uint, CLOSE_RANGE_CLOEXEC) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn start() -> Result<Running, String> {
    let binary = browser_binary()?;
    // Nothing of an earlier run exists: this profile is new, and goes with this browser.
    let profile = Profile::create()?;
    let (to_read, to_write) = pipe().map_err(|e| format!("no pipe for the search browser: {e}"))?;
    let (from_read, from_write) = pipe().map_err(|e| format!("no pipe for the search browser: {e}"))?;
    let (browser_in, browser_out) = (to_read.as_raw_fd(), from_write.as_raw_fd());
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut command = super::super::browser_spawn::walled_dying_with_parent(&home, binary, &args(profile.path()))?;
    // Its own process group, so the whole of it can be ended and waited for ([`end_group`]).
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    for var in super::PERSON_SESSION_VARS {
        command.env_remove(var);
    }
    command.env_remove("CHROMIUM_FLAGS").env_remove("CHROMIUM_USER_FLAGS");
    // SAFETY: only async-signal-safe calls (dup2, fcntl, setpriority) between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // Park both ends above 4 first, so neither source is clobbered by the other's target.
            let a = libc::fcntl(browser_in, libc::F_DUPFD, 10);
            let b = libc::fcntl(browser_out, libc::F_DUPFD, 10);
            if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(a);
            libc::close(b);
            // Every other descriptor the shell holds is close-on-exec, so none reaches the browser.
            // The shared routine for this is `mark_cloexec_from` in the sandbox crate's `fds.rs`
            // (#1445); when that has landed this call moves there. No fallback walk: an old kernel
            // without it makes the start fail.
            mark_cloexec_from_5()?;
            libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
            Ok(())
        });
    }
    // Forked on the spawner thread, which lives as long as the process: `--die-with-parent` fires
    // when the *thread* that forked the browser exits, and this may be a short-lived worker thread.
    let mut child = yantrik_ipc_contracts::home_paths::spawner::spawn(command).map_err(|e| format!("Error: the search browser did not start: {e}"))?;
    drop((to_read, from_write));
    // A Chromium that cannot make its sandbox exits at once. It is never started again without it.
    std::thread::sleep(Duration::from_millis(300));
    if let Ok(Some(status)) = child.try_wait() {
        end_group(&mut child);
        return Err(format!(
            "Error: the search browser exited at start ({status}). It needs its sandbox, which this machine may not allow; the sandbox is never turned off for a search."
        ));
    }
    // From here the browser is in a `Running`, so any error below ends it and its group before the profile goes.
    let mut running = Running { child, to: File::from(to_write), from: File::from(from_read), next_id: 1, last_used: Instant::now(), keep: Vec::new(), _profile: profile };
    let deadline = Instant::now() + START_STEP;
    let mut pending = Vec::new();
    // A search never downloads a file. A browser that will not say so does not search.
    running
        .call("Browser.setDownloadBehavior", json!({ "behavior": "deny" }), None, deadline, &mut pending)
        .map_err(|e| format!("Error: the search browser would not be told to refuse downloads ({e}); no search was made."))?;
    // The tab it starts with stays; every other page is closed after a search.
    let first = running
        .call("Target.getTargets", json!({}), None, deadline, &mut pending)
        .map_err(|e| format!("Error: the search browser would not list its tabs ({e}); no search was made."))?;
    running.keep = page_ids(&first);
    Ok(running)
}

/// Stops the browser after [`QUIET`] with nothing to do. One of these runs while a browser does.
fn reap_when_quiet() {
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(5));
        let Ok(mut guard) = BROWSER.try_lock() else { continue };
        match guard.as_ref() {
            None => return,
            Some(running) if running.last_used.elapsed() >= QUIET => {
                if let Some(mut running) = guard.take() {
                    // Every page is closed before the browser is, then the group is ended (drop).
                    close_other_pages(&mut running, &[], Instant::now() + Duration::from_secs(3));
                }
                return;
            }
            Some(_) => {}
        }
    });
}

impl Running {
    fn send(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<u64, String> {
        use std::io::Write;
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.to.write_all(&bytes).map_err(|e| format!("the search browser went away ({e})"))?;
        Ok(id)
    }

    /// The reply to `id`, skipping every event and other reply, within `deadline`.
    fn reply(&mut self, id: u64, deadline: Instant, pending: &mut Vec<u8>) -> Result<Value, String> {
        loop {
            while let Some(message) = next_message(pending)? {
                let value: Value = serde_json::from_slice(&message).map_err(|_| "the search browser sent something unreadable".to_string())?;
                if value.get("id").and_then(Value::as_u64) == Some(id) {
                    return match value.get("error") {
                        Some(e) => Err(format!("the search browser refused ({})", e.get("message").and_then(Value::as_str).unwrap_or("no reason"))),
                        None => Ok(value.get("result").cloned().unwrap_or(Value::Null)),
                    };
                }
            }
            let left = deadline.checked_duration_since(Instant::now()).ok_or("the search took too long")?;
            if !wait_readable(self.from.as_raw_fd(), left) {
                return Err("the search took too long".into());
            }
            let mut chunk = [0u8; 16 * 1024];
            match self.from.read(&mut chunk) {
                Ok(0) | Err(_) => return Err("the search browser went away".into()),
                Ok(n) => pending.extend_from_slice(&chunk[..n]),
            }
        }
    }

    fn call(&mut self, method: &str, params: Value, session: Option<&str>, deadline: Instant, pending: &mut Vec<u8>) -> Result<Value, String> {
        let id = self.send(method, params, session)?;
        self.reply(id, deadline, pending)
    }
}

/// The next whole message in `pending` (they end in a NUL byte), removed from it.
pub(super) fn next_message(pending: &mut Vec<u8>) -> Result<Option<Vec<u8>>, String> {
    match pending.iter().position(|b| *b == 0) {
        Some(end) => {
            let message: Vec<u8> = pending.drain(..=end).take(end).collect();
            Ok(Some(message))
        }
        None if pending.len() > MOST_MESSAGE => Err("the search browser sent more than a page can be".into()),
        None => Ok(None),
    }
}

fn wait_readable(fd: RawFd, within: Duration) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let ms = within.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: one valid pollfd.
    let n = unsafe { libc::poll(&mut p, 1, ms) };
    n > 0
}

/// How long each of the two steps inside [`start`] may take (refusing downloads, listing the tabs).
pub(super) const START_STEP: Duration = Duration::from_secs(30);
/// How long the browser's own start may take, apart from [`BUDGET`] for a page: its two steps and the spawn.
pub(super) const START_BUDGET: Duration = Duration::from_secs(START_STEP.as_secs() * 2 + 15);

/// Have the browser running (starting it if need be) within [`START_BUDGET`], before any page is asked of it, so a slow start
/// is not taken out of an engine's time. A start that is not done in time is let go and ended with its profile.
pub(super) fn warm() -> Result<(), String> {
    let mut guard = BROWSER.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_mut().is_some_and(|r| r.child.try_wait().ok().flatten().is_some()) {
        *guard = None;
    }
    if guard.is_some() {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(start());
    });
    match rx.recv_timeout(START_BUDGET) {
        Ok(started) => {
            *guard = Some(started?);
            reap_when_quiet();
            Ok(())
        }
        // The thread's answer, when it comes, has no one to take it: the browser in it is dropped, which ends it.
        Err(_) => Err(format!("Error: the search browser did not start within {} seconds", START_BUDGET.as_secs())),
    }
}

/// Load `url` in a fresh tab, run `script` (a read-only expression that evaluates to a string),
/// close the tab and hand back the string. One at a time; killed and an error past [`BUDGET`].
pub(super) fn read_page(url: &str, script: &str) -> Result<String, String> {
    let mut guard = BROWSER.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_mut().is_some_and(|r| r.child.try_wait().ok().flatten().is_some()) {
        *guard = None;
    }
    if guard.is_none() {
        *guard = Some(start()?);
        reap_when_quiet();
    }
    // The page's time starts here, after the browser is there: its start is never part of it.
    let deadline = Instant::now() + BUDGET;
    let running = guard.as_mut().expect("just started");
    let outcome = read_in_tab(running, url, script, deadline);
    match &outcome {
        Ok(_) => running.last_used = Instant::now(),
        // A browser that stalled or died is not kept.
        Err(_) => *guard = None,
    }
    outcome
}

fn read_in_tab(r: &mut Running, url: &str, script: &str, deadline: Instant) -> Result<String, String> {
    let mut pending = Vec::new();
    let target = r.call("Target.createTarget", json!({ "url": "about:blank" }), None, deadline, &mut pending)?;
    let target_id = target["targetId"].as_str().ok_or("no tab")?.to_string();
    let result = (|| {
        let attached = r.call("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None, deadline, &mut pending)?;
        let session = attached["sessionId"].as_str().ok_or("no tab session")?.to_string();
        let nav = r.call("Page.navigate", json!({ "url": url }), Some(&session), deadline, &mut pending)?;
        if let Some(why) = nav.get("errorText").and_then(Value::as_str) {
            return Err(format!("the page did not load ({why})"));
        }
        loop {
            let state = r.call("Runtime.evaluate", json!({ "expression": "document.readyState", "returnByValue": true }), Some(&session), deadline, &mut pending)?;
            if state["result"]["value"].as_str() == Some("complete") {
                break;
            }
            if Instant::now() + Duration::from_millis(250) >= deadline {
                return Err("the page did not finish loading".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        // Results drawn by script settle just after `complete`.
        std::thread::sleep(Duration::from_millis(500));
        let read = r.call("Runtime.evaluate", json!({ "expression": script, "returnByValue": true }), Some(&session), deadline, &mut pending)?;
        read["result"]["value"].as_str().map(str::to_string).ok_or_else(|| "the page could not be read".to_string())
    })();
    // Whatever happened, the tab goes, and so does any page it opened, so no page stays open
    // running script for anything to look at.
    let _ = r.call("Target.closeTarget", json!({ "targetId": target_id }), None, Instant::now() + Duration::from_secs(3), &mut pending);
    let keep = r.keep.clone();
    close_other_pages(r, &keep, Instant::now() + Duration::from_secs(3));
    result
}

/// The ids of the page targets in a `Target.getTargets` answer.
fn page_ids(answer: &Value) -> Vec<String> {
    answer["targetInfos"]
        .as_array()
        .map(|all| all.iter().filter(|t| t["type"].as_str() == Some("page")).filter_map(|t| t["targetId"].as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Close every page the browser has except those in `keep`: a page a results page opened
/// (`window.open`) is not left running until the browser is quiet.
fn close_other_pages(r: &mut Running, keep: &[String], deadline: Instant) {
    let mut pending = Vec::new();
    let Ok(all) = r.call("Target.getTargets", json!({}), None, deadline, &mut pending) else { return };
    for id in page_ids(&all).into_iter().filter(|id| !keep.contains(id)) {
        let _ = r.call("Target.closeTarget", json!({ "targetId": id }), None, deadline, &mut pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn the_browser_has_a_pipe_a_profile_of_its_own_and_no_port() {
        let profile = Profile::create().unwrap();
        let a = args(profile.path());
        assert!(a.iter().any(|x| x == "--remote-debugging-pipe"));
        assert!(!a.iter().any(|x| x.contains("remote-debugging-port") || x.contains("remote-allow-origins")), "{a:?}");
        assert!(a.contains(&format!("--user-data-dir={}", profile.path().display())));
        assert!(a.contains(&"--headless=new".to_string()));
        assert_eq!(a.iter().filter(|x| x.starts_with("--disable-features=")).count(), 1, "the quiet list, once");
    }

    #[test]
    fn the_sandbox_is_never_turned_off() {
        let profile = Profile::create().unwrap();
        assert!(!args(profile.path()).iter().any(|x| x.contains("no-sandbox") || x.contains("disable-setuid-sandbox")));
        let src = include_str!("headless.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("\"--no-sandbox") && !src.contains("--disable-setuid-sandbox\""));
    }

    #[test]
    fn the_program_comes_from_a_fixed_list_of_absolute_paths() {
        assert!(BROWSERS.iter().all(|p| p.starts_with('/') && !p.contains("..")));
        if let Ok(found) = browser_binary() {
            assert!(BROWSERS.contains(&found));
        }
        let src = include_str!("headless.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("Command::new("), "the browser starts through browser_spawn::walled only");
        assert!(src.contains("browser_spawn::walled_dying_with_parent("));
        // Forked on the long-lived spawner thread, never on the calling one (`--die-with-parent`).
        assert!(src.contains("home_paths::spawner::spawn(command)"));
        assert!(!src.contains("command.spawn()"), "a direct spawn would tie the browser to a worker thread");
        assert!(!src.contains("browser_spawn::walled("), "the person's browser's door is not this one");
    }

    #[test]
    fn the_profile_is_private_fresh_nobodys_else_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let one = Profile::create().unwrap();
        let two = Profile::create().unwrap();
        assert_ne!(one.path(), two.path(), "a fresh one per start");
        let mode = std::fs::metadata(one.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let theirs = [
            home.join(".config/chromium"),
            home.join(".config/google-chrome"),
            yantrik_browser_ports::mind_view_profile(),
            yantrik_browser_ports::identities_root(),
        ];
        assert!(theirs.iter().all(|p| !one.path().starts_with(p) && !p.starts_with(one.path())), "its profile is nobody else's");
        let gone = one.path().to_path_buf();
        drop(one);
        assert!(!gone.exists(), "removed when the browser stops");
        assert!(two.path().exists());
    }

    #[test]
    fn a_browser_that_is_dropped_takes_its_profile_with_it() {
        let profile = Profile::create().unwrap();
        let dir = profile.path().to_path_buf();
        let (_r1, w1) = pipe().unwrap();
        let (r2, _w2) = pipe().unwrap();
        let child = Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        let running = Running { child, to: File::from(w1), from: File::from(r2), next_id: 1, last_used: Instant::now(), keep: Vec::new(), _profile: profile };
        assert!(dir.exists());
        drop(running);
        assert!(!dir.exists());
    }

    #[test]
    fn it_runs_at_low_priority_one_search_at_a_time_and_stops_when_quiet() {
        let src = include_str!("headless.rs").split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("libc::setpriority(libc::PRIO_PROCESS, 0, NICE)") && NICE_IS_LOW);
        assert!(src.contains("let mut guard = BROWSER.lock()"), "the lock is taken before anything starts");
        assert!(QUIET <= Duration::from_secs(120) && BUDGET <= Duration::from_secs(60));
        // It never clicks, types or follows: the only methods it ever sends.
        let methods: std::collections::BTreeSet<&str> = src
            .split(".call(\"")
            .skip(1)
            .map(|s| s.split('"').next().unwrap())
            .collect();
        let expected: std::collections::BTreeSet<&str> =
            [
                "Browser.setDownloadBehavior",
                "Target.getTargets",
                "Target.createTarget",
                "Target.attachToTarget",
                "Page.navigate",
                "Runtime.evaluate",
                "Target.closeTarget",
            ]
            .into();
        assert_eq!(methods, expected, "a new method needs a decision");
        assert!(!src.contains("Input.") && !src.contains("DOM.") && !src.contains("Network."));
        // Downloads are refused before the first search, and a refusal to is an error.
        assert!(src.contains("\"Browser.setDownloadBehavior\", json!({ \"behavior\": \"deny\" })"));
        assert!(src.contains("no search was made"));
    }

    const NICE_IS_LOW: bool = NICE >= 5;

    #[test]
    fn messages_are_nul_ended_and_come_out_whole() {
        let mut pending = b"{\"id\":1}\0{\"id\":2".to_vec();
        assert_eq!(next_message(&mut pending).unwrap().unwrap(), b"{\"id\":1}");
        assert_eq!(next_message(&mut pending).unwrap(), None, "half a message waits");
        pending.extend_from_slice(b"}\0");
        assert_eq!(next_message(&mut pending).unwrap().unwrap(), b"{\"id\":2}");
        assert!(pending.is_empty());
        let mut huge = vec![b'x'; MOST_MESSAGE + 1];
        assert!(next_message(&mut huge).is_err());
    }

    /// A stand-in for the browser on two pipes: a reply, an event, and the reply that counts.
    #[test]
    fn a_reply_is_found_among_events_and_other_replies() {
        let (to_read, to_write) = pipe().unwrap();
        let (from_read, from_write) = pipe().unwrap();
        let child = Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        let mut r = Running { child, to: File::from(to_write), from: File::from(from_read), next_id: 7, last_used: Instant::now(), keep: Vec::new(), _profile: Profile::create().unwrap() };
        let mut feed = File::from(from_write);
        std::io::Write::write_all(
            &mut feed,
            b"{\"method\":\"Page.loadEventFired\",\"params\":{}}\0{\"id\":3,\"result\":{}}\0{\"id\":7,\"result\":{\"v\":1}}\0",
        )
        .unwrap();
        let id = r.send("Target.createTarget", json!({}), None).unwrap();
        assert_eq!(id, 7);
        let mut sent = [0u8; 256];
        let n = File::from(to_read).read(&mut sent).unwrap();
        assert!(String::from_utf8_lossy(&sent[..n]).contains("Target.createTarget"));
        assert_eq!(r.reply(7, Instant::now() + Duration::from_secs(2), &mut Vec::new()).unwrap()["v"], 1);
        // Nothing more is said: the wait ends at the deadline instead of hanging.
        let late = r.reply(8, Instant::now() + Duration::from_millis(100), &mut Vec::new()).unwrap_err();
        assert!(late.contains("too long"), "{late}");
    }

    #[test]
    fn a_descriptor_above_4_does_not_reach_the_browser_and_3_and_4_do() {
        use std::io::Read as _;
        // SAFETY: duplicates a descriptor this test owns, with close-on-exec off, high up.
        let loose = unsafe { libc::fcntl(File::open("/dev/null").unwrap().as_raw_fd(), libc::F_DUPFD, 20) };
        assert!(loose >= 20);
        let mut command = Command::new("sh");
        command.args(["-c", "ls /proc/self/fd"]).stdout(Stdio::piped());
        // SAFETY: the same calls `start` makes between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // Stand-ins for the pipe ends the real start puts on 3 and 4.
                if libc::dup2(0, 3) < 0 || libc::dup2(0, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                mark_cloexec_from_5()
            });
        }
        let mut out = String::new();
        command.spawn().unwrap().stdout.take().unwrap().read_to_string(&mut out).unwrap();
        let open: Vec<&str> = out.split_whitespace().collect();
        assert!(!open.contains(&loose.to_string().as_str()), "fd {loose} reached the child: {open:?}");
        assert!(open.contains(&"3") && open.contains(&"4"), "{open:?}");
        // SAFETY: closes the descriptor made above.
        unsafe { libc::close(loose) };
        let src = include_str!("headless.rs").split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("mark_cloexec_from_5()?;"), "the start does it after the dup2s");
        assert!(src.find("libc::dup2(b, 4)").unwrap() < src.find("mark_cloexec_from_5()?;").unwrap());
    }

    #[test]
    fn ending_the_browser_ends_its_whole_group_before_the_profile_goes() {
        use std::io::BufRead as _;
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30 & echo $!; wait"])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let grandchild: i32 = line.trim().parse().unwrap();
        end_group(&mut child);
        // Gone, or a zombie waiting for whoever adopted it: either way it is not running.
        let state = std::fs::read_to_string(format!("/proc/{grandchild}/stat")).ok().and_then(|s| s.rsplit(')').next().map(|r| r.trim().chars().next().unwrap_or('?')));
        assert!(matches!(state, None | Some('Z')), "a member of the browser's group survived: {state:?}");
        // The order is in the code: the group ends in `drop`, and the profile is a field, dropped after.
        let src = include_str!("headless.rs").split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("end_group(&mut self.child);"));
        assert!(src.find("keep: Vec<String>,").unwrap() < src.find("_profile: Profile,").unwrap(), "the profile is dropped last");
        assert!(src.contains(".process_group(0)") && src.contains("walled_dying_with_parent"));
    }

    #[test]
    fn an_already_reaped_leader_is_not_signalled_as_a_group() {
        let mut gone = Command::new("true").process_group(0).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let pid = gone.id() as libc::pid_t;
        assert!(leader_unreaped(pid), "a finished but unreaped child still holds its number");
        assert!(gone.try_wait().unwrap().is_some());
        assert!(!leader_unreaped(pid), "once reaped it is not ours to signal");
        end_group(&mut gone); // must not signal the group, and must not hang
        let mut live = Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        assert!(leader_unreaped(live.id() as libc::pid_t));
        end_group(&mut live);
    }

    #[test]
    fn stale_profiles_of_dead_shells_are_swept_and_nothing_else() {
        let base = std::env::temp_dir().join(format!("yantrik-sweep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mut gone = Command::new("true").spawn().unwrap();
        let dead = gone.id();
        gone.wait().unwrap();
        let mut live = Command::new("sleep").arg("30").spawn().unwrap();
        let make = |name: String| {
            std::fs::create_dir_all(base.join(&name)).unwrap();
            base.join(name)
        };
        let stale = make(format!("{PROFILE_PREFIX}{dead}-123-0"));
        let alive = make(format!("{PROFILE_PREFIX}{}-123-0", live.id()));
        let ours = make(format!("{PROFILE_PREFIX}{}-123-0", std::process::id()));
        let odd = make(format!("{PROFILE_PREFIX}notapid-123-0"));
        let other = make("somebody-elses-folder".to_string());
        let link = base.join(format!("{PROFILE_PREFIX}{dead}-123-1"));
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert_eq!(sweep_stale(&base), 1);
        assert!(!stale.exists(), "a dead shell's profile goes");
        assert!(alive.exists() && ours.exists() && odd.exists() && other.exists(), "live, ours, unparsable and foreign stay");
        assert!(link.symlink_metadata().is_ok(), "a link is left alone");
        let _ = live.kill();
        let _ = live.wait();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_missing_browser_is_an_error_and_not_a_hang() {
        // `start` needs a Chromium; where there is none it says so and keeps nothing.
        if browser_binary().is_err() {
            let err = start().err().unwrap();
            assert!(err.starts_with("Error:"), "{err}");
        }
    }
}
