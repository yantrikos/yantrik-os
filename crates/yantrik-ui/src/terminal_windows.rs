//! A Mind's own Terminal windows (#1742, section 3).
//!
//! `open_app terminal` from a Mind used to focus the person's window (the shell enforces one
//! window per app) and the Mind worked in a tab inside it. Now it starts a **new** Terminal window,
//! a second process of its own: its own files (`$YANTRIK_HOME`), its own instance
//! (`$YANTRIK_PROFILE` = `i<N>`, so the socket is `app-terminal.i<N>.sock`) and its own name,
//! `terminal#N`, which `yos ls` lists and `describe` and `act` take. The person's window, tabs,
//! panes and focus are never touched. The window knows whose it is from a file left in its state
//! folder (`apps/terminal/src/window.rs`), and refuses every other Mind; the person's window
//! refuses every Mind.
//!
//! This file is what the shell decides: the names, which number a Mind's window is, whether it
//! has one already, and what the new process is started with.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The app a Mind gets its own window of.
pub const APP: &str = "terminal";

/// The refusal for a Mind that asks for its own window without a token the shell believed.
pub const NO_TOKEN_REFUSAL: &str = "A Terminal window of your own needs an agent token; this call carried none that the shell believed. The person's Terminal is theirs and is not yours to open or drive.";

/// The first number a Mind's window has: 1 is the person's.
pub const FIRST: u32 = yantrik_shell_core::seats::FIRST_INSTANCE;

/// The id a window is launched, registered and answers under: `terminal.i2`.
pub fn app_id(n: u32) -> String {
    format!("{APP}.i{n}")
}

/// The name a Mind reads and passes: `terminal#2`.
pub fn name(n: u32) -> String {
    format!("{APP}#{n}")
}

/// The number in `terminal#2`, or `None` for anything else (`terminal`, `terminal#1`, `terminal#x`).
pub fn parse(name: &str) -> Option<u32> {
    let digits = name.trim().strip_prefix(APP)?.strip_prefix('#')?;
    // The one rule everywhere a window is named lives in the shell core.
    yantrik_shell_core::seats::window_number(digits)
}

/// The number of the window `app_id` (`terminal.i2`) is, if it is a Mind's.
pub fn number_of(app_id: &str) -> Option<u32> {
    yantrik_shell_core::seats::instance_number(app_id, APP)
}

/// The highest window number given out (the name `terminal#N` takes up to four digits).
const MOST: u32 = 9999;

/// What `open_app terminal` does for a Mind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// It has a window already, still open: that one, not another.
    Reuse(u32),
    /// A new window, with this number.
    Start(u32),
    /// Every number is in use: no window is opened.
    Full,
}

/// One window the shell started.
struct Started {
    n: u32,
    /// The Mind it is for (`agent:<id>`), and a digest of the token the window was given: the
    /// window admits by its token, so a window is reused only for the same token (a re-attached
    /// agent with a new token is not handed a window that refuses it).
    mind: String,
    token: String,
    home: PathBuf,
    /// The pid `spawn_launch` got from its own child for this window, set by [`pin`]. The one pid
    /// the window is checked against: never taken from a registry move or a report file.
    pid: Option<u32>,
}

#[derive(Default)]
struct Windows {
    /// The last number given; numbers are not reused while the shell lives, so a name never
    /// means two windows.
    last: u32,
    started: Vec<Started>,
}

static WINDOWS: Mutex<Option<Windows>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Windows) -> T) -> T {
    let mut guard = WINDOWS.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(Windows::default))
}

/// A digest of a token, so the registry never holds one.
pub fn fingerprint(token: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Which window `mind` gets: the one it has if the shell's own child for it is still alive
/// (`own(n, pinned_pid)`, given the pid pinned under the lock `plan` already holds, so `own` must
/// never take `WINDOWS`) and it was started with this very token, else a new one. A window is the process the
/// shell started, never whatever holds its number: a socket file at an old number, or a process
/// the shell did not start, is never `Reuse`. A new number skips every number that is `taken`
/// (a socket file, or any process answering: after a restart of the shell the numbers start again
/// and an old window may still answer on its number) as well as every one `own` says is alive.
/// Decided and recorded together, so two calls in one instant are two numbers.
pub fn plan(mind: &str, token: &str, root: &Path, own: impl Fn(u32, Option<u32>) -> bool, taken: impl Fn(u32) -> bool) -> Plan {
    let digest = fingerprint(token);
    with(|w| {
        if let Some(s) = w.started.iter().find(|s| s.mind == mind && s.token == digest && own(s.n, s.pid)) {
            return Plan::Reuse(s.n);
        }
        let mut n = w.last.max(FIRST - 1) + 1;
        while n <= MOST && (own(n, w.started.iter().find(|s| s.n == n).and_then(|s| s.pid)) || taken(n)) {
            n += 1;
        }
        if n > MOST {
            return Plan::Full;
        }
        w.last = n;
        w.started.retain(|s| s.n != n);
        w.started.push(Started { n, mind: mind.to_string(), token: digest, home: home_of(root, n), pid: None });
        Plan::Start(n)
    })
}

/// The folder window `n` keeps its files under: its own, so it never reads or writes the person's.
pub fn home_of(root: &Path, n: u32) -> PathBuf {
    root.join(n.to_string())
}

/// What the new process is started with, for the window `app_id` if it is one the shell planned:
/// its own files and its own instance, so it is a second window and not the person's.
pub fn env_for(app_id: &str) -> Vec<(&'static str, String)> {
    let Some(n) = number_of(app_id) else { return Vec::new() };
    let Some(home) = with(|w| w.started.iter().find(|s| s.n == n).map(|s| s.home.clone())) else {
        return Vec::new();
    };
    vec![("YANTRIK_HOME", home.display().to_string()), ("YANTRIK_PROFILE", format!("i{n}"))]
}

/// Where the shell leaves a window the Mind it is for, before it starts it. The layout is
/// `Paths::under` (`<home>/state/yantrik/terminal`), pinned by a test in the Terminal.
pub fn window_file(home: &Path) -> PathBuf {
    home.join("state").join("yantrik").join(APP).join("window.json")
}

/// Leave the window its number and its Mind's token, readable by this account only. Read once by
/// the window and removed.
pub fn leave(home: &Path, n: u32, token: &str) -> std::io::Result<()> {
    use std::io::Write;
    let file = window_file(home);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(&file);
    let text = serde_json::json!({ "instance": n, "token": token }).to_string();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?;
        f.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::File::create(&file)?.write_all(text.as_bytes())
    }
}

