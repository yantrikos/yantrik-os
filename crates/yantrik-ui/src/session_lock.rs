//! The lock, held by the compositor (#313).
//!
//! The lock screen was screen 3 inside the shell's own window, an ordinary toplevel: an app
//! window in front when the desktop locked stayed in front and usable, and the compositor would
//! raise any window over the "lock" on request (VM 520: Weather and Calendar over it, working,
//! with `describe` saying `locked: true`). Now locking also starts `yantrik-lock`, which takes the
//! session lock (`ext-session-lock-v1`): the compositor shows only its surfaces and sends input
//! only to them.
//!
//! It does not know the secret: it asks this process, one line at a time, and this answers with
//! `lock::check_unlock` — the same check the shell's own screen makes, in one place: the login
//! password, or the PIN on an account without one (#414). On `ok` it unlocks the session and the
//! shell runs its own unlock (back to the desktop, the vault offered the same secret). A compositor without the protocol (exit 3) leaves the shell's own screen as
//! the lock, as before, and says so. A lock client that dies while the session is locked is
//! started again, so the person can always get back in.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;

use crate::App;

/// One lock client at a time, however many ways the desktop was asked to lock.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether the desktop is still meant to be locked. A client that keeps failing to start is
/// started again only while it is: once the person is back in (through the shell's own screen,
/// when no client could take the lock), a client that finally connects must not lock the desktop
/// they are using.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Whether a lock client has held the session since this shell started. After that, a client the
/// compositor refuses ("already locked": the one before it had not gone yet) is started again,
/// not taken as a compositor without the protocol.
static LOCKED_ONCE: AtomicBool = AtomicBool::new(false);

/// Whether the shell's own lock screen is up: set when the person locks, cleared when the
/// screen unlocks. Not [`WANTED`]: that is about the lock client, and is cleared when a
/// compositor turns out to have no session lock, while the shell's own screen is still the lock.
static SCREEN_UP: AtomicBool = AtomicBool::new(false);

/// Whether the compositor holds the session locked right now: set when the lock client reads
/// the compositor's `locked` line (ext-session-lock-v1 sends it once every output shows lock
/// surfaces), cleared when that client ends for any reason (unlock, or death).
static COMPOSITOR_LOCKED: AtomicBool = AtomicBool::new(false);

/// The compositor has no session lock (the client exited `EXIT_UNSUPPORTED`, or there is no
/// client binary): the shell's own screen is the only lock there is.
static NO_SESSION_LOCK: AtomicBool = AtomicBool::new(false);

/// Which lock a queued request belongs to. Bumped by every unlock. A `lock-screen` request
/// queued on the UI thread records the generation it was asked in; if it runs in a later one,
/// the person has unlocked since (for instance a headless lock, then the unlock, while the UI
/// thread was stuck) and the request must do nothing, or it would start a second client behind
/// the shell's back and leave the compositor locked with the shell showing the desktop.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A lock has been asked for (by either path) and no unlock has followed: read by the screen-read
/// refusal, so a mind's read is refused from the moment the lock is asked for, not when the UI
/// thread gets to raise its screen.
static LOCK_ASKED: AtomicBool = AtomicBool::new(false);

/// Whether a queued lock request asked in generation `asked` is still wanted in `now`.
pub fn request_is_current(asked: u64, now: u64) -> bool {
    asked == now
}

/// Every unlock ends the lock that was asked for: later generation, nothing pending.
fn end_lock() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    LOCK_ASKED.store(false, Ordering::SeqCst);
}

/// Whether a lock is up, the shell's or the compositor's, or has been asked for and not yet undone.
pub fn lock_asked_or_up() -> bool {
    LOCK_ASKED.load(Ordering::SeqCst) || SCREEN_UP.load(Ordering::SeqCst) || COMPOSITOR_LOCKED.load(Ordering::SeqCst)
}

/// The secret kind this account's lock asks for, read ahead of time so no `passwd` subprocess
/// runs between a sleep signal and the lock client's start.
static SECRET_KNOWN: std::sync::Mutex<Option<crate::lock::Secret>> = std::sync::Mutex::new(None);

/// Remember the secret kind (read at startup, and again by every lock the UI thread takes).
pub fn note_secret(secret: crate::lock::Secret) {
    *SECRET_KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(secret);
}

/// The confirmation a sleep waits for, pure: the compositor's `locked`, or, only on a machine
/// whose compositor has no session lock, the shell's own screen being up.
pub fn confirmed(compositor_locked: bool, no_session_lock: bool, screen_up: bool) -> bool {
    compositor_locked || (no_session_lock && screen_up)
}

/// Whether the session is locked in a way a sleep may rely on.
pub fn lock_confirmed() -> bool {
    confirmed(COMPOSITOR_LOCKED.load(Ordering::SeqCst), NO_SESSION_LOCK.load(Ordering::SeqCst), SCREEN_UP.load(Ordering::SeqCst))
}

/// Whether the shell's lock screen is up now, on a compositor with the session lock or without.
pub fn is_locked() -> bool {
    SCREEN_UP.load(Ordering::SeqCst)
}

