//! What Y Anywhere's turn is given of the window (#1498): a [`Reading`], from the first source
//! that has one.
//!
//! 1. **The window's own state.** A Yantrik app answers `app.describe` over its control socket
//!    (the client `app_glance` uses): a headline and the state, as the app reports them. The act
//!    list is left out. The app id the compositor reports is mapped to the surface the shell knows
//!    with `control_approvals::surface_for`, the one function every client uses to resolve a name.
//! 2. **The accessibility tree** (#1511, `ask_window_tree`): a window with no surface, proved to be
//!    the one under Super+Y, read with `a11y.describe`, and only after the person's online card.
//! 3. **The title.** Anything else, and any describe that fails, times out or says nothing.
//!
//! **Who the window is.** An app id is a string any client sets, so the state is read only from a
//! process that is provably the window's: the compositor reports the pid of the window's Wayland
//! client, and on the surface's socket the kernel names the peer (`SO_PEERCRED`, taken on the very
//! connection the describe uses). The two must be the same pid, the same user, and for a
//! framework app the peer's program must be the app's own, installed one. Anything else is the title.
//! Limits: both pids are the kernel's word at different times (the window's at connect, the peer's
//! at ask, possibly minutes apart), so a pid reused in between (pid_max wraps) could have the
//! window of a dead program answered with the state of a live app that took its number; the
//! answer goes to the person only and the app is not private, so nothing is gained. No pidfd
//! comparison is made here. And the person's own other programs are not a boundary (#154): the
//! program check stops a stray program, not code running as the person (namespaces, preload, ptrace).
//!
//! The tree's own proof of identity, its limits, and what is never read are in `ask_window_tree`'s
//! header. It runs after the surface, after [`read_window`], in `read_window_live`; the words showing (#1258,
//! step 3 of #1511) will slot in after it.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The longest a describe is waited for, connecting, asking and reading all together.
pub(crate) const DESCRIBE_WITHIN: Duration = Duration::from_secs(2);
/// The most describes waiting at once (a timed-out one keeps its place until its thread ends).
pub(crate) const MOST_AT_ONCE: usize = 2;
/// The most of a window's state the turn is given.
pub(crate) const MOST_STATE: usize = 8 * 1024;
/// The most of an app's reply that is read at all, before anything parses it.
pub(crate) const MOST_REPLY: usize = 64 * 1024;
const MOST_HEADLINE: usize = 400;

/// What the turn is given of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The app's own report of its state: `headline` and the state's text, both data, and the
    /// surface that gave them.
    Surface {
        surface: String,
        headline: String,
        state: String,
    },
    /// A foreign window as it describes itself: the tree's text (`elements_text`, capped like a
    /// surface's state), data. `secrets_left_out` fields gave no text, and `cut` says the tree
    /// was longer than it was read. `card` is how the online question was answered
    /// (`always`, `once` or `not asked`), for the audit line.
    Tree {
        app: String,
        summary: String,
        elements_text: String,
        secrets_left_out: usize,
        cut: bool,
        card: &'static str,
    },
    /// The title only.
    TitleOnly,
    /// The title only, and why the tree was not read (what the scope line says).
    TitleBecause(Why),
    /// The title only, because the process on the app's surface was refused as the window's own:
    /// `"pid"`, `"user"` or `"program"` (what the audit line says).
    Refused(&'static str),
}

/// Why a foreign window's tree was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// On the private list.
    Private,
    /// Private mode is on.
    PrivateMode,
    /// The window's client runs as another user.
    OtherAccount,
    /// The window could not be proved to be the tree's, or the tree had no text.
    NotProved,
    /// The person pressed "Keep it here".
    KeptLocal,
    /// The card was not answered in time.
    Unanswered,
}

