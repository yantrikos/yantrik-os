//! Every sleep locks first (#1606), whatever asked for it.
//!
//! logind lets a program hold a *delay* inhibitor for `sleep`: when anything asks the machine to
//! sleep (the lid, `systemctl suspend`, the power menu, an idle timer) logind emits
//! `PrepareForSleep(true)` and waits, up to `InhibitDelayMaxSec` (5 s by default), for every
//! holder to let go before it sleeps. The session holds one; on `PrepareForSleep(true)` it locks,
//! waits until the lock is up, then lets go. On `PrepareForSleep(false)` (the wake) it takes a
//! new one.
//!
//! This file has two halves. [`decide`] is the whole policy as a pure function of the state and
//! an event, so the order (prepare, lock, release) and the failure cases are tested without a
//! bus. [`watch`] is the thin loop that feeds it from logind and carries out its steps.
//!
//! "Confirmed" is the compositor's `locked` event (ext-session-lock-v1: every output shows lock
//! surfaces), not the shell's own screen flag; the caller supplies it as `is_locked`.
//!
//! The wait has two halves. First the shell is asked to lock through its UI thread. If that does
//! not confirm in half the budget (a wedged UI thread), the watcher starts the lock client
//! itself, with nothing on Slint's queue, and waits the rest. Only if that fails too is the
//! inhibitor released anyway: a delay inhibitor cannot hold a sleep past logind's own limit, so
//! the choice is between releasing a moment before logind forces it and being forced. That is
//! logged at `error`, and on wake, if the session is not locked, the watcher locks it again
//! before re-arming. The menu's Suspend and Hibernate do not rely on this: they refuse to sleep
//! at all when the lock is not confirmed (`yantrik-ui/src/control_power.rs`).
//!
//! The watcher is supervised (`supervise`): it restarts with backoff, survives a panic, and
//! retries a missing inhibitor every few seconds. [`status_json`] says whether it holds one.

use std::time::Duration;

/// The longest wait for the lock before giving up the inhibitor, whatever logind allows.
pub const CONFIRM_BUDGET: Duration = Duration::from_millis(4000);
/// Left under logind's `InhibitDelayMaxUSec` so the release is ours, not a forced one.
const MARGIN: Duration = Duration::from_millis(750);
/// The least budget worth having.
const FLOOR: Duration = Duration::from_millis(500);
/// How often a missing inhibitor is asked for again.
pub const RETRY_EVERY: Duration = Duration::from_secs(3);
/// How long `Asleep` waits for the wake signal before the watcher re-arms anyway (a lost signal
/// must not leave the inhibitor missing for good).
pub const ASLEEP_REARM: Duration = Duration::from_secs(120);
/// How long the power menu waits for its own lock. Fixed: logind's delay limit does not apply to
/// the menu, whose lock happens before `systemctl` runs.
pub const MENU_WAIT: Duration = CONFIRM_BUDGET;