/// The person locked the screen: the shell's lock screen is up.
pub fn screen_up() {
    SCREEN_UP.store(true, Ordering::SeqCst);
    // Every lock passes here (Super+L, the menu, the idle lock, sleep and logind): what the shell kept of any turn's web searches and
    // pages goes with it.
    crate::control_web::forget_all();
    crate::resident_host::guard_changed();
    crate::voice::disarm();
    // Whatever is being read aloud ends with the lock, and nothing more is said until it is unlocked and asked again.
    crate::aloud_shell::quiet();
    // The attention snapshot is gated at once, so nothing a mind reads says what waits behind the lock.
    crate::attention::refresh_gate();
}

/// The screen unlocked: the shell's lock screen is gone.
pub fn screen_down() {
    SCREEN_UP.store(false, Ordering::SeqCst);
    crate::resident_host::guard_changed();
    LOCK_ASKED.store(false, Ordering::SeqCst);
    NO_SESSION_LOCK.store(false, Ordering::SeqCst);
    crate::attention::refresh_gate();
}

/// Asks the shell to lock, from any thread. Set once at startup by [`install_lock_hook`].
static LOCK_HOOK: std::sync::Mutex<Option<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(None);

/// Behind a `Mutex` so it is `Send` without the closure having to be `Sync`.
pub type UnlockHandler = std::sync::Arc<std::sync::Mutex<Box<dyn Fn(&App, &str, crate::lock::Secret) + Send>>>;

/// What a lock started without the UI thread needs: the shell to hand an unlock to, and the one
/// unlock path (`wire::callbacks::unlocked`) both kinds of lock share.
static HEADLESS: std::sync::Mutex<Option<slint::Weak<App>>> = std::sync::Mutex::new(None);
static UNLOCK_HANDLER: std::sync::Mutex<Option<UnlockHandler>> = std::sync::Mutex::new(None);

/// Register the one unlock path (`wire::callbacks::unlocked`), at wiring time.
pub fn set_unlock_handler(handler: UnlockHandler) {
    *UNLOCK_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
}

/// Register how a worker thread asks the UI thread to lock (the same `lock-screen` callback
/// the Lock action and the idle timer use), and the unlock path a headless lock hands to.
pub fn install_lock_hook(ui: &App) {
    let weak = ui.as_weak();
    *HEADLESS.lock().unwrap_or_else(|e| e.into_inner()) = Some(weak.clone());
    *LOCK_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        let weak = weak.clone();
        // In this order: an unlock between the two makes the request stale, and only one that came later may clear the flag.
        LOCK_ASKED.store(true, Ordering::SeqCst);
        let asked = GENERATION.load(Ordering::SeqCst);
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if !request_is_current(asked, GENERATION.load(Ordering::SeqCst)) {
                tracing::info!("A queued lock request is stale: the person unlocked since it was asked for");
                return;
            }
            if let Some(ui) = weak.upgrade() {
                ui.invoke_lock_screen();
            }
        });
    }));
}

/// Ask for the lock through the UI thread, from any thread. False when no hook is installed.
pub fn request_lock() -> bool {
    // Also here, ahead of the UI thread's `screen_up`, which is where every lock ends up and where the rest is forgotten.
    crate::control_web::forget_all();
    match LOCK_HOOK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(hook) => {
            hook();
            true
        }
        None => false,
    }
}

/// Start the lock client from this thread, with nothing on Slint's queue: the compositor then
/// holds the session even while the UI thread is stuck. The shell's own state catches up when
/// the UI thread recovers: the `lock-screen` request queued beside this runs `engage`, which
/// finds `RUNNING` set and starts no second client, then raises the shell's own screen and sets
/// `SCREEN_UP`. If the person unlocks before that, the unlock is queued behind it and runs in
/// order. The vault's key is zeroed here too (it is guarded by its own lock), after the client
/// is started, so a stuck UI thread cannot keep it in memory through a hibernate.
pub fn lock_headless() -> bool {
    let ui = HEADLESS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let handler = UNLOCK_HANDLER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (Some(ui), Some(handler)) = (ui, handler) else { return false };
    // Asked for before anything else: a mind's screen read is refused from here on.
    LOCK_ASKED.store(true, Ordering::SeqCst);
    // Read ahead of time (`note_secret`); never `passwd -S` between the signal and the client.
    let secret = SECRET_KNOWN.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(crate::lock::Secret::Password);
    let look = Look {
        name: std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default(),
        no_restart: crate::lock::start_open_marker_present(),
        colours: crate::appearance::line(),
        ..Look::default()
    };
    start_client(ui, String::new(), look, secret, move |ui, given, kind| (handler.lock().unwrap_or_else(|e| e.into_inner()))(ui, given, kind));
    close_vault_and_readers();
    true
}

/// What a lock zeroes and ends, from any thread: the vault's key, and a recording (finished with
/// the lock, as on the UI path; the bar is hidden by the UI thread when it catches up).
fn close_vault_and_readers() {
    crate::vault_unlock::on_screen_lock();
    crate::capture::recorder::stop_soon(crate::capture::recorder::Why::Locked);
}

/// The same for a lock the sleep guard made; `held`: its client still holds the screen.
fn close_for_the_guard(held: bool) {
    crate::vault_unlock::on_guards_lock(held);
    crate::capture::recorder::stop_soon(crate::capture::recorder::Why::Locked);
    crate::capture::reader::forget();
}