impl Reading {
    /// What the reply to `yantrik-y` says was read.
    pub(crate) fn sees(&self) -> &'static str {
        match self {
            Reading::Surface { .. } => "state",
            Reading::Tree { .. } => "tree",
            Reading::TitleOnly | Reading::TitleBecause(_) | Reading::Refused(_) => "title",
        }
    }

    /// The word the bubble's scope line is chosen by: `sees`, said more finely.
    pub(crate) fn scope(&self) -> &'static str {
        match self {
            Reading::Tree { cut: true, .. } => "tree_cut",
            Reading::TitleBecause(Why::Private) => "private",
            Reading::TitleBecause(Why::PrivateMode) => "private_mode",
            Reading::TitleBecause(Why::OtherAccount) => "other_account",
            Reading::TitleBecause(Why::NotProved) => "not_proved",
            Reading::TitleBecause(Why::KeptLocal) => "kept_local",
            Reading::TitleBecause(Why::Unanswered) => "unanswered",
            other => other.sees(),
        }
    }

    /// How many password or unknown-role fields gave no text (0 for anything but a tree).
    pub(crate) fn secrets_left_out(&self) -> usize {
        match self {
            Reading::Tree { secrets_left_out, .. } => *secrets_left_out,
            _ => 0,
        }
    }

    /// The card's answer, for the audit line: `always`, `once`, `local`, `unanswered` or `not asked`.
    pub(crate) fn card(&self) -> &'static str {
        match self {
            Reading::Tree { card, .. } => card,
            Reading::TitleBecause(Why::KeptLocal) => "local",
            Reading::TitleBecause(Why::Unanswered) => "unanswered",
            _ => "not asked",
        }
    }

    /// Whether the tree's proof of the window passed (it did for a tree, and for a tree the
    /// person then kept local or left unanswered).
    pub(crate) fn pid_matched(&self) -> bool {
        matches!(
            self,
            Reading::Tree { .. } | Reading::TitleBecause(Why::KeptLocal | Why::Unanswered)
        )
    }
}

/// The reading for a window of `app` whose Wayland client is `pid` (as the compositor says):
/// the sources in order, `describe` being how a surface is asked (by the surface's name and the
/// pid it must answer from). Never fails: no source is the title.
pub(crate) fn read_window(
    app: &str,
    pid: i32,
    describe: &dyn Fn(&str, i32) -> Result<serde_json::Value, String>,
) -> Reading {
    // The tree is the next source, and it cannot be tried here: it waits for the person's card,
    // which a describe's 2 s does not allow. `read_window_live` tries it after this returns, only
    // for a window with no surface (`ask_window_tree::after_surface`).
    from_surface(app, pid, describe).unwrap_or(Reading::TitleOnly)
}

const NOT_THE_WINDOWS_PID: &str = "the window is not the app it says it is";
const PEER_UNKNOWN: &str = "the app on the surface could not be identified";
const NOT_THIS_USER: &str = "the app on the surface is not run by this user";
const NOT_ITS_PROGRAM: &str = "the app on the surface is not the app's own program";

/// Which check refused a describe, from its error, or `None` for any other failure.
fn refusal_of(error: &str) -> Option<&'static str> {
    match error {
        NOT_THE_WINDOWS_PID | PEER_UNKNOWN => Some("pid"),
        NOT_THIS_USER => Some("user"),
        NOT_ITS_PROGRAM => Some("program"),
        _ => None,
    }
}

fn from_surface(
    app: &str,
    pid: i32,
    describe: &dyn Fn(&str, i32) -> Result<serde_json::Value, String>,
) -> Option<Reading> {
    let surface = surface_name(app)?;
    // The surface the app id *resolves to* is judged, never the id as written: the compositor's
    // private list is an exact match, and the shell's lookup is not.
    if closed_to_reading(&surface, app) || pid <= 0 {
        return None;
    }
    match describe(&surface, pid) {
        Ok(reply) => shape(&surface, &reply),
        Err(e) => refusal_of(&e).map(Reading::Refused),
    }
}

/// Where the installed compositor's own `rc.xml` is (root's; the session starts labwc with `-C`).
const INSTALLED_RC: &str = "/etc/yantrik/labwc/rc.xml";

/// Every app id on the private list: the compiled copy of `rc.xml` (`framework_apps`, the one
/// list) and the installed `rc.xml` when it can be read, so an entry an administrator added to the
/// installed file is closed here too. Empty when the compiled list is, and then everything is closed.
pub(crate) fn private_apps() -> Vec<String> {
    private_apps_in(std::path::Path::new(INSTALLED_RC))
}

/// [`private_apps`], the installed `rc.xml` being the file at `path` (read through 256 KiB; a
/// file that is missing or unreadable leaves the compiled list alone).
pub(crate) fn private_apps_in(path: &std::path::Path) -> Vec<String> {
    use std::io::Read as _;
    let mut installed = String::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(256 * 1024).read_to_string(&mut installed);
    }
    union_of(
        &yantrik_ipc_contracts::framework_apps::private_programs(),
        &installed,
    )
}