/// The wait for the lock, from logind's delay limit (`InhibitDelayMaxUSec`, microseconds): a
/// little under it, capped at [`CONFIRM_BUDGET`]. Unknown limit: the cap, which is under
/// logind's 5 s default.
pub fn budget_from_limit(limit_usec: Option<u64>) -> Duration {
    match limit_usec {
        Some(us) => Duration::from_micros(us).saturating_sub(MARGIN).clamp(FLOOR, CONFIRM_BUDGET),
        None => CONFIRM_BUDGET,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Awake and holding the inhibitor.
    Holding,
    /// Awake with no inhibitor (taking one failed, or not yet taken).
    Bare,
    /// A sleep was announced; the shell was asked to lock through its UI thread.
    Locking,
    /// The UI path did not confirm (or there was no inhibitor to wait with); the watcher started
    /// the lock client itself.
    LockingDirect,
    /// The inhibitor is released and the machine is going (or has gone) to sleep.
    Asleep { lock_confirmed: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// logind's `PrepareForSleep(true)`.
    PrepareForSleep,
    /// logind's `PrepareForSleep(false)`; `locked` is whether the compositor holds the lock now.
    Woke { locked: bool },
    /// The compositor said `locked`.
    LockConfirmed,
    /// The wait for the current step ran out.
    LockTimedOut,
    /// A timer tick: time to ask for a missing inhibitor again.
    RetryTick,
    /// `Asleep` saw no wake signal for [`ASLEEP_REARM`]; `locked` is the compositor's state now.
    AsleepTimedOut { locked: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Ask the shell to lock, through its UI thread.
    RequestLock,
    /// Start the lock client from the watcher, with no UI thread involved.
    StartLockDirect,
    TakeInhibitor,
    ReleaseInhibitor,
    /// Log, at error level, that the machine is sleeping with the lock unconfirmed.
    WarnUnconfirmed,
}

/// What to do next. Total: an event that makes no sense in a state changes nothing.
pub fn decide(state: State, event: Event) -> (State, Vec<Step>) {
    use Event::*;
    use State::*;
    use Step::*;
    match (state, event) {
        // Going down with an inhibitor: ask the shell, and wait half the budget for `locked`.
        (Holding, PrepareForSleep) => (Locking, vec![RequestLock]),
        // No inhibitor: logind does not wait, so there is no time to spare on the UI thread.
        (Bare, PrepareForSleep) => (LockingDirect, vec![RequestLock, StartLockDirect]),
        (Locking | LockingDirect, LockConfirmed) => (Asleep { lock_confirmed: true }, vec![ReleaseInhibitor]),
        // The UI path did not confirm: start the client ourselves and wait what is left.
        (Locking, LockTimedOut) => (LockingDirect, vec![StartLockDirect]),
        (LockingDirect, LockTimedOut) => (Asleep { lock_confirmed: false }, vec![WarnUnconfirmed, ReleaseInhibitor]),
        // Woke: lock before anything else if the session is not locked, then re-arm.
        (Asleep { .. } | Locking | LockingDirect | Bare, Woke { locked: true }) => (Holding, vec![TakeInhibitor]),
        (Asleep { .. } | Locking | LockingDirect | Bare, Woke { locked: false }) => {
            (Holding, vec![StartLockDirect, RequestLock, TakeInhibitor])
        }
        // A wake seen while already awake (the re-arm below came first): still lock if not locked.
        (Holding, Woke { locked: false }) => (Holding, vec![StartLockDirect, RequestLock]),
        // `Asleep` has a way out besides the wake signal: after a long silence, re-arm.
        (Asleep { .. }, AsleepTimedOut { locked: true }) => (Holding, vec![TakeInhibitor]),
        (Asleep { .. }, AsleepTimedOut { locked: false }) => (Holding, vec![StartLockDirect, RequestLock, TakeInhibitor]),
        // A missing inhibitor is asked for again; one that is held is left alone.
        (Bare, RetryTick) => (Bare, vec![TakeInhibitor]),
        (s, _) => (s, vec![]),
    }
}

/// How a signal from logind is treated (#1609). A shell that could not run (stopped, held by a
/// debugger) gets `PrepareForSleep(true)` and `(false)` only when it runs again, after the
/// machine has slept and woken: logind's `PreparingForSleep` is then false. Such a pair is
/// **stale**. A real sleep has it true, whatever any file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Prepare,
    StalePrepare,
    Wake,
    /// The `(false)` that belongs to a stale `(true)` whose lock was not needed.
    StaleWake,
}

/// `going_down` is the signal's argument, `preparing` logind's property read just after it
/// (`None`: unreadable, treated as a real sleep), `stale_wake_pending` whether a stale `(true)`
/// was just answered with "no lock needed".
pub fn route(going_down: bool, preparing: Option<bool>, stale_wake_pending: bool) -> Route {
    match (going_down, preparing, stale_wake_pending) {
        (true, Some(false), _) => Route::StalePrepare,
        (true, _, _) => Route::Prepare,
        (false, _, true) => Route::StaleWake,
        (false, _, false) => Route::Wake,
    }
}

/// What a guard note asks for at a wake-up of the watcher, signal or idle tick (#1609).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAction {
    Nothing,
    /// Zero the vault key, end the recording and the reader. Never waits for a signal: a queued
    /// `PrepareForSleep` may never reach this process (a dropped bus connection, an overrun
    /// queue), and the note is there regardless.
    Close,
}

/// `note` identifies the note now present (its modification time; `None`: no note), `closed` the
/// one this watcher last closed for. Closing is idempotent and done once per note: the same note
/// seen again asks for nothing, a new one asks again.
pub fn note_action(note: Option<u128>, closed: Option<u128>) -> (NoteAction, Option<u128>) {
    match note {
        None => (NoteAction::Nothing, closed),
        Some(n) if Some(n) == closed => (NoteAction::Nothing, closed),
        Some(n) => (NoteAction::Close, Some(n)),
    }
}

/// Whether a stale `(true)` is skipped ("the person is already back in, lock nothing"). The hook's
/// answer counts when a note is present. With no note, an earlier skip in the same stretch of
/// stale announcements (`latch`) counts: a shell stopped across several sleeps, the person
/// unlocking in the standalone client each time, gets several stale pairs and one note, and must
/// not lock for the later ones. The latch ends at the first real `Prepare` (`latch_after`).
pub fn stale_skip(routed: Route, hook_says_skip: bool, latch: bool, note_present: bool) -> bool {
    routed == Route::StalePrepare && (hook_says_skip || (latch && !note_present))
}

pub fn latch_after(routed: Route, skipped: bool, latch: bool) -> bool {
    match routed {
        Route::Prepare => false,
        Route::StalePrepare => latch || skipped,
        _ => latch,
    }
}

/// Whether a `StaleWake` is still owed after this signal. Cleared by any real `Prepare`: a stale
/// `(true)` whose `(false)` never came must not swallow the wake of the next real sleep.
/// `skipped` is whether the stale `(true)` was answered "nothing to lock".
pub fn wake_pending_after(route: Route, skipped: bool, pending: bool) -> bool {
    match route {
        Route::StalePrepare => skipped,
        Route::Prepare | Route::StaleWake => false,
        Route::Wake => pending,
    }
}

/// Whether the inhibitor is held, since when, and the last error: `describe shell`'s
/// `sleep_lock`.
#[derive(Clone, Debug, Default)]
struct Status {
    held: bool,
    since: u64,
    last_error: Option<String>,
}

static STATUS: std::sync::Mutex<Status> = std::sync::Mutex::new(Status { held: false, since: 0, last_error: None });

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn note(held: bool, error: Option<String>) {
    let mut s = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    if s.held != held || s.since == 0 {
        s.since = now_secs();
    }
    s.held = held;
    if error.is_some() {
        s.last_error = error;
    }
}

/// `{ inhibitor: "held"|"missing", since: <unix secs>, last_error: <text>|null }`.
pub fn status_json() -> serde_json::Value {
    let s = STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    serde_json::json!({
        "inhibitor": if s.held { "held" } else { "missing" },
        "since": s.since,
        "last_error": s.last_error,
    })
}

/// The power menu's rule, pure so it can be tested: Suspend and Hibernate lock first and only
/// run their command when the lock is confirmed. The refusal says why, and the machine stays awake.
pub fn menu_may_sleep(lock_confirmed: bool) -> Result<(), String> {
    if lock_confirmed {
        Ok(())
    } else {
        Err("the screen could not be locked in time, so the machine was not put to sleep (it would wake unlocked)".to_string())
    }
}

/// How the watcher reaches the shell. `is_locked` is the compositor's `locked`, not a UI flag.
pub struct Hooks {
    pub request_lock: Box<dyn Fn() + Send>,
    pub start_lock_direct: Box<dyn Fn() + Send>,
    pub is_locked: Box<dyn Fn() -> bool + Send>,
    /// A stale `PrepareForSleep(true)` arrived (see [`Route`]). True: the person is already back
    /// in by another lock client, nothing is to be locked; the matching wake is ignored too.
    /// False: lock as for any sleep.
    pub stale_prepare: Box<dyn Fn() -> bool + Send>,
    /// The guard's note, if one is present: what identifies it (its modification time). Logind is
    /// asked whether a sleep is real only while there is a note or a stale stretch is going on:
    /// with neither the answer changes nothing, and the path from the signal to the lock stays as
    /// short as #1607 measured it.
    pub guard_note: Box<dyn Fn() -> Option<u128> + Send>,
    /// Zero the vault key and end the recording and the reader, for a note (see [`NoteAction`]).
    pub close_for_note: Box<dyn Fn() + Send>,
}

#[cfg(target_os = "linux")]
mod bus {
    use super::*;
    use std::sync::mpsc;
    use zbus::zvariant::OwnedFd;

    /// Ask logind for a delay inhibitor on sleep. The inhibitor lives as long as the fd.
    pub fn take_inhibitor() -> zbus::Result<OwnedFd> {
        let conn = crate::power_profile::system_bus()?;
        let msg = conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &("sleep", "Yantrik OS", "Lock the screen before the machine sleeps", "delay"),
        )?;
        Ok(msg.body().deserialize::<OwnedFd>()?)
    }

    /// logind's `InhibitDelayMaxUSec`, if it answers.
    pub fn delay_limit_usec() -> Option<u64> {
        let conn = crate::power_profile::system_bus().ok()?;
        let msg = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.freedesktop.login1.Manager", "InhibitDelayMaxUSec"),
            )
            .ok()?;
        let value: zbus::zvariant::OwnedValue = msg.body().deserialize().ok()?;
        u64::try_from(value).ok()
    }

    /// logind's `PreparingForSleep`: true from the announcement until the machine has woken.
    pub fn preparing_for_sleep() -> Option<bool> {
        let conn = crate::power_profile::system_bus().ok()?;
        let msg = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.freedesktop.login1.Manager", "PreparingForSleep"),
            )
            .ok()?;
        let value: zbus::zvariant::OwnedValue = msg.body().deserialize().ok()?;
        bool::try_from(value).ok()
    }

    fn wait(deadline: std::time::Instant, is_locked: &dyn Fn() -> bool) -> Event {
        while !is_locked() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        if is_locked() {
            Event::LockConfirmed
        } else {
            Event::LockTimedOut
        }
    }

    /// One run of the watcher: until the bus goes away. Blocks.
    fn watch(hooks: &Hooks) -> zbus::Result<()> {
        let conn = zbus::blocking::Connection::system()?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.login1")?
            .interface("org.freedesktop.login1.Manager")?
            .member("PrepareForSleep")?
            .build();
        let (tx, rx) = mpsc::channel::<bool>();
        let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None)?;
        // Ends the signal thread and its bus connection when this run ends, however it ends:
        // closing the connection ends the iterator, so a restart leaks neither.
        struct Shutdown(Option<zbus::blocking::Connection>);
        impl Drop for Shutdown {
            fn drop(&mut self) {
                // The inhibitor goes with this run, so the status must not go on saying "held".
                super::note(false, Some("the sleep watcher's run ended; it is being restarted".to_string()));
                if let Some(c) = self.0.take() {
                    // `close`, never the graceful shutdown: that one waits for every other
                    // reference to be dropped, and `conn` and the signal thread's iterator are
                    // both still alive here. It never returned, so the watcher was never
                    // restarted and every later sleep went unlocked (review at 36aff047).
                    let _ = c.close();
                }
            }
        }
        let _shutdown = Shutdown(Some(conn.clone()));
        std::thread::spawn(move || {
            for msg in signals.flatten() {
                if let Ok(going_down) = msg.body().deserialize::<bool>() {
                    if tx.send(going_down).is_err() {
                        return;
                    }
                }
            }
        });
        let take = |held: &mut Option<OwnedFd>| match take_inhibitor() {
            Ok(fd) => {
                *held = Some(fd);
                note(true, None);
                true
            }
            Err(e) => {
                *held = None;
                note(false, Some(e.to_string()));
                tracing::error!(%e, "Could not take a sleep inhibitor");
                false
            }
        };
        let mut held = None;
        let mut state = if take(&mut held) { State::Holding } else { State::Bare };
        // Read once here and again after each wake, never on the path from a signal to the lock.
        let mut budget = budget_from_limit(delay_limit_usec());
        let mut stale_wake_pending = false;
        let mut stale_latch = false;
        let mut noted: Option<u128> = None;
        loop {
            let idle = if matches!(state, State::Asleep { .. }) { ASLEEP_REARM } else { RETRY_EVERY };
            let received = rx.recv_timeout(idle);
            // A note closes things now, whatever woke the watcher and whether or not a signal
            // ever comes for it.
            let guard_mark = (hooks.guard_note)();
            let (act, now_closed) = note_action(guard_mark, noted);
            noted = now_closed;
            if act == NoteAction::Close {
                (hooks.close_for_note)();
            }
            // The clock starts when the signal arrives, before anything else is done.
            let started = std::time::Instant::now();
            let first = match received {
                Ok(going_down) => {
                    let preparing = if going_down && (guard_mark.is_some() || stale_latch) { preparing_for_sleep() } else { None };
                    let routed = route(going_down, preparing, stale_wake_pending);
                    let hook_says_skip = routed == Route::StalePrepare && (hooks.stale_prepare)();
                    let skipped = stale_skip(routed, hook_says_skip, stale_latch, guard_mark.is_some());
                    stale_latch = latch_after(routed, skipped, stale_latch);
                    stale_wake_pending = wake_pending_after(routed, skipped, stale_wake_pending);
                    match routed {
                        Route::StalePrepare if skipped => {
                            tracing::warn!("A sleep announcement from before this process could run: the session is already unlocked by another lock client, so nothing is locked");
                            continue;
                        }
                        Route::StaleWake => continue,
                        Route::Prepare | Route::StalePrepare => Event::PrepareForSleep,
                        Route::Wake => Event::Woke { locked: (hooks.is_locked)() },
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) if matches!(state, State::Asleep { .. }) => {
                    Event::AsleepTimedOut { locked: (hooks.is_locked)() }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => Event::RetryTick,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            };
            let woke = matches!(first, Event::Woke { .. });
            let mut queue = vec![first];
            while let Some(event) = queue.pop() {
                let (next, steps) = decide(state, event);
                state = next;
                for step in steps {
                    match step {
                        Step::RequestLock => {
                            (hooks.request_lock)();
                            if state == State::Locking {
                                queue.push(wait(started + budget / 2, &*hooks.is_locked));
                            }
                        }
                        Step::StartLockDirect => {
                            (hooks.start_lock_direct)();
                            if state == State::LockingDirect {
                                queue.push(wait(started + budget, &*hooks.is_locked));
                            }
                        }
                        Step::TakeInhibitor => {
                            if take(&mut held) {
                                if state == State::Bare {
                                    state = State::Holding;
                                }
                            } else {
                                state = State::Bare;
                            }
                        }
                        Step::ReleaseInhibitor => {
                            held = None;
                            note(false, None);
                        }
                        Step::WarnUnconfirmed => tracing::error!(
                            budget_ms = budget.as_millis() as u64,
                            "Sleeping without the compositor's `locked`: the lock was asked for through the shell and started directly; it is locked again on wake if still not up"
                        ),
                    }
                }
            }
            if woke {
                // After the lock and the re-arm, off the hot path.
                budget = budget_from_limit(delay_limit_usec());
            }
        }
    }

    /// Keep the watcher alive: restart it with backoff when it ends or panics. Never returns.
    pub fn supervise(hooks: Hooks) {
        let mut pause = Duration::from_secs(1);
        loop {
            let started = std::time::Instant::now();
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| watch(&hooks)));
            let why = match ended {
                Ok(Ok(())) => "the system bus connection closed".to_string(),
                Ok(Err(e)) => e.to_string(),
                Err(_) => "the watcher panicked".to_string(),
            };
            note(false, Some(why.clone()));
            tracing::error!(%why, retry_in_s = pause.as_secs(), "The sleep-lock watcher ended; restarting it");
            std::thread::sleep(pause);
            // A run that lasted a while was healthy: start the backoff over.
            pause = if started.elapsed() > Duration::from_secs(60) { Duration::from_secs(1) } else { (pause * 2).min(Duration::from_secs(30)) };
        }
    }
}