/// Why a Mind's window is not opened without a private runtime folder.
pub const NO_PRIVATE_FOLDER: &str = "A Terminal window of your own is not opened: this session has no private runtime folder \
    ($XDG_RUNTIME_DIR) to keep its files and your token in, and the shell will not use a shared folder like /tmp for that. Nothing was started.";

/// Who we are: the account the folders must belong to.
fn me() -> u32 {
    unsafe { libc::geteuid() }
}

/// `path` is a real folder (not a symlink, not a file) owned by `uid`.
pub fn check_folder(path: &Path, uid: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symbolic link", path.display()));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    if meta.uid() != uid {
        return Err(format!("{} belongs to another account", path.display()));
    }
    Ok(())
}

/// The folder the Mind windows keep their files in: `yantrik-mind-terminals` in this session's
/// runtime folder (`$XDG_RUNTIME_DIR`), created 0700 and checked to be this account's and no
/// symlink. Without such a folder there is no root and no window: never `/tmp`.
pub fn root() -> Result<PathBuf, String> {
    root_in(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), me())
}

/// [`root`] for a given runtime folder and account.
pub fn root_in(runtime: Option<PathBuf>, uid: u32) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let base = runtime.filter(|p| p.is_absolute()).ok_or(NO_PRIVATE_FOLDER)?;
    check_folder(&base, uid).map_err(|why| format!("{NO_PRIVATE_FOLDER} ({why})"))?;
    {
        use std::os::unix::fs::MetadataExt;
        let mode = std::fs::metadata(&base).map(|m| m.mode()).unwrap_or(0o777);
        if mode & 0o022 != 0 {
            return Err(format!("{NO_PRIVATE_FOLDER} ({} can be written by other accounts)", base.display()));
        }
    }
    let root = base.join("yantrik-mind-terminals");
    match std::fs::symlink_metadata(&root) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&root)
                .map_err(|e| format!("Could not prepare a Terminal window of your own: {e}"))?;
        }
        Err(e) => return Err(format!("Could not prepare a Terminal window of your own: {e}")),
    }
    check_folder(&root, uid).map_err(|why| format!("Not opening a Terminal window of your own: {why}. Nothing was started."))?;
    // Ours, and nobody else's to enter, whatever it was made with.
    let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    Ok(root)
}

/// Make window `n`'s folder, fresh: an earlier window's folder (its settings, layout, history) is
/// removed first, and the window is not opened if that cannot be done. Checked before and after:
/// the root and the folder are this account's and no symlink.
pub fn prepare(root: &Path, n: u32, uid: u32) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let refuse = |why: String| format!("Not opening a Terminal window of your own: {why}. Nothing was started.");
    check_folder(root, uid).map_err(&refuse)?;
    let home = home_of(root, n);
    match std::fs::symlink_metadata(&home) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(refuse(format!("{} is a symbolic link", home.display()))),
        Ok(meta) if meta.is_dir() => {
            check_folder(&home, uid).map_err(&refuse)?;
            std::fs::remove_dir_all(&home).map_err(|e| refuse(format!("the folder of an earlier window ({}) could not be removed: {e}", home.display())))?;
        }
        Ok(_) => std::fs::remove_file(&home).map_err(|e| refuse(format!("{} could not be removed: {e}", home.display())))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(refuse(format!("{}: {e}", home.display()))),
    }
    std::fs::DirBuilder::new().mode(0o700).create(&home).map_err(|e| refuse(format!("{}: {e}", home.display())))?;
    check_folder(&home, uid).map_err(&refuse)?;
    Ok(home)
}

/// The answer's note: what the Mind has and how to reach it.
pub fn note(n: u32, reused: bool) -> String {
    let lead = if reused { "You already have this Terminal window open: not another." } else { "A new Terminal window of your own." };
    format!(
        "{lead} Its name is `{}`: `describe {0}` reads it and `act {0} <action>` drives it (`send_input`, `new_tab`, `set_layout`...; `run` too when you name `{0}`: a plain `terminal` `run` stays your own terminal). \
         It is not the person's Terminal, which you do not act on, and the person's windows, tabs and panes were not touched.",
        name(n)
    )
}

/// Whether anything has a socket file for the Mind window number `n`. Says nothing of who: it
/// only makes a new window skip the number.
pub fn answers(n: u32) -> bool {
    yantrik_app_runtime::control::running_apps().iter().any(|id| *id == app_id(n))
}

/// Pin the pid the shell's own spawn got for window `n`. Only `spawn_launch` calls this, with the
/// pid of the child it just started.
pub fn pin(n: u32, pid: u32) {
    with(|w| {
        if let Some(s) = w.started.iter_mut().find(|s| s.n == n) {
            s.pid = Some(pid);
        }
    });
}

/// Unpin window `n`: its child is exiting (called before the child is reaped, so its pid cannot
/// have been reused yet).
pub fn unpin(n: u32) {
    with(|w| {
        if let Some(s) = w.started.iter_mut().find(|s| s.n == n) {
            s.pid = None;
        }
    });
}

/// The pinned pid for window `n` while the registry's live record for it names the very same pid
/// and `alive` says it lives. Anything else is "not up".
pub fn pinned_up(n: u32, registry_pid: impl Fn(&str) -> Option<u32>, alive: impl Fn(u32) -> bool) -> Option<u32> {
    let pinned = with(|w| w.started.iter().find(|s| s.n == n).and_then(|s| s.pid))?;
    up_given(n, Some(pinned), registry_pid, alive)
}

/// [`pinned_up`] for a pinned pid the caller already has: takes no lock, so `plan` can use it
/// while it holds `WINDOWS`.
pub fn up_given(n: u32, pinned: Option<u32>, registry_pid: impl Fn(&str) -> Option<u32>, alive: impl Fn(u32) -> bool) -> Option<u32> {
    let pinned = pinned?;
    (registry_pid(&app_id(n)) == Some(pinned) && alive(pinned)).then_some(pinned)
}

/// The real, lock-free (of `WINDOWS`) check `plan` is given: the registry's live pid for window
/// `n` is the pinned pid and `/proc/<pid>` exists.
pub fn own_child_alive_given(n: u32, pinned: Option<u32>) -> bool {
    up_given(n, pinned, crate::running::live_pid_of, |p| std::path::Path::new(&format!("/proc/{p}")).exists()).is_some()
}