/// The compiled private list and the one in `installed` (an `rc.xml`), together. Empty when the
/// compiled list is: then everything is closed, whatever the installed file says.
pub(crate) fn union_of(compiled: &[&str], installed: &str) -> Vec<String> {
    if compiled.is_empty() {
        return Vec::new();
    }
    let mut all: Vec<String> = compiled.iter().map(|p| p.to_string()).collect();
    all.extend(
        yantrik_ipc_contracts::framework_apps::private_list(installed)
            .into_iter()
            .map(str::to_string),
    );
    all
}

/// Whether the state of `surface` (what `app`, the id as written, resolved to) is never read: the
/// shell's own, an app that takes a secret, or any on the private list ([`private_apps`]).
pub(crate) fn closed_to_reading(surface: &str, app: &str) -> bool {
    closed_in(&private_apps(), surface, app)
}

/// [`closed_to_reading`] against a private list the caller gives.
pub(crate) fn closed_in(private: &[String], surface: &str, app: &str) -> bool {
    use yantrik_ipc_contracts::framework_apps::by_id;
    // A mind's own instance is the app it is one of.
    let surface = yantrik_ipc_contracts::framework_apps::without_instance(surface.trim()).to_lowercase();
    let app = yantrik_ipc_contracts::framework_apps::without_instance(app.trim()).to_lowercase();
    if private.is_empty() || surface == "shell" || surface == "yantrik" {
        return true;
    }
    let listed = |name: &str| private.iter().any(|p| p.eq_ignore_ascii_case(name));
    if let Some(framework) = by_id(&surface) {
        if framework.takes_secret || listed(framework.program) {
            return true;
        }
    }
    listed(&surface) || listed(&app) || listed(&format!("yantrik-{surface}"))
}

/// The surface a window's app answers on: the shell's own resolution against what is installed,
/// then against the entries compiled into this build (our apps' names whatever is installed).
/// A mind's numbered instance (`yantrik-terminal.i2`) is one of ours like the plain one: taken for a foreign app, its screen
/// was read through the accessibility tree (review of #2084). Whose window it is the describe's own check of the pid says.
pub(crate) fn surface_name(app: &str) -> Option<String> {
    let app = yantrik_ipc_contracts::framework_apps::without_instance(app.trim());
    crate::control_approvals::surface_for(app).or_else(|| {
        let key = app.trim().to_lowercase();
        crate::wire::dock::surface_for(&key, &crate::surfaces::shipped())
    })
}

