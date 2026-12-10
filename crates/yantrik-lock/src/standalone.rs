//! `yantrik-lock --standalone` (#1609): the lock client without a shell.
//!
//! `yantrik-sleep-guard` (root, ordered before the sleep services) starts it, as the session's
//! user, when the shell cannot run. Three differences from the shell-started client:
//!
//! - it checks the secret itself, with the same code the shell uses (`yantrik_ui_kit::lock_shared`:
//!   `unix_chkpwd`, the PIN file's comparison, the slow-down ledger), since nobody can be asked;
//! - it tells the guard it is done starting through `NOTIFY_SOCKET` (`READY=1`), whether it took
//!   the lock, found the session already locked, or could not lock: a sleep is never held up by it;
//! - it leaves a marker in the runtime directory for the shell to read when it runs again.
//!
//! The one thing it cannot do is close the vault: the key sits in the frozen shell's memory.

use std::time::{Duration, Instant};

use yantrik_ui_kit::lock_shared::{
    check_with_chkpwd, pin_matches, says_no_password, Attempt, Chkpwd, GuardMark, Ledger, GUARD_MARKER,
};

/// What the compositor's answer to the lock request means for a standalone client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `locked`: this client holds the session.
    Hold,
    /// `finished` before `locked`: another client (the shell's) already holds it, or the
    /// compositor refuses locks. Either way there is nothing for this client to hold.
    AlreadyLocked,
    /// `finished` after `locked`: the compositor ended our lock.
    Lost,
}

pub fn answer(locked_before: bool, event_is_locked: bool) -> Answer {
    match (event_is_locked, locked_before) {
        (true, _) => Answer::Hold,
        (false, false) => Answer::AlreadyLocked,
        (false, true) => Answer::Lost,
    }
}

/// What the lock screen says after an attempt (`wrong` is the screen's own "Wrong password").
pub fn message(attempt: Attempt, wrong: &str) -> String {
    let secs = |d: Duration| d.as_secs() + u64::from(d.subsec_nanos() > 0);
    match attempt {
        Attempt::Open => String::new(),
        Attempt::Wrong(w) if w.is_zero() => wrong.to_string(),
        Attempt::Wrong(w) => format!("{wrong}. Try again in {} s", secs(w)),
        Attempt::Wait(w) => format!("Too many tries. Try again in {} s", secs(w)),
    }
}

/// What the check needs from the machine, so the decision can be tested.
pub struct Secrets {
    pub user: Option<String>,
    pub no_password: bool,
    pub pin_file: Option<String>,
}

/// Whether `input` is the account's secret: the PIN only for an account that says it has no
/// password, the password otherwise. A missing PIN file refuses (the shell's check would write a
/// default `0000`; a guard that runs as a fallback does not create secrets).
pub fn secret_is(secrets: &Secrets, input: &str, password_ok: impl FnOnce(&str, &str) -> bool) -> bool {
    if secrets.no_password {
        secrets.pin_file.as_deref().is_some_and(|stored| pin_matches(stored, input))
    } else {
        secrets.user.as_deref().is_some_and(|user| password_ok(user, input))
    }
}

/// The checker the client holds: the ledger of wrong tries and what to read when one is due.
pub struct Checker {
    ledger: Ledger,
}

impl Checker {
    pub fn new() -> Self {
        Checker { ledger: Ledger::new() }
    }

    pub fn attempt(&mut self, input: &str) -> Attempt {
        self.ledger.attempt(Instant::now(), || {
            let secrets = read_secrets();
            secret_is(&secrets, input, |user, pw| check_with_chkpwd(user, pw) == Chkpwd::Accepted)
        })
    }
}

fn read_secrets() -> Secrets {
    let out = |cmd: &str, args: &[&str]| std::process::Command::new(cmd).args(args).output().ok().filter(|o| o.status.success());
    let user = out("/usr/bin/id", &["-un"]).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|u| !u.is_empty());
    let no_password = out("/usr/bin/passwd", &["-S"]).is_some_and(|o| says_no_password(&String::from_utf8_lossy(&o.stdout)));
    let pin_file = no_password
        .then(|| std::env::var("HOME").ok())
        .flatten()
        .and_then(|home| std::fs::read_to_string(std::path::Path::new(&home).join(".yantrik/lock_pin")).ok());
    Secrets { user, no_password, pin_file }
}

