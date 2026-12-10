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
//! If the lock is not confirmed within [`CONFIRM_BUDGET`] the inhibitor is released anyway: a
//! delay inhibitor cannot hold a sleep past logind's own limit, so the choice is between
//! releasing a moment before logind forces it and being forced. The lock has been *requested*
//! by then, so the machine sleeps with a lock in flight, never silently unlocked: the reason is
//! logged at `error`, and on wake, if the screen is still not locked, it is locked again before
//! anything else. The menu's Suspend and Hibernate do not rely on this: they refuse to sleep at
//! all when the lock is not confirmed (`yantrik-ui/src/control_power.rs`).

use std::time::Duration;

/// How long to wait for the lock to be on screen before giving up the inhibitor. Under logind's
/// default 5 s delay limit, so the release is ours, not a forced one.
pub const CONFIRM_BUDGET: Duration = Duration::from_millis(4000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Awake and holding the inhibitor.
    Holding,
    /// Awake with no inhibitor (taking one failed, or not yet taken).
    Bare,
    /// A sleep was announced; the lock was asked for and is not confirmed yet.
    Locking,
    /// The inhibitor is released and the machine is going (or has gone) to sleep.
    Asleep { lock_confirmed: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// logind's `PrepareForSleep(true)` (going down) or `(false)` (woke).
    PrepareForSleep(bool),
    /// The lock is on screen.
    LockConfirmed,
    /// [`CONFIRM_BUDGET`] ran out first.
    LockTimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    RequestLock,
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
        // Going down: lock first, whether or not an inhibitor is held (if taking one failed,
        // the lock is still asked for, and logind will not wait for it).
        (Holding | Bare, PrepareForSleep(true)) => (Locking, vec![RequestLock]),
        (Locking, LockConfirmed) => (Asleep { lock_confirmed: true }, vec![ReleaseInhibitor]),
        (Locking, LockTimedOut) => (Asleep { lock_confirmed: false }, vec![WarnUnconfirmed, ReleaseInhibitor]),
        // Woke: a new inhibitor for the next sleep; and if the lock was never confirmed, lock now.
        (Asleep { lock_confirmed: true }, PrepareForSleep(false)) => (Holding, vec![TakeInhibitor]),
        (Asleep { lock_confirmed: false }, PrepareForSleep(false)) => (Holding, vec![RequestLock, TakeInhibitor]),
        // A wake with no sleep seen (we started mid-suspend, or missed it): just re-arm.
        (Bare | Locking, PrepareForSleep(false)) => (Holding, vec![TakeInhibitor]),
        (s, _) => (s, vec![]),
    }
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

    /// Run until the bus goes away. `request_lock` asks the shell to lock (it must not block);
    /// `is_locked` says whether the lock is on screen, the same confirmation the Lock action's
    /// screen gives. Blocks: run it on its own thread.
    pub fn watch(request_lock: impl Fn() + Send + 'static, is_locked: impl Fn() -> bool + Send + 'static) -> zbus::Result<()> {
        // No timeout on this connection: it waits for signals.
        let conn = zbus::blocking::Connection::system()?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.login1")?
            .interface("org.freedesktop.login1.Manager")?
            .member("PrepareForSleep")?
            .build();
        let (tx, rx) = mpsc::channel::<bool>();
        let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None)?;
        std::thread::spawn(move || {
            for msg in signals.flatten() {
                if let Ok(going_down) = msg.body().deserialize::<bool>() {
                    if tx.send(going_down).is_err() {
                        return;
                    }
                }
            }
        });
        let mut held = take_inhibitor().ok();
        let mut state = if held.is_some() { State::Holding } else { State::Bare };
        if held.is_none() {
            tracing::error!("Could not take a sleep inhibitor: a sleep will not wait for the lock (it is still asked for)");
        }
        while let Ok(going_down) = rx.recv() {
            let mut queue = vec![Event::PrepareForSleep(going_down)];
            while let Some(event) = queue.pop() {
                let (next, steps) = decide(state, event);
                state = next;
                for step in steps {
                    match step {
                        Step::RequestLock => {
                            request_lock();
                            if state == State::Locking {
                                let deadline = std::time::Instant::now() + CONFIRM_BUDGET;
                                while !is_locked() && std::time::Instant::now() < deadline {
                                    std::thread::sleep(Duration::from_millis(25));
                                }
                                queue.push(if is_locked() { Event::LockConfirmed } else { Event::LockTimedOut });
                            }
                        }
                        Step::TakeInhibitor => {
                            held = take_inhibitor().map_err(|e| tracing::error!(%e, "Could not take a sleep inhibitor")).ok();
                            if held.is_none() {
                                state = State::Bare;
                            }
                        }
                        Step::ReleaseInhibitor => drop(held.take()),
                        Step::WarnUnconfirmed => tracing::error!(
                            budget_ms = CONFIRM_BUDGET.as_millis() as u64,
                            "Sleeping with the lock requested but not confirmed in time; it is locked again on wake if it is still not up"
                        ),
                    }
                }
            }
        }
        Ok(())
    }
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