#[cfg(target_os = "linux")]
pub use bus::{delay_limit_usec, preparing_for_sleep, supervise, take_inhibitor};

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;
    use State::*;
    use Step::*;

    fn run(mut state: State, events: &[Event]) -> (State, Vec<Step>) {
        let mut all = vec![];
        for e in events {
            let (s, steps) = decide(state, *e);
            state = s;
            all.extend(steps);
        }
        (state, all)
    }

    #[test]
    fn prepare_then_lock_then_release_in_that_order() {
        let (s, steps) = run(Holding, &[PrepareForSleep, LockConfirmed]);
        assert_eq!(s, Asleep { lock_confirmed: true });
        assert_eq!(steps, vec![RequestLock, ReleaseInhibitor], "the inhibitor is held until `locked`");
    }

    #[test]
    fn only_the_compositors_locked_releases_it() {
        // A timeout is not a confirmation, and nothing else releases the inhibitor.
        let (_, steps) = run(Holding, &[PrepareForSleep, RetryTick]);
        assert_eq!(steps, vec![RequestLock]);
        assert_eq!(decide(Holding, LockConfirmed), (Holding, vec![]), "a stray `locked` while awake releases nothing");
    }

    #[test]
    fn a_ui_path_that_times_out_starts_the_client_directly() {
        let (s, steps) = run(Holding, &[PrepareForSleep, LockTimedOut]);
        assert_eq!((s, steps), (LockingDirect, vec![RequestLock, StartLockDirect]));
        let (s, steps) = run(LockingDirect, &[LockConfirmed]);
        assert_eq!((s, steps), (Asleep { lock_confirmed: true }, vec![ReleaseInhibitor]));
    }

    #[test]
    fn a_lock_that_never_confirms_is_logged_then_released() {
        let (s, steps) = run(Holding, &[PrepareForSleep, LockTimedOut, LockTimedOut]);
        assert_eq!(s, Asleep { lock_confirmed: false });
        assert_eq!(steps, vec![RequestLock, StartLockDirect, WarnUnconfirmed, ReleaseInhibitor], "never silent");
    }

    #[test]
    fn without_an_inhibitor_the_client_starts_at_once() {
        assert_eq!(decide(Bare, PrepareForSleep), (LockingDirect, vec![RequestLock, StartLockDirect]));
    }

    #[test]
    fn a_wake_while_unlocked_locks_before_rearming() {
        let (s, steps) = decide(Asleep { lock_confirmed: false }, Woke { locked: false });
        assert_eq!((s, steps), (Holding, vec![StartLockDirect, RequestLock, TakeInhibitor]));
        // The client dying during sleep is the same: `locked` is read at the wake, not remembered.
        let (_, steps) = decide(Asleep { lock_confirmed: true }, Woke { locked: false });
        assert_eq!(steps[0], StartLockDirect);
    }

    #[test]
    fn a_wake_while_locked_only_rearms_and_the_cycle_repeats() {
        let (s, steps) = decide(Asleep { lock_confirmed: true }, Woke { locked: true });
        assert_eq!((s, steps), (Holding, vec![TakeInhibitor]));
        assert_eq!(decide(s, PrepareForSleep).0, Locking);
    }

    #[test]
    fn a_missing_inhibitor_is_retried_and_a_held_one_is_left_alone() {
        assert_eq!(decide(Bare, RetryTick), (Bare, vec![TakeInhibitor]));
        assert_eq!(decide(Holding, RetryTick), (Holding, vec![]));
        assert_eq!(decide(Bare, Woke { locked: true }), (Holding, vec![TakeInhibitor]));
    }

    #[test]
    fn asleep_leaves_by_a_timeout_when_the_wake_signal_is_lost() {
        assert_eq!(decide(Asleep { lock_confirmed: true }, AsleepTimedOut { locked: true }), (Holding, vec![TakeInhibitor]));
        let (s, steps) = decide(Asleep { lock_confirmed: false }, AsleepTimedOut { locked: false });
        assert_eq!((s, steps), (Holding, vec![StartLockDirect, RequestLock, TakeInhibitor]));
        assert_eq!(decide(Holding, AsleepTimedOut { locked: false }), (Holding, vec![]), "only `Asleep` times out");
    }

    #[test]
    fn a_wake_that_finds_the_watcher_already_rearmed_still_locks() {
        assert_eq!(decide(Holding, Woke { locked: false }), (Holding, vec![StartLockDirect, RequestLock]));
        assert_eq!(decide(Holding, Woke { locked: true }), (Holding, vec![]));
    }

    #[test]
    fn the_menu_waits_its_own_fixed_time_and_a_retry_tick_while_held_does_nothing() {
        assert_eq!(MENU_WAIT, CONFIRM_BUDGET);
        assert_eq!(decide(Holding, RetryTick), (Holding, vec![]), "no bus work while the inhibitor is held");
    }

    /// The lock is asked for before any bus call: the first step of a sleep is `RequestLock`, and
    /// the loop reads logind's limit only at start and after a wake.
    #[test]
    fn the_lock_is_the_first_step_of_a_sleep_and_the_limit_is_not_read_per_event() {
        assert_eq!(decide(Holding, PrepareForSleep).1[0], RequestLock);
        assert_eq!(decide(Bare, PrepareForSleep).1[0], RequestLock);
        let src = include_str!("sleep_lock.rs");
        let watch = &src[src.find("fn watch(").unwrap()..src.find("pub fn supervise").unwrap()];
        assert_eq!(watch.matches("delay_limit_usec()").count(), 2, "once at start, once after a wake");
        assert!(watch.find("let started").unwrap() < watch.find("hooks.request_lock").unwrap());
    }

    #[test]
    fn the_budget_follows_loginds_limit_under_a_cap() {
        assert_eq!(budget_from_limit(None), CONFIRM_BUDGET);
        assert_eq!(budget_from_limit(Some(5_000_000)), CONFIRM_BUDGET, "5 s less a margin is over the 4 s cap");
        assert_eq!(budget_from_limit(Some(2_000_000)), Duration::from_millis(1250));
        assert_eq!(budget_from_limit(Some(100_000)), FLOOR);
        assert!(budget_from_limit(Some(30_000_000)) <= CONFIRM_BUDGET);
    }

    #[test]
    fn the_status_says_held_or_missing() {
        note(true, None);
        assert_eq!(status_json()["inhibitor"], "held");
        note(false, Some("boom".into()));
        let s = status_json();
        assert_eq!((s["inhibitor"].as_str(), s["last_error"].as_str()), (Some("missing"), Some("boom")));
    }

    /// Ending a run must return at once: the guard closes the connection, which ends the signal
    /// thread, and waits for nobody. It also takes "held" off the status.
    #[test]
    fn ending_a_run_closes_the_bus_and_waits_for_no_other_holder() {
        const SRC: &str = include_str!("sleep_lock.rs");
        let from = SRC.find("impl Drop for Shutdown").expect("the guard");
        let guard = &SRC[from..from + SRC[from..].find("let _shutdown").expect("the guard is made after it")];
        assert!(guard.contains("c.close()"), "the guard closes the connection");
        assert!(!guard.contains(concat!(".graceful", "_shutdown()")), "it must not wait for the other references");
        assert!(guard.contains("note(false"), "the status stops saying the inhibitor is held");
    }

    #[test]
    fn only_logind_saying_no_sleep_is_being_prepared_makes_an_announcement_stale() {
        assert_eq!(route(true, Some(false), false), Route::StalePrepare);
        assert_eq!(route(true, Some(true), false), Route::Prepare, "a real sleep");
        assert_eq!(route(true, None, false), Route::Prepare, "unreadable: lock");
        assert_eq!(route(false, None, false), Route::Wake);
        assert_eq!(route(false, Some(false), true), Route::StaleWake, "the wake of a stale pair");
        assert_eq!(route(false, None, false), Route::Wake, "any other wake still locks if need be");
        // The pending wake is owed only after a skipped stale prepare, and a real sleep clears it.
        assert!(wake_pending_after(Route::StalePrepare, true, false));
        assert!(!wake_pending_after(Route::StalePrepare, false, false));
        assert!(!wake_pending_after(Route::Prepare, false, true), "a real sleep clears a wake that never came");
        assert!(!wake_pending_after(Route::StaleWake, false, true));
        assert!(wake_pending_after(Route::Wake, false, true), "an ordinary wake leaves it as it was");
    }

    #[test]
    fn a_note_closes_things_at_once_and_once_per_note() {
        assert_eq!(note_action(None, None), (NoteAction::Nothing, None), "no note: nothing");
        assert_eq!(note_action(Some(7), None), (NoteAction::Close, Some(7)), "a note and no signal: close");
        assert_eq!(note_action(Some(7), Some(7)), (NoteAction::Nothing, Some(7)), "the same note again: done once");
        assert_eq!(note_action(Some(9), Some(7)), (NoteAction::Close, Some(9)), "a new note: again");
        assert_eq!(note_action(None, Some(7)), (NoteAction::Nothing, Some(7)));
    }

    #[test]
    fn two_stale_pairs_in_a_row_lock_nothing_and_a_real_sleep_ends_the_stretch() {
        // Stale pair 1: a note, the hook says "back in".
        let r = route(true, Some(false), false);
        let skipped = stale_skip(r, true, false, true);
        assert!(skipped);
        let latch = latch_after(r, skipped, false);
        assert!(latch);
        // Its wake, then stale pair 2: no note any more; logind is asked because of the latch.
        assert_eq!(route(false, None, wake_pending_after(r, skipped, false)), Route::StaleWake);
        let r2 = route(true, Some(false), false);
        let skipped2 = stale_skip(r2, false, latch, false);
        assert!(skipped2, "the second stale pair is skipped too");
        // A stale pair with a fresh note that says held is the hook's call, not the latch's.
        assert!(!stale_skip(r2, false, latch, true));
        // The first real sleep ends the stretch; a stale-looking one after it is judged afresh.
        let real = route(true, Some(true), false);
        assert!(!latch_after(real, false, latch));
        assert!(!stale_skip(r2, false, false, false));
        assert!(!stale_skip(real, true, true, true), "a real sleep is never skipped");
    }

    #[test]
    fn the_menu_sleeps_only_with_a_confirmed_lock() {
        assert!(menu_may_sleep(true).is_ok());
        assert!(menu_may_sleep(false).unwrap_err().contains("not put to sleep"));
    }
}
