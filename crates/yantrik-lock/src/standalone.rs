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

/// Tell the guard this client has finished starting. No `NOTIFY_SOCKET`: nothing to tell.
pub fn ready() {
    notify("READY=1");
}

fn notify(state: &str) {
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else { return };
    let path = path.to_string_lossy().into_owned();
    // An abstract socket is named with a leading `@`; this client sends only to a filesystem one
    // and to an abstract one through the same call.
    let Ok(sock) = std::os::unix::net::UnixDatagram::unbound() else { return };
    if let Some(name) = path.strip_prefix('@') {
        use std::os::linux::net::SocketAddrExt;
        if let Ok(addr) = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()) {
            let _ = sock.send_to_addr(state.as_bytes(), &addr);
        }
    } else {
        let _ = sock.send_to(state.as_bytes(), path);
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