/// The pid of the process the shell started for window `n`, while it is alive: the pid pinned at
/// spawn, confirmed by the shell's registry and a fresh look at `/proc` (never the short-lived
/// liveness cache). A bare socket file, a process the shell did not start, or a registry record
/// that names another pid is never it.
pub fn child_pid(n: u32) -> Option<u32> {
    pinned_up(n, crate::running::live_pid_of, |p| std::path::Path::new(&format!("/proc/{p}")).exists())
}

/// Whether the shell's own child for window `n` is alive.
pub fn own_child_alive(n: u32) -> bool {
    child_pid(n).is_some()
}

/// The parent of `pid`, from `/proc/<pid>/stat` (the field after the `)` that ends the name).
pub fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit_once(')')?.1;
    after.split_whitespace().nth(1)?.parse().ok()
}

/// Whether `pid` is `root` or one of its descendants, walking parents with `parent_of`.
pub fn descends_from(pid: u32, root: u32, parent_of: &dyn Fn(u32) -> Option<u32>) -> bool {
    let mut at = pid;
    for _ in 0..64 {
        if at == root {
            return true;
        }
        match parent_of(at) {
            Some(up) if up > 1 && up != at => at = up,
            _ => return false,
        }
    }
    false
}

/// Whether the process the kernel says is on the other end (`peer`, from `SO_PEERCRED`) is the
/// shell's recorded child `child` or a descendant of it (the child is `bwrap`; the Terminal is its
/// child). No peer, no child, or any other process: not the window.
pub fn is_the_window(peer: Option<i32>, child: Option<u32>, parent_of: &dyn Fn(u32) -> Option<u32>) -> bool {
    match (peer.filter(|p| *p > 0), child) {
        (Some(peer), Some(child)) => descends_from(peer as u32, child, parent_of),
        _ => false,
    }
}

/// What a Mind is told, and what is logged, when the process answering at a window's number is not
/// the one the shell started.
pub fn not_the_shells_window(n: u32) -> String {
    format!("`{}` is not the window the shell started: another process holds that number, so nothing was sent to it.", name(n))
}

/// The windows the shell started for Minds, still alive, as `[{name, pid}]`.
pub fn for_describe() -> serde_json::Value {
    let numbers: Vec<u32> = with(|w| w.started.iter().map(|s| s.n).collect());
    serde_json::Value::Array(
        numbers.into_iter().filter_map(|n| child_pid(n).map(|pid| serde_json::json!({ "name": name(n), "pid": pid }))).collect(),
    )
}

/// Why a planned window did not open when its process handed over and exited.
pub fn held_by_another(n: u32) -> String {
    format!("Window number {n} is held by a process the shell did not start, so no Terminal window was opened. Nothing was started for you.")
}

/// Why a planned window did not open when its process exited cleanly at once, with nothing handed over.
pub fn closed_too_soon(n: u32) -> String {
    format!("Terminal window number {n} closed before it could be used, so no Terminal window was opened. Nothing was started for you.")
}

/// The number in a window's socket file name (`app-terminal.i2.sock`), or `None` for any other path.
pub fn number_in_socket(path: &str) -> Option<u32> {
    let file = Path::new(path).file_name()?.to_str()?;
    let id = file.strip_prefix("app-")?.strip_suffix(".sock")?;
    number_of(id)
}

/// Check the peer of `stream`, connected to window `n`'s socket, against the shell's own child.
/// `Err` is the sentence; the window's name is forgotten (the shell no longer treats it as its own).
pub fn check_peer(n: u32, stream: &std::os::unix::net::UnixStream) -> Result<(), String> {
    let peer = yantrik_ipc_transport::owner::peer_of(stream).map(|p| p.pid);
    if is_the_window(peer, child_pid(n), &parent_of) {
        return Ok(());
    }
    forget(n);
    Err(not_the_shells_window(n))
}

/// Forget window `n`: it is not reused, and its token is removed.
pub fn forget(n: u32) {
    forget_token(&app_id(n));
    with(|w| w.started.retain(|s| s.n != n));
}

/// Connect to window `n`'s socket by `deadline`, and refuse (sending nothing) unless the process
/// answering is the shell's own child.
pub fn connect_window(n: u32, deadline: std::time::Instant) -> Result<std::os::unix::net::UnixStream, String> {
    let path = yantrik_ipc_transport::server::socket_dir().join(format!("app-{}.sock", app_id(n)));
    // `connect_by` checks the peer of every Mind window's socket before it hands the stream back.
    crate::ask_window_reading::connect_by(&path.to_string_lossy(), deadline)
}

/// The refusal for a window a Mind may not carry a call to: not its own, not open, or not up. One
/// sentence for all three, so a Mind learns nothing of another Mind's windows. It says "is not
/// open", which `yos-mcp` reads as `NO_TERMINAL_WINDOW`.
pub fn not_open_for_you(window: &str) -> String {
    format!("`{}` is not open for you, so nothing was done. The person's Terminal and other Minds' windows are never acted on through here.", window.trim())
}

/// The window number `window` names when it is one of `mind`'s own, started with this very
/// `token`, and its child is up (`up(n)`). Anything else is [`not_open_for_you`], whatever the
/// reason; the person's `terminal` (and `terminal#1`) never parse as a Mind's number.
pub fn owned_by(window: &str, mind: &str, token: &str, up: impl Fn(u32) -> bool) -> Result<u32, String> {
    let refused = || not_open_for_you(window);
    let n = parse(window).ok_or_else(refused)?;
    let digest = fingerprint(token);
    let mine = with(|w| w.started.iter().any(|s| s.n == n && s.mind == mind && s.token == digest));
    if mine && up(n) { Ok(n) } else { Err(refused()) }
}