#[cfg(target_os = "linux")]
pub use bus::{take_inhibitor, watch};

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;
    use State::*;
    use Step::*;

    #[test]
    fn prepare_then_lock_then_release_in_that_order() {
        let (s, steps) = decide(Holding, PrepareForSleep(true));
        assert_eq!((s, steps), (Locking, vec![RequestLock]), "the inhibitor is still held while locking");
        let (s, steps) = decide(s, LockConfirmed);
        assert_eq!((s, steps), (Asleep { lock_confirmed: true }, vec![ReleaseInhibitor]));
    }

    #[test]
    fn an_unconfirmed_lock_is_logged_and_released_and_relocked_on_wake() {
        let (s, _) = decide(Holding, PrepareForSleep(true));
        let (s, steps) = decide(s, LockTimedOut);
        assert_eq!(steps, vec![WarnUnconfirmed, ReleaseInhibitor], "never silent");
        assert_eq!(s, Asleep { lock_confirmed: false });
        let (s, steps) = decide(s, PrepareForSleep(false));
        assert_eq!((s, steps), (Holding, vec![RequestLock, TakeInhibitor]));
    }

    #[test]
    fn wake_rearms_with_a_new_inhibitor() {
        let (s, steps) = decide(Asleep { lock_confirmed: true }, PrepareForSleep(false));
        assert_eq!((s, steps), (Holding, vec![TakeInhibitor]));
        // and the cycle runs again
        assert_eq!(decide(s, PrepareForSleep(true)).0, Locking);
    }

    #[test]
    fn without_an_inhibitor_the_lock_is_still_asked_for() {
        assert_eq!(decide(Bare, PrepareForSleep(true)), (Locking, vec![RequestLock]));
        assert_eq!(decide(Bare, PrepareForSleep(false)), (Holding, vec![TakeInhibitor]));
    }

    #[test]
    fn stray_events_change_nothing() {
        assert_eq!(decide(Holding, LockConfirmed), (Holding, vec![]));
        assert_eq!(decide(Holding, LockTimedOut), (Holding, vec![]));
        assert_eq!(decide(Holding, PrepareForSleep(false)), (Holding, vec![]));
        assert_eq!(decide(Asleep { lock_confirmed: true }, PrepareForSleep(true)), (Asleep { lock_confirmed: true }, vec![]));
    }

    #[test]
    fn the_menu_sleeps_only_with_a_confirmed_lock() {
        assert!(menu_may_sleep(true).is_ok());
        assert!(menu_may_sleep(false).unwrap_err().contains("not put to sleep"));
    }

    #[test]
    fn the_budget_is_inside_loginds_default_delay() {
        assert!(CONFIRM_BUDGET < Duration::from_secs(5));
    }
}