/// Whether the account asks for the PIN (decided once, at start, for the prompt; each attempt
/// decides again).
pub fn asks_for_pin() -> bool {
    read_secrets().no_password
}

/// Tell the guard this client holds the lock and has drawn it. No `NOTIFY_SOCKET`: nothing to tell.
pub fn ready() {
    if let Some(path) = std::env::var_os("NOTIFY_SOCKET") {
        let _ = notify_to(&path.to_string_lossy(), "READY=1", false);
    }
}

/// What a standalone client says to the guard when it leaves with `code`: `READY=1` only for a
/// clean exit, which in standalone mode means "the session is locked" (it held it, or found it
/// already locked). Every failing exit says nothing: the unit's start then fails at once, with
/// the client's exit status, and the guard records that the session was not locked. Sending
/// `READY=1` first, as an earlier version did, made a failure look like success.
pub fn exit_notice(code: i32) -> Option<&'static str> {
    (code == 0).then_some("READY=1")
}

/// Leave for `code`: the notice for it, if any, then (for a notice) a barrier, so systemd has
/// read `READY=1` before this process can end and its exit is not taken for one before ready.
pub fn report_exit(code: i32) {
    let path = std::env::var_os("NOTIFY_SOCKET").map(|p| p.to_string_lossy().into_owned());
    report_exit_to(path.as_deref(), code, Duration::from_millis(500));
}

pub fn report_exit_to(path: Option<&str>, code: i32, barrier: Duration) {
    let (Some(path), Some(notice)) = (path, exit_notice(code)) else { return };
    if notify_to(path, notice, false).is_ok() {
        let _ = notify_to(path, "BARRIER=1", true).map(|read_end| wait_closed(read_end, barrier));
    }
}