/// A describe's headline and state as a reading, or `None` when it holds neither.
pub(crate) fn shape(surface: &str, reply: &serde_json::Value) -> Option<Reading> {
    // Cut before anything is formatted: a reply is at most `MOST_REPLY`, and these are cut again.
    let headline: String = reply["summary"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(MOST_HEADLINE * 4)
        .collect();
    let headline = crate::control_ask_window::plain(&headline, MOST_HEADLINE);
    let state = match &reply["state"] {
        serde_json::Value::Null => String::new(),
        serde_json::Value::Object(o) if o.is_empty() => String::new(),
        serde_json::Value::Array(a) if a.is_empty() => String::new(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    if headline.is_empty() && state.is_empty() {
        return None;
    }
    Some(Reading::Surface {
        surface: surface.to_string(),
        headline,
        state: cap(&state, MOST_STATE),
    })
}

/// `text` cut to at most `most` bytes at a line boundary (a character boundary when one line is
/// longer), with a last line saying so.
pub(crate) fn cap(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    let head = head.rfind('\n').map(|i| &head[..i]).unwrap_or(head);
    format!("{head}\n(cut here: the rest of the state is not shown)")
}

/// Text that cannot close or open the mark it sits in.
pub(crate) fn defang(text: &str) -> String {
    text.replace('<', "\u{2039}").replace('>', "\u{203a}")
}

/// Ok only when the process on the other end of the socket is the window's own client.
pub(crate) fn is_the_windows_own(
    peer: Option<yantrik_ipc_transport::PeerCred>,
    window_pid: i32,
) -> Result<(), String> {
    match peer {
        Some(p) if window_pid > 0 && p.pid == window_pid => Ok(()),
        Some(_) => Err(NOT_THE_WINDOWS_PID.into()),
        None => Err(PEER_UNKNOWN.into()),
    }
}

/// Whether `exe` (`/proc/<pid>/exe` resolved) is the program a framework surface runs as: the
/// app's own program in the install directory. A surface that is not the framework's has no
/// program the shell knows, and is left to the pid and user checks.
pub(crate) fn is_the_surfaces_program(exe: &str, surface: &str) -> bool {
    let Some(app) = yantrik_ipc_contracts::framework_apps::by_id(surface) else {
        return true;
    };
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(exe);
    std::path::Path::new(exe)
        == std::path::Path::new(yantrik_ipc_transport::owner::INSTALL_DIR).join(app.program)
}

/// How many describes may be waiting at once, threads left behind by a timeout included.
pub(crate) struct Slots {
    taken: AtomicUsize,
    most: usize,
}

/// One of [`Slots`], given back when the describe's thread ends.
pub(crate) struct Slot(&'static Slots);

impl Slots {
    pub(crate) const fn new(most: usize) -> Self {
        Slots {
            taken: AtomicUsize::new(0),
            most,
        }
    }

    /// How many are held now.
    #[cfg(test)]
    pub(crate) fn taken(&self) -> usize {
        self.taken.load(Ordering::Acquire)
    }

    fn take(&'static self) -> Option<Slot> {
        self.taken
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.most).then_some(n + 1)
            })
            .ok()
            .map(|_| Slot(self))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.taken.fetch_sub(1, Ordering::AcqRel);
    }
}

static DESCRIBES: Slots = Slots::new(MOST_AT_ONCE);

/// `work`, given the deadline, waited for at most `limit` in all. Past that the answer is an
/// error and the thread is left to finish on its own (its slot is held until it does). With every
/// slot taken the answer is an error at once.
pub(crate) fn within<T: Send + 'static>(
    slots: &'static Slots,
    limit: Duration,
    work: impl FnOnce(Instant) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let slot = slots.take().ok_or("other describes are still waiting")?;
    let deadline = Instant::now() + limit;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let _slot = slot;
            let _ = tx.send(work(deadline));
        })
        .map_err(|e| format!("no thread for the describe ({e})"))?;
    rx.recv_timeout(limit)
        .map_err(|_| "the app did not answer in time".to_string())?
}

/// The reading for a window of `app` (client `pid`), the whole of it, the surface lookup included,
/// inside [`DESCRIBE_WITHIN`] and [`MOST_AT_ONCE`]. Anything that does not finish is the title.
pub(crate) fn read_window_live(app: &str, title: &str, pid: i32, waiting: &dyn Fn(), card_up: &dyn Fn(&str) -> bool) -> Reading {
    let first = read_window_in(
        yantrik_ipc_transport::server::socket_dir(),
        app,
        pid,
        &DESCRIBES,
        DESCRIBE_WITHIN,
    );
    // The tree has its own bounds (and waits for the person's card), so it is not inside the 2 s.
    crate::ask_window_tree::after_surface(first, app, title, pid, waiting, card_up)
}

/// [`read_window_live`], for the sockets in `dir`, with the slots and the limit the caller names.
pub(crate) fn read_window_in(
    dir: std::path::PathBuf,
    app: &str,
    pid: i32,
    slots: &'static Slots,
    limit: Duration,
) -> Reading {
    let app = app.to_string();
    within(slots, limit, move |deadline| {
        Ok(read_window(&app, pid, &|surface, pid| {
            describe_live(&dir, surface, pid, deadline)
        }))
    })
    .unwrap_or(Reading::TitleOnly)
}