/// One `app.describe` or `app.act` on window `n`, sent by the shell from the host namespace: the
/// socket is connected through [`connect_window`], which checks the answering process is the shell's
/// own child with `SO_PEERCRED` where it means something. The Mind never connects, so neither the
/// door nor a peer check across pid namespaces is asked of it. `token` is the Mind's own agent
/// token, verified by the shell for this call; it rides only as the request's `agent_token`, which
/// is how the window names the owner. Blocks: never call it on the UI thread.
pub fn carry(n: u32, method: &str, params: serde_json::Value, token: &str, budget: std::time::Duration) -> Result<serde_json::Value, String> {
    use std::io::Write;
    let deadline = std::time::Instant::now() + budget;
    let mut stream = connect_window(n, deadline).map_err(|_| not_open_for_you(&name(n)))?;
    let mut params = params;
    if let Some(object) = params.as_object_mut() {
        object.insert("agent_token".into(), serde_json::Value::String(token.to_string()));
    }
    let request = yantrik_ipc_transport::RpcRequest::new(method, params, 1);
    let line = serde_json::to_string(&request).map_err(|e| e.to_string())? + "\n";
    stream.set_write_timeout(Some(budget)).map_err(|e| e.to_string())?;
    stream.write_all(line.as_bytes()).map_err(|e| format!("write failed ({e})"))?;
    let reply = crate::ask_window_reading::read_line_by(&stream, crate::ask_window_reading::MOST_REPLY, deadline)
        .map_err(|e| format!("`{}` closed the connection without answering ({e}); the act may or may not have run.", name(n)))?;
    let reply: yantrik_ipc_transport::RpcResponse = serde_json::from_slice(&reply).map_err(|e| format!("bad reply ({e})"))?;
    match reply.error {
        Some(e) => Err(e.message),
        None => Ok(reply.result.unwrap_or(serde_json::Value::Null)),
    }
}

/// What `shell.window_act` / `shell.window_describe` do for the calling Mind: check the window is
/// its own and up, then carry the call to it off the UI thread. `method` is `app.act` or
/// `app.describe`; `params` is what the window gets (the action, its arguments, a grant).
pub fn carry_for_mind(window: &str, method: &'static str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    let (Some(mind), Some(token)) = (crate::mind_view::mind_id_now(), yantrik_app_runtime::control::agent_token()) else {
        return Err(not_open_for_you(window));
    };
    // The shell believes the Mind here, where the call's real caller is known (the shell is in the
    // host namespace), before it connects to anything: a token not believed carries nothing.
    let pid = match (crate::control_agent_terminal::calling_agent(), yantrik_app_runtime::control::caller()) {
        (Some(Ok(_)), Some(who)) if who.pid > 0 => who.pid as u32,
        _ => return Err(not_open_for_you(window)),
    };
    let n = owned_by(window, &mind, &token, |n| own_child_alive(n))?;
    // The window cannot verify this Mind itself (it sees the shell as pid 0), so for as long as the
    // carry is in flight the shell vouches for it from this record. Removed when the work ends, or
    // is dropped unrun, whatever the outcome.
    let flight = begin_carry(n, &token, pid);
    let work = move || {
        let _flight = flight;
        carry(n, method, params, &token, std::time::Duration::from_secs(40)).map(|reply| serde_json::json!({ "window": name(n), "reply": reply }))
    };
    yantrik_app_runtime::control::answer_later(work)
        .map(|()| serde_json::json!({ "answering": "off the UI thread" }))
        .or_else(|work| work())
}

/// One carry in flight to a window: whose Mind it is for, by the digest of its token, and the
/// caller pid the shell itself established for it.
struct Flight {
    id: u64,
    n: u32,
    digest: String,
    pid: u32,
}

static FLIGHTS: Mutex<Vec<Flight>> = Mutex::new(Vec::new());

/// Holds a carry's record for as long as it lives; dropping it removes the record.
pub struct InFlight(u64);

impl Drop for InFlight {
    fn drop(&mut self) {
        FLIGHTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| f.id != self.0);
    }
}

/// Record a carry of `token`'s call to window `n`, made by process `pid` as the shell's own
/// dispatch saw it.
pub fn begin_carry(n: u32, token: &str, pid: u32) -> InFlight {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    FLIGHTS.lock().unwrap_or_else(|e| e.into_inner()).push(Flight { id, n, digest: fingerprint(token), pid });
    InFlight(id)
}

/// The caller pid to check `token` against for a spend that arrived with none to forward: only
/// when it came over window N's own channel (`over_channel`, set by the serving side), from window
/// N's pinned child (`peer`), while a carry to N of this very token is in flight. The pid is the
/// shell's own record of that carry's caller; nothing the window sent names it. `None` otherwise.
pub fn pid_for_spend(over_channel: bool, peer: Option<i32>, token: &str) -> Option<u32> {
    if !over_channel {
        return None;
    }
    let peer = u32::try_from(peer?).ok().filter(|p| *p > 0)?;
    let n = with(|w| w.started.iter().find(|s| s.pid == Some(peer)).map(|s| s.n))?;
    let digest = fingerprint(token);
    FLIGHTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|f| f.n == n && f.digest == digest).map(|f| f.pid)
}

/// Whether the shell's own child for window `n` is alive and is what answers on its socket.
pub fn answers_as_child(n: u32) -> bool {
    own_child_alive(n) && connect_window(n, std::time::Instant::now() + std::time::Duration::from_millis(500)).is_ok()
}

/// `open_app terminal` for a Mind: its own window, started if it has none open, and what to answer.
/// `None` when the caller is not a Mind the shell can name and prove (the person, or a caller with
/// no agent identity): the launch goes the way it always went, to the person's window.
pub fn open_for_mind(catalogue: &[crate::apps::DesktopEntry]) -> Result<Option<serde_json::Value>, String> {
    let (Some(mind), Some(token)) = (crate::mind_view::mind_id_now(), yantrik_app_runtime::control::agent_token()) else {
        return Ok(None);
    };
    let root = root()?;
    let n = match plan(&mind, &token, &root, own_child_alive_given, |n| answers(n)) {
        Plan::Reuse(n) => {
            return Ok(Some(serde_json::json!({
                "launching": APP, "describe_as": name(n), "window": "appeared", "instance": name(n), "note": note(n, true),
            })));
        }
        Plan::Start(n) => n,
        Plan::Full => return Err("Not opening a Terminal window of your own: every window number is in use. Nothing was started.".into()),
    };
    start(n, &token, &root, catalogue)?;
    let answer = serde_json::json!({ "launching": APP, "describe_as": name(n), "instance": name(n), "note": note(n, false) });
    let wait = move || {
        let mut probe = move || look(n);
        let seen = crate::mind_landing::wait_for_window(&mut probe, crate::mind_landing::BUDGET, crate::mind_landing::STEP);
        crate::mind_landing::answer(answer, &name(n), seen)
    };
    yantrik_app_runtime::control::answer_later(wait)
        .map(|()| Some(serde_json::json!({ "answering": "off the UI thread" })))
        .or_else(|wait| wait().map(Some))
}