fn guard_marker_path() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::PathBuf::from(d).join(yantrik_ui_kit::lock_shared::GUARD_MARKER))
}

/// At start: a note from before this shell began says nothing about this run.
pub fn clear_guard_marker() {
    if let Some(path) = guard_marker_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// This user's `yantrik-lock --standalone` processes.
fn standalone_clients() -> Vec<u32> {
    orphaned_clients()
        .into_iter()
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|raw| raw.split(|b| *b == 0).any(|arg| arg == b"--standalone"))
        })
        .collect()
}

/// The shell runs again after `yantrik-sleep-guard` locked the session for it (#1609). Called
/// before the sleep watcher's lock requests, and (`stale`) when logind says the announcement is
/// from before this process could run. True only for "the person already unlocked in the
/// standalone client and the event is stale: do not lock a second time"; the note alone never
/// skips a lock (see `lock_shared::catch_up`).
///
/// With any note, the vault's key is zeroed here (it sat in this process's memory the whole time
/// the guard held the screen) and a recording ends. If the standalone client still holds the lock
/// it is ended and the shell's own client takes the session, as `take_over_orphans` does at start.
fn guard_catch_up(stale: bool) -> bool {
    use yantrik_ui_kit::lock_shared::{catch_up, CatchUp, GuardMark};
    let Some(path) = guard_marker_path() else { return false };
    let mark = std::fs::read_to_string(&path).ok().and_then(|t| GuardMark::parse(&t));
    // The guard's own root-owned record outvotes the note: if it says it did not lock, lock,
    // whatever a same-user file says (a forged `unlocked` note gains nothing).
    // SAFETY: getuid takes no arguments and touches no memory.
    let record = yantrik_ui_kit::lock_shared::read_failure(unsafe { libc::getuid() });
    let note_secs = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let guard_failed = record.is_some_and(|r| yantrik_ui_kit::lock_shared::record_outranks_note(r.when, note_secs));
    let step = catch_up(mark, stale, guard_failed);
    if step == CatchUp::Normal {
        return false;
    }
    let _ = std::fs::remove_file(&path);
    tracing::warn!(?step, state = stale, "The sleep guard locked this session while the shell could not run");
    close_for_the_guard(step != CatchUp::VaultOnly);
    if step == CatchUp::VaultOnly {
        return true;
    }
    end_processes(&standalone_clients());
    false
}

/// Lock and wait until the compositor says `locked`, or `budget` runs out. Blocks: not for the UI
/// thread. If the UI path has not confirmed in half the budget, the client is started directly.
pub fn lock_and_confirm(budget: std::time::Duration) -> bool {
    if lock_confirmed() {
        return true;
    }
    if !request_lock() {
        return false;
    }
    let start = std::time::Instant::now();
    let wait_until = |deadline: std::time::Instant| {
        while !lock_confirmed() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        lock_confirmed()
    };
    if wait_until(start + budget / 2) {
        return true;
    }
    lock_headless();
    wait_until(start + budget)
}

/// Every sleep locks first (#1606): hold a logind sleep inhibitor and lock on `PrepareForSleep`,
/// supervised so the watcher is restarted if it ends or panics. See `yantrik_os::sleep_lock`.
pub fn start_sleep_watch(ui: &App) {
    install_lock_hook(ui);
    // logind's `Lock` for this session locks like Super+L; `Unlock` is never acted on (#1958).
    // The decision is `yantrik_os::lock_signal::decide`; this only hands it the shell's one hook.
    #[cfg(target_os = "linux")]
    if let Err(e) = std::thread::Builder::new().name("lock-signal".into()).spawn(|| {
        yantrik_os::lock_signal::supervise(Box::new(|| {
            request_lock();
        }));
    }) {
        tracing::error!(%e, "Could not start the logind lock-signal watcher");
    }
    let spawned = std::thread::Builder::new().name("sleep-lock".into()).spawn(|| {
        note_secret(crate::lock::secret_for_this_account());
        yantrik_os::sleep_lock::supervise(yantrik_os::sleep_lock::Hooks {
            // Only the sleep watcher looks for the guard's note (#1609), and only to close the
            // vault and replace the standalone client; a note never skips a lock.
            request_lock: Box::new(|| {
                guard_catch_up(false);
                request_lock();
            }),
            start_lock_direct: Box::new(|| {
                guard_catch_up(false);
                lock_headless();
            }),
            stale_prepare: Box::new(|| guard_catch_up(true)),
            guard_note: Box::new(|| {
                std::fs::metadata(guard_marker_path()?)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
            }),
            close_for_note: Box::new(|| {
                use yantrik_ui_kit::lock_shared::GuardMark;
                let mark = guard_marker_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| GuardMark::parse(&t));
                close_for_the_guard(mark != Some(GuardMark::Unlocked));
            }),
            is_locked: Box::new(lock_confirmed),
        });
    });
    if let Err(e) = spawned {
        tracing::error!(%e, "Could not start the sleep-lock watcher");
    }
}

/// The person is back in; stop starting lock clients.
pub fn released() {
    WANTED.store(false, Ordering::SeqCst);
}