/// A connection to the socket at `path`, by `deadline`. Non-blocking: a socket whose backlog is
/// full (a program that never accepts) is an error at the deadline, not a wait without end.
pub(crate) fn connect_by(path: &str, deadline: Instant) -> Result<UnixStream, String> {
    use std::os::fd::FromRawFd;
    let bytes = path.as_bytes();
    // SAFETY: an all-zero `sockaddr_un` is a valid value.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() {
        return Err("the socket's address is not usable".into());
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in addr.sun_path.iter_mut().zip(bytes) {
        *to = *from as libc::c_char;
    }
    // SAFETY: plain system call; the descriptor is owned by the stream made from it below.
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(format!("no socket ({})", std::io::Error::last_os_error()));
    }
    // SAFETY: `fd` is a fresh descriptor nothing else owns.
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    loop {
        let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
        // SAFETY: `addr` is a valid, initialised `sockaddr_un` of `size` bytes.
        let rc = unsafe { libc::connect(fd, (&addr as *const libc::sockaddr_un).cast(), size) };
        if rc == 0 {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EINTR) => continue,
            Some(libc::EAGAIN) if !left.is_zero() => {
                std::thread::sleep(left.min(Duration::from_millis(10)));
            }
            Some(libc::EAGAIN) => return Err("the app is not accepting".into()),
            Some(code) => {
                return Err(format!(
                    "connect failed ({})",
                    std::io::Error::from_raw_os_error(code)
                ))
            }
            None => return Err("connect failed".into()),
        }
    }
    stream
        .set_nonblocking(false)
        .map_err(|e| format!("connect failed ({e})"))?;
    // A Mind's own window (`app-terminal.i2.sock`) is the process the shell started for it and no
    // other: whatever holds the number gets nothing written (#1742, round 9).
    if let Some(n) = crate::terminal_windows::number_in_socket(path) {
        crate::terminal_windows::check_peer(n, &stream)?;
    }
    Ok(stream)
}

/// One line, at most `most` bytes, by `deadline` in all (not per read). A peer that trickles bytes,
/// stays silent or never ends its line is an error.
pub(crate) fn read_line_by(
    stream: &UnixStream,
    most: usize,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("the app did not answer in time".into());
        }
        stream
            .set_read_timeout(Some(left))
            .map_err(|e| e.to_string())?;
        let n = stream
            .take((most + 1 - line.len()) as u64)
            .read(&mut chunk)
            .map_err(|e| format!("read failed ({e})"))?;
        if n == 0 {
            return Err("the app closed without answering".into());
        }
        line.extend_from_slice(&chunk[..n]);
        if let Some(end) = line.iter().position(|b| *b == b'\n') {
            line.truncate(end);
            return Ok(line);
        }
        if line.len() > most {
            return Err("the app's reply is too large".into());
        }
    }
}

/// The live describe of `surface`, for a window whose client is `pid`, by `deadline`: the
/// surface's socket, then [`describe_at`] with the check that the process on it is the app's own
/// installed program.
pub(crate) fn describe_live(
    dir: &std::path::Path,
    surface: &str,
    pid: i32,
    deadline: Instant,
) -> Result<serde_json::Value, String> {
    let address = crate::control_approvals::surface_address_by(dir, surface, deadline)
        .ok_or("the app is not answering")?;
    describe_at(&address, pid, deadline, &|peer_pid| {
        yantrik_ipc_transport::owner::exe_of(peer_pid)
            .is_some_and(|exe| is_the_surfaces_program(&exe, surface))
    })
}

/// One `app.describe` on the socket at `address`, by `deadline` in all, the reply read through
/// [`MOST_REPLY`]. Asked only when the process on *that connection* (the kernel's word, taken on
/// the stream used) is the window's own client (`pid`), runs as this user, and `program_ok` says
/// its program is the app's.
pub(crate) fn describe_at(
    address: &str,
    pid: i32,
    deadline: Instant,
    program_ok: &dyn Fn(i32) -> bool,
) -> Result<serde_json::Value, String> {
    let mut stream = connect_by(address, deadline)?;
    let peer = yantrik_ipc_transport::owner::peer_of(&stream);
    is_the_windows_own(peer, pid)?;
    if !yantrik_ipc_transport::owner::same_user(peer) {
        return Err(NOT_THIS_USER.into());
    }
    if !program_ok(pid) {
        return Err(NOT_ITS_PROGRAM.into());
    }
    let request = yantrik_ipc_transport::RpcRequest::new("app.describe", serde_json::json!({}), 1);
    let left = deadline.saturating_duration_since(Instant::now());
    stream
        .set_write_timeout(Some(left.max(Duration::from_millis(1))))
        .map_err(|e| e.to_string())?;
    let line = serde_json::to_string(&request).map_err(|e| e.to_string())? + "\n";
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write failed ({e})"))?;
    let reply = read_line_by(&stream, MOST_REPLY, deadline)?;
    let reply: yantrik_ipc_transport::RpcResponse =
        serde_json::from_slice(&reply).map_err(|e| format!("bad reply ({e})"))?;
    match reply.error {
        Some(e) => Err(e.message),
        None => Ok(reply.result.unwrap_or(serde_json::Value::Null)),
    }
}

#[cfg(test)]
#[path = "ask_window_reading_tests.rs"]
mod tests;