/// What the wait for window `n` sees now: a failed start refuses; a window is there only when the
/// shell's own child is alive and is what answers on its own socket (a socket file, or a process
/// the shell did not start, is never a window of the Mind's); else nothing yet.
pub fn look(n: u32) -> crate::mind_landing::Seen {
    let id = app_id(n);
    if let Some(failure) = crate::running::last_launch_failure(&id) {
        forget_token(&id);
        return match failure.status.strip_prefix(crate::mind_landing::REFUSED) {
            Some(why) => crate::mind_landing::Seen::Refused(why.to_string()),
            None => crate::mind_landing::Seen::Failed(format!("`{}` exited with {} after {} ms, before it showed a window", failure.binary, failure.status, failure.lived_ms)),
        };
    }
    if !answers_as_child(n) {
        return crate::mind_landing::Seen::Nothing;
    }
    let place = if crate::mind_view::is_mind_view_app(&id) { crate::mind_landing::Place::MindView } else { crate::mind_landing::Place::Desktop };
    crate::mind_landing::Seen::Window(place)
}

/// Remove the token left for window `app_id` if it is one the shell planned: the launch failed or
/// was skipped, so nothing will read it. A no-op for every other app.
pub fn forget_token(app_id: &str) {
    let Some(n) = number_of(app_id) else { return };
    if let Some(home) = with(|w| w.started.iter().find(|s| s.n == n).map(|s| s.home.clone())) {
        let _ = std::fs::remove_file(window_file(&home));
    }
}

/// Start window `n` for the Mind whose token is `token`, through the dock's own launch (the
/// registry, the reaper, Mind View's seat when that is where the Mind's apps go).
fn start(n: u32, token: &str, root: &Path, catalogue: &[crate::apps::DesktopEntry]) -> Result<(), String> {
    let (_, entry) = crate::surfaces::find(APP, catalogue).ok_or("Terminal is not installed on this machine")?;
    let argv = crate::apps::exec_argv(&entry.exec, None);
    let (bin, rest) = argv.split_first().ok_or("Terminal's entry runs nothing")?;
    let args: Vec<&str> = rest.iter().map(String::as_str).collect();
    let home = prepare(root, n, me())?;
    leave(&home, n, token).map_err(|e| format!("Could not prepare a Terminal window of your own: {e}"))?;
    crate::wire::dock::spawn_app_in(&app_id(n), bin, &args, None);
    Ok(())
}