/// The compositor has no session lock.
const EXIT_UNSUPPORTED: i32 = 3;
/// The longest pause between starts of a lock client that keeps ending without unlocking.
const MOST_PAUSE_SECS: u64 = 5;

/// Lock clients left by a shell that is gone: this user's `yantrik-lock` processes. A client
/// answers only the shell that started it, so one whose shell ended (an update restarting the
/// shell, a crash) can never unlock again while it holds the session locked.
fn orphaned_clients() -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { libc::getuid() };
    let Ok(procs) = std::fs::read_dir("/proc") else { return Vec::new() };
    procs
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let owner = std::fs::metadata(e.path()).ok()?.uid();
            let comm = std::fs::read_to_string(e.path().join("comm")).ok()?;
            (owner == me && comm.trim() == "yantrik-lock").then_some(pid)
        })
        .collect()
}

/// End these processes (our own user's): SIGTERM, then SIGKILL, waiting for each to be gone.
fn end_processes(orphans: &[u32]) {
    // Gone before this shell asks for the lock: the compositor refuses a new lock while the old
    // client still holds it, and a refused client looks like no protocol at all.
    for (signal, wait) in [(libc::SIGTERM, 2000u64), (libc::SIGKILL, 1000)] {
        for pid in orphans.iter().filter(|p| std::path::Path::new(&format!("/proc/{p}")).exists()) {
            // SAFETY: a plain signal to a process of our own user.
            unsafe {
                libc::kill(*pid as libc::pid_t, signal);
            }
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait);
        while orphans.iter().any(|p| std::path::Path::new(&format!("/proc/{p}")).exists())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// At startup: a lock client from an earlier shell means the desktop was locked when that shell
/// ended, and nothing can answer it now. It is replaced, not left: the old client is ended and
/// this shell locks again at once, so the desktop stays locked and can be unlocked. Without this,
/// an update applied while the screen was locked left the person locked out.
pub fn take_over_orphans(ui: &App) {
    clear_guard_marker();
    let orphans = orphaned_clients();
    if orphans.is_empty() {
        return;
    }
    end_processes(&orphans);
    tracing::warn!(orphan_count = orphans.len(), "A lock client from an earlier shell was holding the desktop; locking again from this one");
    ui.invoke_lock_screen();
}

/// At startup: an installed machine whose account has a password starts locked (#415), unless
/// the person typed that password at the pre-boot screen in this boot (boot_unlock.rs).
///
/// The session starts by itself at boot (yantrik-session.service), so a desktop that started open made
/// every lock a screen saver: restart the machine, or kill the shell, and it was open. It starts
/// behind the same session lock as every other lock, asking for the account's password, and the
/// vault opens with that password when it is given. Not on the live image (its password is
/// published), not on a machine its administrator declared open at boot (a root-owned
/// /etc/yantrik/start-open, for an unattended machine meant to be watched, and only in the first
/// minutes after boot: a shell restarted later locks), and not on an account
/// with no password (there is nothing to ask for); and not when a start screen is named (the GUI
/// installer's login screen, a developer's override).
///
/// An encrypted install asks for the password once, before boot (the macOS FileVault model): the
/// disk opens with it, and this start is signed in. Only on the root helper's one-shot answer,
/// asked here before anything else decides so that this start uses it up: a shell restarted
/// later in the same boot (a crash, an update, Alt+SysRq+K at a locked screen) is told `no` and
/// locks. A key file, a TPM or any unlock without a person typing leaves no marker, and a
/// password changed since install no longer matches its enrolment, so both lock as before.
///
/// The answer may carry the key the initramfs made from that password (`boot_unlock`). Only a start
/// that signs in uses it, to open the vault (`wire::login::open_with_boot_key`); every other way out
/// of here lets go of it at once.
pub fn lock_at_start(ui: &App, bridge: &std::sync::Arc<crate::bridge::CompanionBridge>) {
    // A developer's start screen, in a debug build only. In a shipped one the file that names it
    // (the session environment) could once be written by a mind, which could say "start on the desktop".
    if cfg!(debug_assertions) && std::env::var_os("YANTRIK_START_SCREEN").is_some() {
        return;
    }
    if crate::lock::live_session() {
        return;
    }
    let typed = crate::boot_unlock::ask(std::path::Path::new(crate::boot_unlock::SOCKET));
    // A machine its administrator declared open at boot (the live instance: a screen meant to be
    // watched). Only a root-owned marker counts; see lock::declared_open_at_boot.
    if crate::lock::declared_open_at_boot() {
        drop(typed);
        tracing::warn!("This machine is declared open at boot; the desktop starts unlocked");
        starts_open();
        return;
    }
    if crate::lock::account_says_no_password() {
        drop(typed);
        tracing::warn!("This account has no password; the desktop starts open. Set one to lock it at boot");
        starts_open();
        return;
    }
    // Already locked by the takeover of an earlier shell's lock.
    if ui.get_current_screen() == 3 {
        drop(typed);
        return;
    }
    if crate::boot_unlock::signs_in(&typed, crate::lock::account_name().as_deref()) {
        // The password itself never reached this process. What did, when the helper had it, is the key made from it: it opens the
        // vault now. Without one the vault opens at the next screen unlock, or asks with its own card when something needs it.
        crate::vault_unlock::note_signed_in_at_boot();
        tracing::info!("Starting signed in: this account's password opened the disk at the pre-boot screen in this boot");
        if let Some(key) = typed.into_key() {
            crate::wire::login::open_with_boot_key(bridge, key);
        }
        starts_open();
        return;
    }
    if let crate::boot_unlock::Answer::Typed { .. } = &typed {
        tracing::warn!("The disk was opened with another account's password; starting locked");
    }
    drop(typed);
    tracing::info!("Starting locked: the account's password opens the desktop");
    ui.invoke_lock_screen();
}

/// The person is in without an unlock: what waits for that runs now, its notices once the desktop and its services are up.
fn starts_open() {
    crate::wire::callbacks::the_desktop_is_open(std::time::Duration::from_secs(20));
}

/// What to answer a line from the lock client, and the secret when the answer unlocks: `ok`, or
/// `no <what the lock screen should say>`.
pub fn answer(
    line: &str,
    asking: crate::lock::Secret,
    check: impl Fn(&str) -> crate::lock::Verdict,
) -> Option<(String, Option<(String, crate::lock::Secret)>)> {
    let secret = line.strip_prefix("secret ")?;
    match check(secret) {
        crate::lock::Verdict::Open(checked) => Some(("ok".into(), Some((secret.to_string(), checked)))),
        refused => Some((format!("no {}", refused.message(asking)), None)),
    }
}

/// What the lock screen says about the person and the machine, read by the shell when it locks and
/// handed to `yantrik-lock` as plain arguments. No secret, and no notification's text: only how
/// many are waiting, because the screen can be seen by anyone standing behind the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub name: String,
    pub network: String,
    pub notifications: u32,
    /// The pre-blurred wallpaper, if one has been made (`lock_wallpaper`).
    pub wallpaper: Option<std::path::PathBuf>,
    /// The machine is declared open at boot (`lock::start_open_marker_present`): no Restart.
    pub no_restart: bool,
    /// The person's colours (`appearance::line`); empty: the client keeps its own.
    pub colours: String,
}

impl Look {
    /// The arguments for the lock client. A reading the machine does not have is left out, so the
    /// client draws nothing for it rather than an empty label.
    fn args(&self) -> Vec<String> {
        let mut args = vec!["--name".to_string(), self.name.clone(), "--notifications".to_string(), self.notifications.to_string()];
        if !self.network.is_empty() {
            args.extend(["--network".to_string(), self.network.clone()]);
        }
        if let Some(path) = &self.wallpaper {
            args.extend(["--wallpaper".to_string(), path.to_string_lossy().into_owned()]);
        }
        if self.no_restart {
            args.push("--no-restart".to_string());
        }
        if !self.colours.is_empty() {
            args.extend(["--look".to_string(), self.colours.clone()]);
        }
        args
    }
}

fn lock_bin() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("yantrik-lock")))
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/yantrik/bin/yantrik-lock"))
}