/// Send `state` to the notify socket `path` (`@name` for an abstract one). With `barrier`, a pipe's
/// write end goes along as ancillary data (what `sd_notify_barrier` does) and the read end is
/// returned: it reports hang-up once the receiver has processed the message and closed its copy.
fn notify_to(path: &str, state: &str, barrier: bool) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let sock = std::os::unix::net::UnixDatagram::unbound()?;
    if let Some(name) = path.strip_prefix('@') {
        use std::os::linux::net::SocketAddrExt;
        sock.connect_addr(&std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?)?;
    } else {
        sock.connect(path)?;
    }
    // A pipe whose read end this process keeps. Without a barrier the fds are opened and closed
    // unused, so the return type is the same for both.
    let mut fds = [0i32; 2];
    // SAFETY: pipe2 fills two descriptors on success.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: both descriptors are fresh and owned here.
    let (read_end, write_end) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let mut iov = libc::iovec { iov_base: state.as_ptr() as *mut libc::c_void, iov_len: state.len() };
    // SAFETY: msghdr is plain data; every pointer stored in it outlives the sendmsg call below.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    let fd = write_end.as_raw_fd();
    // SAFETY: the buffer is CMSG_SPACE(4) bytes, aligned for cmsghdr by the u64 backing array.
    let mut space = [0u64; 8];
    if barrier {
        unsafe {
            let len = libc::CMSG_SPACE(std::mem::size_of::<i32>() as u32) as usize;
            msg.msg_control = space.as_mut_ptr() as *mut libc::c_void;
            msg.msg_controllen = len as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<i32>() as u32) as _;
            std::ptr::copy_nonoverlapping(&fd as *const i32 as *const u8, libc::CMSG_DATA(cmsg), std::mem::size_of::<i32>());
        }
    }
    // SAFETY: sendmsg on a connected datagram socket with the message built above.
    if unsafe { libc::sendmsg(sock.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    drop(write_end);
    Ok(read_end)
}

/// Wait until the other end of the barrier pipe has closed, or `limit` has passed.
fn wait_closed(read_end: std::os::fd::OwnedFd, limit: Duration) {
    use std::os::fd::AsRawFd;
    let mut pfd = libc::pollfd { fd: read_end.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd.
    unsafe {
        libc::poll(&mut pfd, 1, limit.as_millis() as i32);
    }
}

/// Leave the shell a note. Under `XDG_RUNTIME_DIR` (this user's, per boot), mode 0600.
pub fn mark(what: GuardMark) {
    use std::os::unix::fs::OpenOptionsExt;
    use std::io::Write;
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let path = std::path::Path::new(&dir).join(GUARD_MARKER);
    let tmp = path.with_extension("tmp");
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(what.text().as_bytes()))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = written {
        eprintln!("yantrik-lock: could not leave the shell a note ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finish_before_a_lock_is_the_normal_already_locked_case() {
        assert_eq!(answer(false, true), Answer::Hold);
        assert_eq!(answer(false, false), Answer::AlreadyLocked);
        assert_eq!(answer(true, false), Answer::Lost);
    }

    #[test]
    fn only_a_clean_exit_says_ready_and_every_failure_stays_silent() {
        use std::os::unix::net::UnixDatagram;
        let dir = std::env::temp_dir().join(format!("yl-notify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("notify");
        let _ = std::fs::remove_file(&sock);
        let rx = UnixDatagram::bind(&sock).unwrap();
        rx.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let path = sock.to_string_lossy().into_owned();
        let said = |code: i32| {
            report_exit_to(Some(&path), code, Duration::from_millis(20));
            let mut got = Vec::new();
            let mut buf = [0u8; 64];
            while let Ok(n) = rx.recv(&mut buf) {
                got.push(String::from_utf8_lossy(&buf[..n]).into_owned());
            }
            got
        };
        assert_eq!(said(0), ["READY=1", "BARRIER=1"], "locked or already locked: ready, then the barrier");
        assert!(said(super::super::EXIT_UNSUPPORTED).is_empty(), "no session lock: no READY");
        assert!(said(super::super::EXIT_FAILED).is_empty(), "could not lock or lost it: no READY");
        assert!(said(1).is_empty());
        report_exit_to(None, 0, Duration::from_millis(1)); // no NOTIFY_SOCKET: nothing, no panic
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_screen_says_what_the_shells_screen_says() {
        assert_eq!(message(Attempt::Wrong(Duration::ZERO), "Wrong password"), "Wrong password");
        assert_eq!(message(Attempt::Wrong(Duration::from_secs(4)), "Wrong PIN"), "Wrong PIN. Try again in 4 s");
        assert_eq!(message(Attempt::Wait(Duration::from_millis(1500)), "x"), "Too many tries. Try again in 2 s");
    }

    #[test]
    fn a_password_account_is_checked_by_the_helper_and_never_by_its_pin_file() {
        let s = Secrets { user: Some("fresh".into()), no_password: false, pin_file: Some("1234".into()) };
        assert!(secret_is(&s, "pw", |u, p| u == "fresh" && p == "pw"));
        assert!(!secret_is(&s, "1234", |_, _| false), "the PIN opens nothing on an account with a password");
        let nobody = Secrets { user: None, ..s };
        assert!(!secret_is(&nobody, "pw", |_, _| true), "no known account, no unlock");
    }

    #[test]
    fn a_no_password_account_takes_its_pin_and_a_missing_file_refuses() {
        let s = Secrets { user: Some("fresh".into()), no_password: true, pin_file: Some("1234\n".into()) };
        assert!(secret_is(&s, "1234", |_, _| panic!("the helper is not asked for a PIN")));
        assert!(!secret_is(&s, "0000", |_, _| true));
        let missing = Secrets { pin_file: None, ..s };
        assert!(!secret_is(&missing, "0000", |_, _| true), "a missing file creates no default here");
    }

    #[test]
    fn too_soon_after_wrong_ones_nothing_is_read() {
        let mut c = Checker::new();
        // Three wrong ones (the helper refuses a NUL before anything runs), then the wait.
        for _ in 0..3 {
            c.attempt("a\0b");
        }
        assert!(matches!(c.attempt("a\0b"), Attempt::Wait(_)));
    }
}