/// Forget everything (tests).
#[cfg(test)]
pub fn reset() {
    *WINDOWS.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The registry is the process's; the tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn names_and_ids_go_both_ways_and_one_is_the_persons() {
        assert_eq!(name(2), "terminal#2");
        assert_eq!(app_id(2), "terminal.i2");
        assert_eq!(parse("terminal#2"), Some(2));
        assert_eq!(parse(" terminal#17 "), Some(17));
        for not in ["terminal", "terminal#1", "terminal#0", "terminal#x", "terminal#", "notes#2", "terminal#2#3", "terminal#-2", "terminal#02", "terminal#002", "terminal#+2", "terminal#12345"] {
            assert_eq!(parse(not), None, "{not}");
        }
        assert_eq!(number_of("terminal.i3"), Some(3));
        for not in ["terminal", "terminal.i1", "terminal.work", "notes.i3", "terminal.i"] {
            assert_eq!(number_of(not), None, "{not}");
        }
    }

    #[test]
    fn a_mind_gets_a_window_of_its_own_numbered_from_two_and_then_the_same_one() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let up = |_: u32| true;
        let none = |_: u32| false;
        let own_up = |_: u32, _: Option<u32>| true;
        let own_none = |_: u32, _: Option<u32>| false;
        assert_eq!(plan("agent:a", "tok-a", root, own_none, none), Plan::Start(2), "the person's is 1 whether open or not");
        assert_eq!(plan("agent:a", "tok-a", root, own_up, up), Plan::Reuse(2), "still open: that one");
        assert_eq!(plan("agent:b", "tok-b", root, own_none, none), Plan::Start(3), "another Mind, another window");
        assert_eq!(plan("agent:a", "tok-a", root, own_none, none), Plan::Start(4), "closed: a new one, and 2 is not given again");
    }

    #[test]
    fn a_window_is_reused_only_for_the_token_it_was_given() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let none = |_: u32| false;
        assert_eq!(plan("agent:a", "tok-1", root, |_, _| false, none), Plan::Start(2));
        assert_eq!(plan("agent:a", "tok-1", root, |n, _| n == 2, |n| n == 2), Plan::Reuse(2));
        // The same agent id, re-attached with another token: the window admits by the old token
        // and would refuse it, so it gets a new window.
        assert_eq!(plan("agent:a", "tok-2", root, |n, _| n == 2, |n| n == 2), Plan::Start(3));
        assert_eq!(plan("agent:a", "tok-2", root, |n, _| n <= 3, |n| n <= 3), Plan::Reuse(3));
    }

    #[test]
    fn at_the_highest_number_a_live_window_is_refused_not_handed_out() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        assert_eq!(plan("agent:a", "tok-a", root, |_, _| true, |_| true), Plan::Full);
        assert_eq!(plan("agent:a", "tok-a", root, |n, _| n < 9999, |n| n < 9999), Plan::Start(9999));
    }

    #[test]
    fn a_runtime_folder_others_can_write_is_no_private_folder() {
        use std::os::unix::fs::PermissionsExt;
        let run = scratch("open");
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o770)).unwrap();
        assert!(root_in(Some(run.clone()), me()).unwrap_err().contains("written by other accounts"));
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o702)).unwrap();
        assert!(root_in(Some(run.clone()), me()).is_err());
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(root_in(Some(run.clone()), me()).is_ok());
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn a_launch_that_failed_or_was_skipped_leaves_no_token() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let run = scratch("forget");
        let root = root_in(Some(run.clone()), me()).unwrap();
        let Plan::Start(n) = plan("agent:a", "tok-a", &root, |_, _| false, |_| false) else { panic!() };
        let home = prepare(&root, n, me()).unwrap();
        leave(&home, n, "tok-a").unwrap();
        assert!(window_file(&home).exists());
        forget_token("notes");
        forget_token("terminal.i77");
        assert!(window_file(&home).exists(), "other apps and unplanned windows are not touched");
        forget_token(&app_id(n));
        assert!(!window_file(&home).exists());
        forget_token(&app_id(n));
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn a_number_whose_socket_still_answers_is_never_given_out() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        // The shell restarted (the registry is empty) while the windows 2 and 3 of the last
        // session still answer: B is not told `terminal#2`.
        assert_eq!(plan("agent:b", "tok-b", root, |_, _| false, |n| n == 2 || n == 3), Plan::Start(4));
        let env: HashMap<_, _> = env_for(&app_id(4)).into_iter().collect();
        assert_eq!(env["YANTRIK_PROFILE"], "i4");
    }

    #[test]
    fn the_new_process_is_a_second_instance_on_files_of_its_own() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let Plan::Start(n) = plan("agent:a", "tok-a", root, |_, _| false, |_| false) else { panic!() };
        let env: HashMap<_, _> = env_for(&app_id(n)).into_iter().collect();
        assert_eq!(env["YANTRIK_PROFILE"], "i2");
        assert_eq!(env["YANTRIK_HOME"], "/run/user/1000/yantrik-mind-terminals/2");
        assert!(env_for("terminal").is_empty(), "the person's is started as it always was");
        assert!(env_for("notes").is_empty());
        assert!(env_for("terminal.i77").is_empty(), "and one the shell did not plan is not given a home");
    }

    fn scratch(tag: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("yantrik-tw-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    fn without_a_private_runtime_folder_no_window_is_opened_and_tmp_is_never_used() {
        let uid = me();
        for runtime in [None, Some(PathBuf::from("relative/run")), Some(PathBuf::from("/nonexistent-yantrik-runtime"))] {
            let why = root_in(runtime.clone(), uid).unwrap_err();
            assert!(why.contains("no private runtime folder"), "{runtime:?}: {why}");
        }
        assert!(!std::env::temp_dir().join("yantrik-mind-terminals").exists() || std::env::var_os("XDG_RUNTIME_DIR").is_some());
    }

    #[test]
    fn the_root_is_made_0700_and_must_be_this_accounts_and_no_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let run = scratch("root");
        let root = root_in(Some(run.clone()), me()).unwrap();
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(root_in(Some(run.clone()), me()).unwrap(), root, "and again");
        // Another account's root (as far as this process can tell: it asks for a different uid).
        let why = root_in(Some(run.clone()), me() + 1).unwrap_err();
        assert!(why.contains("belongs to another account"), "{why}");
        // A root that is a symlink to somewhere else.
        let elsewhere = scratch("elsewhere");
        let run2 = scratch("root2");
        std::os::unix::fs::symlink(&elsewhere, run2.join("yantrik-mind-terminals")).unwrap();
        assert!(root_in(Some(run2.clone()), me()).unwrap_err().contains("symbolic link"));
        // A runtime folder that is itself a symlink is no private folder.
        let link = std::env::temp_dir().join(format!("yantrik-tw-link-{}", std::process::id()));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&run, &link).unwrap();
        assert!(root_in(Some(link.clone()), me()).unwrap_err().contains("symbolic link"));
        for d in [&run, &run2, &elsewhere] {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_file(link);
    }

    #[test]
    fn a_symlinked_window_folder_is_refused_and_not_followed() {
        let run = scratch("link");
        let root = root_in(Some(run.clone()), me()).unwrap();
        let elsewhere = scratch("target");
        std::fs::write(elsewhere.join("keep"), "x").unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("2")).unwrap();
        let why = prepare(&root, 2, me()).unwrap_err();
        assert!(why.contains("symbolic link") && why.contains("Nothing was started"), "{why}");
        assert!(elsewhere.join("keep").exists(), "what it pointed at is untouched");
        // A root that is another account's is refused the same way.
        assert!(prepare(&root, 3, me() + 1).unwrap_err().contains("another account"));
        let _ = std::fs::remove_dir_all(&run);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    #[test]
    fn a_window_folder_left_by_an_earlier_window_is_cleared_before_launch() {
        use std::os::unix::fs::PermissionsExt;
        let run = scratch("dirty");
        let root = root_in(Some(run.clone()), me()).unwrap();
        let old = home_of(&root, 2);
        std::fs::create_dir_all(old.join("config").join("kept")).unwrap();
        std::fs::write(old.join("config").join("kept").join("settings.json"), "{\"saved\":1}").unwrap();
        std::fs::create_dir_all(old.join("data").join("kept")).unwrap();
        std::fs::write(old.join("data").join("kept").join("history"), "rm -rf x\n").unwrap();
        let home = prepare(&root, 2, me()).unwrap();
        assert_eq!(home, old);
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0, "nothing of the earlier window is left");
        assert_eq!(std::fs::metadata(&home).unwrap().permissions().mode() & 0o777, 0o700);
        leave(&home, 2, "tok").unwrap();
        assert!(window_file(&home).exists());
        // A file where the folder goes is cleared too.
        let _ = std::fs::remove_dir_all(&home);
        std::fs::write(&home, "in the way").unwrap();
        assert!(prepare(&root, 2, me()).unwrap().is_dir());
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn the_window_is_left_its_token_privately_and_once() {
        let dir = std::env::temp_dir().join(format!("yantrik-terminal-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        leave(&dir, 5, "tok-x").unwrap();
        let file = window_file(&dir);
        let said: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((said["instance"].as_u64(), said["token"].as_str()), (Some(5), Some("tok-x")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        leave(&dir, 6, "tok-y").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("tok-y"), "a second leave replaces the first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_note_names_the_window_and_says_the_persons_was_not_touched() {
        let said = note(3, false);
        assert!(said.contains("terminal#3") && said.contains("describe terminal#3") && said.contains("act terminal#3"), "{said}");
        assert!(said.contains("not the person's") && said.contains("not touched"), "{said}");
        assert!(note(3, true).contains("already"));
    }

    #[test]
    fn a_socket_file_at_a_minds_old_number_is_never_reused_only_skipped() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        assert_eq!(plan("agent:a", "tok-a", root, |_, _| false, |_| false), Plan::Start(2));
        // A's window closed; a squatter's socket file (or process) answers at 2. The shell's own
        // child for 2 is gone, so it is not `Reuse(2)`: a new window, and 2 is skipped for good.
        assert_eq!(plan("agent:a", "tok-a", root, |_, _| false, |n| n == 2), Plan::Start(3));
        // Only the shell's own live child makes a window reusable.
        assert_eq!(plan("agent:a", "tok-a", root, |n, _| n == 3, |n| n == 2 || n == 3), Plan::Reuse(3));
        // And the squatter's number is skipped for a new window as well.
        reset();
        assert_eq!(plan("agent:b", "tok-b", root, |_, _| false, |n| n == 2), Plan::Start(3));
    }

    #[test]
    fn a_peer_is_the_window_only_when_it_is_the_recorded_child_or_below_it() {
        // 100 (bwrap, the recorded child) -> 101 (the Terminal) -> 102 (its shell); 900 is a squatter.
        let parents = |pid: u32| match pid {
            101 => Some(100),
            102 => Some(101),
            100 => Some(50),
            900 => Some(50),
            50 => Some(1),
            _ => None,
        };
        assert!(is_the_window(Some(100), Some(100), &parents), "the child itself");
        assert!(is_the_window(Some(101), Some(100), &parents), "the Terminal under bwrap");
        assert!(is_the_window(Some(102), Some(100), &parents));
        assert!(!is_the_window(Some(900), Some(100), &parents), "a process that is not the child");
        assert!(!is_the_window(Some(50), Some(100), &parents), "the child's parent is not below it");
        assert!(!is_the_window(Some(101), None, &parents), "no child of the shell's: no window");
        assert!(!is_the_window(None, Some(100), &parents), "no peer");
        assert!(!is_the_window(Some(0), Some(0), &parents));
    }

    #[test]
    fn a_window_socket_is_named_by_its_file() {
        assert_eq!(number_in_socket("/run/user/1000/yantrik/app-terminal.i7.sock"), Some(7));
        for not in ["/run/x/app-terminal.sock", "/run/x/app-terminal.i1.sock", "/run/x/app-notes.i2.sock", "/run/x/terminal.i2.sock", "/run/x/app-terminal.i02.sock"] {
            assert_eq!(number_in_socket(not), None, "{not}");
        }
    }

    /// A listener of a squatter's own, at the window's socket file, is never written to: the
    /// connect gets the sentence and not one byte goes out (the shell has no child for the number).
    #[test]
    fn a_listener_at_a_windows_socket_gets_no_bytes_from_the_shell() {
        use std::io::Read;
        use std::os::unix::net::UnixListener;
        let dir = scratch("squat");
        let path = dir.join("app-terminal.i7.sock");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(false).unwrap();
        let stream = crate::ask_window_reading::connect_by(path.to_str().unwrap(), std::time::Instant::now() + std::time::Duration::from_secs(2));
        let why = stream.map(|_| ()).unwrap_err();
        assert!(why.contains("not the window the shell started"), "{why}");
        let (mut seen, _) = listener.accept().unwrap();
        seen.set_read_timeout(Some(std::time::Duration::from_millis(300))).unwrap();
        let mut got = Vec::new();
        let _ = seen.read_to_end(&mut got);
        assert!(got.is_empty(), "nothing was written to the squatter: {got:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A window that handed over to a process the shell did not start is a failed start, and the
    /// wait refuses it, whatever answers on the number.
    #[test]
    fn a_failed_start_is_refused_by_the_wait_and_a_bare_socket_is_no_window() {
        use crate::mind_landing::Seen;
        let n = 8801;
        assert_eq!(look(n), Seen::Nothing, "no child, no failure: nothing yet");
        crate::running::mark_launch_failed(&app_id(n), "yantrik-terminal", &format!("{}{}", crate::mind_landing::REFUSED, held_by_another(n)), 120);
        let Seen::Refused(why) = look(n) else { panic!("a refusal") };
        assert!(why.contains("held by a process the shell did not start"), "{why}");
        crate::running::clear_launch_failure(&app_id(n));
        assert_eq!(look(n), Seen::Nothing);
    }

    #[test]
    fn a_handover_failure_forgets_the_window_so_the_next_open_is_a_start() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let Plan::Start(n) = plan("agent:a", "tok-a", root, |_, _| false, |_| false) else { panic!() };
        pin(n, 4242);
        let own = |k: u32, p: Option<u32>| up_given(k, p, |_| Some(4242), |_| true).is_some();
        assert_eq!(plan("agent:a", "tok-a", root, own, |_| false), Plan::Reuse(n), "pinned and up is a Reuse, so the forget below is what the test pins");
        forget(n);
        assert_eq!(plan("agent:a", "tok-a", root, own, |_| false), Plan::Start(n + 1), "never Reuse after a failed start");
    }

    #[test]
    fn a_registry_pid_that_differs_from_the_pinned_spawn_pid_is_not_up() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let Plan::Start(n) = plan("agent:a", "tok-a", root, |_, _| false, |_| false) else { panic!() };
        let id = app_id(n);
        assert_eq!(pinned_up(n, |_| Some(500), |_| true), None, "nothing pinned yet");
        pin(n, 500);
        assert_eq!(pinned_up(n, |i| (i == id).then_some(500), |_| true), Some(500));
        assert_eq!(pinned_up(n, |_| Some(777), |_| true), None, "a moved record is not the child");
        assert_eq!(pinned_up(n, |_| None, |_| true), None, "no record");
        assert_eq!(pinned_up(n, |_| Some(500), |_| false), None, "dead");
        // check_peer on a real pair: this process is not under pid 500, and the record is not up.
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(check_peer(n, &a).is_err());
    }

    #[test]
    fn the_persons_terminal_open_and_a_minds_window_exiting_gives_start_not_reuse() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let Plan::Start(n) = plan("agent:a", "tok-a", root, |_, _| false, |_| false) else { panic!() };
        pin(n, 500);
        // The window exits: unpinned before the reap. The person's Terminal (pid 900) is alive.
        unpin(n);
        let own = |k: u32, p: Option<u32>| up_given(k, p, |_| Some(900), |_| true).is_some();
        assert_eq!(plan("agent:a", "tok-a", root, own, |_| false), Plan::Start(n + 1));
    }

    /// The real check on the real `WINDOWS` lock: a deadlock fails here instead of hanging CI
    /// (on `0cb1e782` `plan` re-locked `WINDOWS` through `own_child_alive` and never returned).
    #[test]
    fn plan_with_the_real_own_check_does_not_deadlock() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let root = Path::new("/run/user/1000/yantrik-mind-terminals");
            let first = plan("agent:a", "tok-a", root, own_child_alive_given, |_| false);
            let second = plan("agent:b", "tok-b", root, own_child_alive_given, |_| false);
            pin(2, std::process::id());
            let third = plan("agent:a", "tok-a", root, own_child_alive_given, |_| false);
            let _ = tx.send((first, second, third));
        });
        let (first, second, third) = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("plan deadlocked on WINDOWS");
        assert_eq!((first, second), (Plan::Start(2), Plan::Start(3)));
        // Pinned to this process but not in the shell's registry: not up, so a new window.
        assert_eq!(third, Plan::Start(4));
    }

    // Round 13: a Mind's calls to its own window are carried by the shell.

    fn started(n: u32, mind: &str, token: &str) {
        with(|w| {
            w.started.push(Started { n, mind: mind.into(), token: fingerprint(token), home: PathBuf::from("/nonexistent"), pid: Some(1) });
        });
    }

    #[test]
    fn a_mind_may_act_on_its_own_window() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        started(3, "agent:a", "tok-a");
        assert_eq!(owned_by("terminal#3", "agent:a", "tok-a", |_| true), Ok(3));
    }

    #[test]
    fn another_mind_or_the_same_mind_with_another_token_is_refused() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        started(3, "agent:a", "tok-a");
        let refused = not_open_for_you("terminal#3");
        assert_eq!(owned_by("terminal#3", "agent:b", "tok-a", |_| true), Err(refused.clone()));
        assert_eq!(owned_by("terminal#3", "agent:a", "tok-other", |_| true), Err(refused.clone()));
        assert_eq!(owned_by("terminal#4", "agent:a", "tok-a", |_| true), Err(not_open_for_you("terminal#4")), "a window the shell never started");
        assert!(refused.contains("is not open"), "yos-mcp reads this as NO_TERMINAL_WINDOW: {refused}");
    }

    #[test]
    fn a_window_whose_pinned_child_is_not_up_is_refused() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        started(3, "agent:a", "tok-a");
        assert!(owned_by("terminal#3", "agent:a", "tok-a", |_| false).is_err());
    }

    #[test]
    fn the_persons_terminal_is_never_reachable_through_the_bridge() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        started(3, "agent:a", "tok-a");
        for name in ["terminal", "terminal#1", "terminal#0", "terminal#03", "app-terminal", "terminal.i3", ""] {
            assert!(owned_by(name, "agent:a", "tok-a", |_| true).is_err(), "{name:?}");
        }
    }

    /// The shell connects (host namespace, where `check_peer` works); the Mind never does. The
    /// handlers hold no socket of the window's and no peer check of their own.
    // Round 15: the shell vouches for its own in-flight carry.

    fn window_at(n: u32, token: &str, pid: u32) {
        started(n, "agent:a", token);
        pin(n, pid);
    }

    #[test]
    fn a_spend_over_the_windows_channel_during_its_carry_meets_the_recorded_pid() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        window_at(3, "tok-a", 5003);
        let _flight = begin_carry(3, "tok-a", 777);
        assert_eq!(pid_for_spend(true, Some(5003), "tok-a"), Some(777));
    }

    #[test]
    fn every_other_spend_gets_no_vouching() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        window_at(3, "tok-a", 5003);
        window_at(4, "tok-b", 5004);
        let flight = begin_carry(3, "tok-a", 777);
        assert_eq!(pid_for_spend(true, Some(5003), "tok-other"), None, "another token");
        assert_eq!(pid_for_spend(true, Some(5004), "tok-a"), None, "another window's channel");
        assert_eq!(pid_for_spend(true, Some(4999), "tok-a"), None, "a peer that is no window's child");
        assert_eq!(pid_for_spend(true, None, "tok-a"), None, "no peer");
        assert_eq!(pid_for_spend(false, Some(5003), "tok-a"), None, "a dial");
        drop(flight);
        assert_eq!(pid_for_spend(true, Some(5003), "tok-a"), None, "after the carry ended");
    }

    #[test]
    fn the_record_goes_when_the_window_does_not_answer() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        window_at(3, "tok-a", 5003);
        let flight = begin_carry(3, "tok-a", 777);
        // No socket for window 3: the carry fails at once, as a window that never answers does at the deadline.
        let result = { let _f = flight; carry(3, "app.act", serde_json::json!({}), "tok-a", std::time::Duration::from_millis(200)) };
        assert!(result.is_err());
        assert_eq!(pid_for_spend(true, Some(5003), "tok-a"), None);
    }

    /// The spend end to end through the shell's own rule: believed once during the carry, refused
    /// after it, with another token, off the channel.
    #[test]
    fn a_grant_spend_during_the_carry_is_believed_and_otherwise_refused() {
        use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
        use std::sync::Arc;
        use yantrik_agent_terminal::TokenTable;
        use yantrik_app_runtime::control::{AgentTokenScope, Caller, CallerScope, ChannelScope};
        let _held = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        window_at(3, "tok-a", 5003);
        let table = Arc::new(TokenTable::new());
        table.issue("tok-a", crate::agents::AgentId::new("pi", "c-15"), Some(999_996));
        table.issue("tok-b", crate::agents::AgentId::new("pi", "c-16"), Some(999_995));
        install_resolver(table);
        let spend = |token: &str, channel: bool, peer: i32| {
            let _who = CallerScope::enter(Some(Caller { pid: peer, uid: 0, gid: 0, the_mind: false }));
            let _tok = AgentTokenScope::enter(Some(token.into()));
            let _ch = ChannelScope::enter(channel);
            crate::control_approvals::spending_agent_with(&serde_json::json!({}), true).expect("a token came")
        };
        assert!(spend("tok-a", true, 5003).is_err(), "no carry in flight");
        let flight = begin_carry(3, "tok-a", 999_996);
        assert_eq!(spend("tok-a", true, 5003).map(|a| a.0), Ok("pi:c-15".to_string()));
        assert!(spend("tok-b", true, 5003).is_err(), "another token");
        assert!(spend("tok-a", false, 5003).is_err(), "a dial");
        drop(flight);
        assert!(spend("tok-a", true, 5003).is_err(), "after the carry");
    }

    #[test]
    fn the_bridge_runs_the_peer_check_on_the_host_side_only() {
        let src = include_str!("terminal_windows.rs");
        let carry = &src[src.find("pub fn carry(").unwrap()..src.find("pub fn carry_for_mind").unwrap()];
        assert!(carry.contains("connect_window("), "the host side connects, with check_peer");
        let control = include_str!("control.rs");
        let action = &control[control.find("\"window_act\"").unwrap()..control.find("\"window_describe\"").unwrap()];
        assert!(!action.contains("connect_window") && !action.contains("SO_PEERCRED"), "the action only hands over to carry_for_mind");
        assert!(action.contains("carry_for_mind("));
        let for_mind = &src[src.find("pub fn carry_for_mind").unwrap()..src.find("pub fn answers_as_child").unwrap()];
        assert!(for_mind.contains("answer_later("), "answered off the UI thread");
    }
}