/// Take the session lock, if it is not held already. `on_unlock` runs on the UI thread with the
/// secret that unlocked it.
pub fn engage(
    ui: slint::Weak<App>,
    greeting: String,
    look: Look,
    secret: crate::lock::Secret,
    on_unlock: impl Fn(&App, &str, crate::lock::Secret) + Send + Clone + 'static,
) {
    start_client(ui, greeting, look, secret, on_unlock);
}

/// The part of [`engage`] that needs no UI thread: start the lock client unless one runs.
fn start_client(
    ui: slint::Weak<App>,
    greeting: String,
    look: Look,
    secret: crate::lock::Secret,
    on_unlock: impl Fn(&App, &str, crate::lock::Secret) + Send + Clone + 'static,
) {
    // Nothing is read while locked, and nothing that was read is kept across a lock: the text
    // reader goes, and what it remembers of the screen with it. Here, not in `engage`, so a lock
    // the sleep watcher starts without the UI thread ends the reader too (#1606).
    crate::capture::reader::forget();
    WANTED.store(true, Ordering::SeqCst);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let bin = lock_bin();
    if !bin.exists() {
        tracing::warn!("No session-lock client; the shell's own screen is the lock");
        NO_SESSION_LOCK.store(true, Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
        return;
    }
    std::thread::spawn(move || loop {
        hold(&bin, &greeting, &look, secret, &ui, &on_unlock);
        // A lock asked for while this thread was on its way out found RUNNING still set and left
        // the work to it: take it, rather than leave that lock without a compositor client.
        RUNNING.store(false, Ordering::SeqCst);
        if !WANTED.load(Ordering::SeqCst) || RUNNING.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

/// Keep a lock client running until the person is back in, or the compositor has no session lock.
fn hold(
    bin: &std::path::Path,
    greeting: &str,
    look: &Look,
    secret: crate::lock::Secret,
    ui: &slint::Weak<App>,
    on_unlock: &(impl Fn(&App, &str, crate::lock::Secret) + Send + Clone + 'static),
) {
    let mut starts: u32 = 0;
    loop {
        starts += 1;
        match run_once(bin, greeting, look, secret) {
            Outcome::Unlocked(pin, checked) => {
                // Released here as well as by the unlock itself: that runs later, on the UI thread,
                // and the caller must not read "still wanted" in between.
                released();
                end_lock();
                let (ui, on_unlock) = (ui.clone(), on_unlock.clone());
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    if let Some(ui) = ui.upgrade() {
                        on_unlock(&ui, &pin, checked);
                    }
                });
                return;
            }
            Outcome::Unsupported if !standalone_clients().is_empty() => {
                // The compositor refused because a standalone client (the sleep guard's, #1609)
                // holds the lock: that is not "no session lock", whether or not this shell has
                // locked before. Close what it left open, end it,
                // and take the session from here. Never `NO_SESSION_LOCK`.
                // Only while a lock is still wanted: ending the client of a desktop the person has
                // already unlocked would leave the compositor holding an abandoned lock that
                // nothing can open.
                if !WANTED.load(Ordering::SeqCst) {
                    return;
                }
                guard_catch_up(false);
                close_vault_and_readers();
                end_processes(&standalone_clients());
            }
            Outcome::Unsupported if LOCKED_ONCE.load(Ordering::SeqCst) => {
                // This compositor does have the protocol; it refused because a lock was still
                // held. Another client, as for any other ending.
                std::thread::sleep(std::time::Duration::from_secs(1));
                if !WANTED.load(Ordering::SeqCst) {
                    return;
                }
            }
            Outcome::Unsupported => {
                // The shell's own screen is the lock; its unlock releases it.
                tracing::warn!("This compositor has no session lock; the shell's own screen is the lock (#313)");
                NO_SESSION_LOCK.store(true, Ordering::SeqCst);
                released();
                return;
            }
            Outcome::Died(why) => {
                // The compositor may be holding the session locked with nobody to unlock it.
                // Giving up would leave the person locked out of their own machine, so another is
                // started, however many times it takes.
                if starts <= 3 || starts % 60 == 0 {
                    tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), start_count = starts, "The session-lock client ended without unlocking; starting it again");
                }
                std::thread::sleep(std::time::Duration::from_secs(u64::from(starts).min(MOST_PAUSE_SECS)));
                if !WANTED.load(Ordering::SeqCst) {
                    tracing::info!("The desktop was unlocked meanwhile; no lock client is needed");
                    return;
                }
            }
        }
    }
}

enum Outcome {
    Unlocked(String, crate::lock::Secret),
    Unsupported,
    Died(String),
}

fn run_once(bin: &std::path::Path, greeting: &str, look: &Look, secret: crate::lock::Secret) -> Outcome {
    // A socket pair, not pipes: a pipe can be reopened through /proc/<pid>/fd by any process of
    // the same user, which could then write `ok` to the client or answer for it; a socket cannot
    // be opened that way.
    let channel = UnixStream::pair().and_then(|(ours, theirs)| {
        let theirs_out = theirs.try_clone()?;
        Ok((ours, theirs, theirs_out))
    });
    let (ours, theirs, theirs_out) = match channel {
        Ok(c) => c,
        Err(e) => return Outcome::Died(format!("no channel to the lock client: {e}")),
    };
    let mut child = match Command::new(bin)
        .args(["--greeting", greeting, "--ask", secret.arg()])
        .args(look.args())
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::from(OwnedFd::from(theirs_out)))
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return Outcome::Died(format!("could not start {}: {e}", bin.display())),
    };
    let mut to = match ours.try_clone() {
        Ok(to) => to,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Outcome::Died(format!("no channel to the lock client: {e}"));
        }
    };
    let mut unlocked_with = None;
    // The channel failed while the client may still be running (and waiting for an answer that
    // will not come): it is ended, and another started, rather than waited on for ever.
    let mut lost = false;
    for line in BufReader::new(ours).lines() {
        let Ok(line) = line else {
            lost = true;
            break;
        };
        if line == "locked" {
            LOCKED_ONCE.store(true, Ordering::SeqCst);
            COMPOSITOR_LOCKED.store(true, Ordering::SeqCst);
            tracing::info!("The compositor locked the session");
            continue;
        }
        if let Some((reply, pin)) = answer(&line, secret, crate::lock::check_unlock) {
            if pin.is_some() {
                // The client unlocks as soon as it reads `ok`: from here on the compositor's lock
                // is not one a sleep may rely on, so the flag goes before the answer does.
                COMPOSITOR_LOCKED.store(false, Ordering::SeqCst);
            }
            if writeln!(to, "{reply}").and_then(|_| to.flush()).is_err() {
                lost = true;
                break;
            }
            if pin.is_some() {
                unlocked_with = pin;
            }
        }
    }
    // The client is done with the session, however it ended: the compositor's lock is not ours to
    // vouch for any more (an unlock, or a death with a restart pause before the next client).
    COMPOSITOR_LOCKED.store(false, Ordering::SeqCst);
    // Ours closed before waiting: a client still reading sees the end, not a shell that hangs.
    drop(to);
    if lost {
        let _ = child.kill();
    }
    match child.wait().map(|s| s.code()) {
        Ok(Some(0)) if unlocked_with.is_some() => match unlocked_with {
            Some((pin, checked)) => Outcome::Unlocked(pin, checked),
            None => Outcome::Died("unlocked without a secret".into()),
        },
        Ok(Some(EXIT_UNSUPPORTED)) => Outcome::Unsupported,
        Ok(code) => Outcome::Died(format!("exited {code:?}")),
        Err(e) => Outcome::Died(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way in runs what waits for the person (standard folders, the update's notices): a start that is open already as well
    /// as an unlock. It hung on the unlock alone, and an encrypted install had no Documents folder (25 Dec 2026).
    #[test]
    fn a_start_that_is_open_does_what_an_unlock_does() {
        let start = include_str!("session_lock.rs").split_once("pub fn lock_at_start(").unwrap().1.split_once("\n}\n").unwrap().0;
        for way in ["declared_open_at_boot()", "account_says_no_password()", "boot_unlock::signs_in("] {
            let after = start.split_once(way).unwrap_or_else(|| panic!("{way}")).1;
            let until = &after[..after.find("return;").expect("it returns")];
            assert!(until.contains("starts_open();"), "{way}");
        }
        let callbacks = include_str!("wire/callbacks.rs");
        let unlocked = callbacks.split_once("\nfn unlocked(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(unlocked.contains("the_desktop_is_open("), "and the unlock by the same one");
        let open = callbacks.split_once("fn the_desktop_is_open(").unwrap().1.split_once("\n}\n").unwrap().0;
        for what in ["home_folders::make_once", "session_notice::post_once", "update_restart::ask_if_waiting"] {
            assert!(open.contains(what) && callbacks.matches(what).count() == 1, "{what}");
        }
        let (slept, asked, said) = (open.find("sleep(settle)").unwrap(), open.find("!crate::session_lock::is_locked()").unwrap(), open.find("say();").unwrap());
        assert!(slept < asked && asked < said, "looked at after the wait: a notice behind the lock is a notice nobody saw");
    }

    /// The key the root helper hands over opens the vault for the start that signs in, and for no other: every way out of
    /// `lock_at_start` before it lets go of the answer, and the ones after it do too.
    #[test]
    fn only_a_start_that_signs_in_uses_the_key() {
        let start = include_str!("session_lock.rs").split_once("pub fn lock_at_start(").unwrap().1.split_once("\n}\n").unwrap().0;
        let (before, from_signing_in) = start.split_once("boot_unlock::signs_in(").unwrap();
        assert!(!before.contains("into_key"), "the key is taken only by the start that signs in");
        for way in ["declared_open_at_boot()", "account_says_no_password()", "get_current_screen() == 3"] {
            let after = start.split_once(way).unwrap_or_else(|| panic!("{way}")).1;
            let until = &after[..after.find("return;").expect("it returns")];
            assert!(until.contains("drop(typed);"), "{way}: the answer is let go of");
        }
        let (signing_in, rest) = from_signing_in.split_once("return;").unwrap();
        assert_eq!(signing_in.matches("into_key()").count(), 1);
        assert!(signing_in.contains("open_with_boot_key("), "and it opens the vault");
        assert!(!rest.contains("into_key") && rest.contains("drop(typed);"), "another account's answer, or no answer: let go of");
    }

    #[test]
    fn a_secret_line_is_answered_by_the_shells_own_check_and_nothing_else_is() {
        use crate::lock::{Secret, Verdict};
        use std::time::Duration;
        let check = |p: &str| if p == " correct horse " { Verdict::Open(Secret::Password) } else { Verdict::Wrong(Duration::ZERO) };
        let ask = Secret::Password;
        assert_eq!(
            answer("secret  correct horse ", ask, check),
            Some(("ok".to_string(), Some((" correct horse ".to_string(), Secret::Password)))),
            "the secret exactly as typed, spaces and all"
        );
        assert_eq!(answer("secret 0000", ask, check), Some(("no Wrong password".to_string(), None)));
        assert_eq!(answer("secret ", ask, check), Some(("no Wrong password".to_string(), None)), "an empty entry is a wrong one");
        assert_eq!(
            answer("secret x", ask, |_| Verdict::Wait(Duration::from_secs(8))),
            Some(("no Too many tries. Try again in 8 s".to_string(), None))
        );
        assert_eq!(answer("pin correct horse", ask, check), None, "the old protocol is not a question");
        assert_eq!(answer("locked", ask, check), None, "not a question");
        assert_eq!(answer("ok", ask, check), None, "the client cannot answer itself");
    }

    #[test]
    fn the_lock_client_is_told_who_and_what_but_never_what_a_notification_says() {
        let look = Look {
            name: "Pranab".into(),
            network: "Wi-Fi".into(),
            notifications: 3,
            wallpaper: Some("/home/p/.cache/yantrik/lock-wallpaper.png".into()),
            no_restart: false,
            colours: String::new(),
        };
        assert_eq!(
            look.args(),
            ["--name", "Pranab", "--notifications", "3", "--network", "Wi-Fi", "--wallpaper", "/home/p/.cache/yantrik/lock-wallpaper.png"]
        );
        // A machine declared open at boot: the lock draws no Restart, which would come back open.
        let open = Look { name: "Pranab".into(), no_restart: true, ..Look::default() };
        assert_eq!(open.args(), ["--name", "Pranab", "--notifications", "0", "--no-restart"]);
        // Nothing up and no picture: no flags for them, so the lock draws neither.
        let bare = Look { name: "Pranab".into(), ..Look::default() };
        assert_eq!(bare.args(), ["--name", "Pranab", "--notifications", "0"]);
        let coloured = Look { name: "Pranab".into(), colours: "dark 0 0.950 0.740".into(), ..Look::default() };
        assert_eq!(coloured.args(), ["--name", "Pranab", "--notifications", "0", "--look", "dark 0 0.950 0.740"]);
    }

    /// The shell's own lock screen is the lock on a compositor with no session lock too: the
    /// client giving up (`released`) does not open it.
    #[test]
    fn the_shells_lock_screen_stays_locked_when_no_lock_client_is_wanted() {
        let _globals = crate::attention::globals();
        screen_up();
        assert!(is_locked());
        WANTED.store(true, Ordering::SeqCst);
        released();
        assert!(is_locked(), "the compositor had no session lock; the shell's screen is still the lock");
        screen_down();
        assert!(!is_locked());
    }

    /// A sleep waits for the compositor's `locked`; the shell's screen flag counts only where the
    /// compositor has no session lock.
    #[test]
    fn confirmed_is_the_compositors_locked_and_the_screen_only_without_one() {
        assert!(confirmed(true, false, false));
        assert!(!confirmed(false, false, true), "the screen flag alone is the false confirmation of the first round");
        assert!(confirmed(false, true, true), "no session lock on this compositor: the shell's screen is the lock");
        assert!(!confirmed(false, true, false));
    }

    /// `locked` sets the flag and every end of the client clears it.
    /// Headless lock, then the person unlocks, then the UI thread recovers and runs the request
    /// that was queued beside it: the request is stale and starts nothing, so no client is left
    /// running, nothing wants one, and the screen the unlock reports stays down.
    #[test]
    fn a_request_queued_before_an_unlock_does_nothing_after_it() {
        let generation = std::sync::atomic::AtomicU64::new(0);
        let asked = generation.load(Ordering::SeqCst); // request_lock, then lock_headless
        generation.fetch_add(1, Ordering::SeqCst); // end_lock: the person unlocked in the client
        assert!(!request_is_current(asked, generation.load(Ordering::SeqCst)), "stale: no engage");
        // A request asked after the unlock is current.
        assert!(request_is_current(generation.load(Ordering::SeqCst), generation.load(Ordering::SeqCst)));
        // And the wiring: the queued closure checks it, and every unlock bumps it before queuing `unlocked`.
        const SRC: &str = include_str!("session_lock.rs");
        let hook = &SRC[SRC.find("pub fn install_lock_hook").unwrap()..SRC.find("pub fn request_lock").unwrap()];
        assert!(hook.find("request_is_current(").unwrap() < hook.find("invoke_lock_screen()").unwrap());
        let hold = &SRC[SRC.find("fn hold(").unwrap()..SRC.find("enum Outcome").unwrap()];
        assert!(hold.find("end_lock();").unwrap() < hold.find("timer_census::post(").unwrap());
    }

    /// `ok` clears the compositor flag before it is written to the client.
    #[test]
    fn ok_clears_the_flag_before_it_is_written() {
        const SRC: &str = include_str!("session_lock.rs");
        let run = &SRC[SRC.find("fn run_once(").unwrap()..SRC.find("#[cfg(test)]").unwrap()];
        let clear = run.find("COMPOSITOR_LOCKED.store(false").unwrap();
        let write = run.find("writeln!(to, \"{reply}\")").unwrap();
        assert!(clear < write);
    }

    /// The headless lock is a whole lock: it finishes a recording, and the refusal reads the flag
    /// it sets; the secret kind is not read between the signal and the client.
    #[test]
    fn the_headless_lock_is_a_whole_lock() {
        const SRC: &str = include_str!("session_lock.rs");
        let f = &SRC[SRC.find("pub fn lock_headless").unwrap()..SRC.find("pub fn lock_and_confirm").unwrap()];
        assert!(f.contains("Why::Locked") && f.contains("LOCK_ASKED.store(true"));
        assert!(!f.contains("secret_for_this_account"), "no passwd subprocess on the hot path");
        assert!(f.find("LOCK_ASKED.store(true").unwrap() < f.find("start_client(").unwrap());
    }

    #[test]
    fn the_client_clears_the_flag_when_it_ends() {
        const SRC: &str = include_str!("session_lock.rs");
        let run = &SRC[SRC.find("fn run_once(").unwrap()..SRC.find("#[cfg(test)]").unwrap()];
        let set = run.find("COMPOSITOR_LOCKED.store(true").expect("set on `locked`");
        let clear = run.find("COMPOSITOR_LOCKED.store(false").expect("cleared when the client ends");
        // The last wait: an earlier one belongs to a client that never reached `locked`.
        let exit = run.rfind("child.wait()").expect("the exit is read after");
        assert!(set < clear && clear < exit);
    }

    #[test]
    fn the_lock_client_sits_beside_the_shell() {
        assert!(lock_bin().ends_with("yantrik-lock"));
    }
}
