//! logind's `Lock` signal for this session (#1958).
//!
//! `loginctl lock-session`, a laptop's lid handler and other tools ask a session to lock by making
//! logind emit `Lock` on that session's object. The shell answers it the way it answers Super+L:
//! it asks for the lock through the same hook, which raises the same lock screen. It never acts on
//! `Unlock`: only the password unlocks. A `Lock` for another session is not this shell's to act on.
//!
//! [`decide`] is the whole decision and is pure; [`keep_listening`] is the loop that feeds it from
//! a connection and [`bus::supervise`] is that loop on the system bus. A missing or dropped bus is
//! not an error the person sees: the loop logs it and tries again, with a growing pause, and says
//! how long it was deaf when it hears again.

/// Where logind keeps the sessions' objects.
const SESSION_PREFIX: &str = "/org/freedesktop/login1/session/";

/// What the shell does about one signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Lock, the way Super+L does.
    Lock,
    /// Nothing.
    Ignore,
}

/// The object path logind gives a session id. logind escapes every byte that is not a letter or
/// a digit as `_` and two lower-case hex digits, and a digit too when it comes first
/// (`sd_bus_path_encode`): session `2` is `_32`.
pub fn session_path(id: &str) -> String {
    let mut path = String::from(SESSION_PREFIX);
    for (i, b) in id.bytes().enumerate() {
        if b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()) {
            path.push(b as char);
        } else {
            path.push_str(&format!("_{b:02x}"));
        }
    }
    path
}

/// Which signal of which session does what. Only `Lock` on this shell's own session locks.
/// `Unlock` never does anything (the password unlocks, not a bus message), and neither does a
/// signal of another session, or one that says no path.
pub fn decide(own_path: &str, signal_path: Option<&str>, member: &str) -> Action {
    match (signal_path, member) {
        (Some(path), "Lock") if !own_path.is_empty() && path == own_path => Action::Lock,
        _ => Action::Ignore,
    }
}

/// The pause before the next try after the bus was missing or dropped: calm, growing, capped.
/// A run that lasted a while was healthy, so the next pause starts over at the shortest.
pub fn next_pause(pause: std::time::Duration, ran_for: std::time::Duration) -> std::time::Duration {
    use std::time::Duration;
    if ran_for > Duration::from_secs(60) {
        Duration::from_secs(1)
    } else {
        (pause * 2).clamp(Duration::from_secs(1), Duration::from_secs(30))
    }
}

/// One signal off the bus, as far as [`decide`] needs it.
pub struct Signal {
    pub path: Option<String>,
    pub member: String,
}

/// Keep listening through [`connect`]'s connections for as long as `pause` says to go on.
///
/// `connect` returns this session's own path and the signals of one connection, which end when the
/// connection does. When there is no connection, or it ends, the loop says so, waits (`pause`
/// gets the length and answers whether to go on) and connects again. When it is heard again, the
/// log says how long it was deaf: a "lock" sent in between is not repeated by logind, so that is
/// the span in which one could have been missed.
pub fn keep_listening<I>(
    mut connect: impl FnMut() -> Result<(String, I), String>,
    on_lock: &dyn Fn(),
    mut pause: impl FnMut(std::time::Duration) -> bool,
) where
    I: Iterator<Item = Signal>,
{
    use std::time::{Duration, Instant};
    let mut wait = Duration::ZERO;
    let mut deaf_since: Option<Instant> = None;
    loop {
        let started = Instant::now();
        let why = match connect() {
            Ok((own, signals)) => {
                if let Some(since) = deaf_since.take() {
                    tracing::info!(deaf_for_s = since.elapsed().as_secs(), "Hearing logind's lock signal again");
                }
                for signal in signals {
                    if decide(&own, signal.path.as_deref(), &signal.member) == Action::Lock {
                        tracing::info!("logind asked this session to lock");
                        on_lock();
                    }
                }
                "the system bus connection closed".to_string()
            }
            Err(e) => e,
        };
        // Decided when the run ends, not after the wait: a drop after a healthy day is tried again in a second.
        wait = next_pause(wait, started.elapsed());
        deaf_since.get_or_insert_with(Instant::now);
        tracing::warn!(%why, retry_in_s = wait.as_secs(), "Not hearing logind's lock signal; trying again");
        if !pause(wait) {
            return;
        }
    }
}

#[cfg(target_os = "linux")]
pub use bus::supervise;

#[cfg(target_os = "linux")]
mod bus {
    use super::*;

    /// This process's own session: logind's answer for our pid, else `XDG_SESSION_ID`.
    fn own_session_path() -> Result<String, String> {
        if let Ok(conn) = crate::power_profile::system_bus() {
            let asked = conn.call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "GetSessionByPID",
                &(std::process::id(),),
            );
            if let Some(path) = asked
                .ok()
                .and_then(|m| m.body().deserialize::<zbus::OwnedObjectPath>().ok())
            {
                return Ok(path.as_str().to_string());
            }
        }
        match std::env::var("XDG_SESSION_ID") {
            Ok(id) if !id.is_empty() => Ok(session_path(&id)),
            _ => Err("this process has no logind session".to_string()),
        }
    }

    /// One connection: this session's path and the signals it brings, until the bus goes away.
    fn connect() -> Result<(String, impl Iterator<Item = Signal>), String> {
        let own = own_session_path()?;
        let conn = crate::bus::Connection::system().map_err(|e| e.to_string())?;
        // Only `Lock`, only of our own session, is asked for from the bus; `decide` checks again.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.login1")
            .interface("org.freedesktop.login1.Session")
            .member("Lock")
            .path(own.as_str())
            .build()
            .map_err(|e| e.to_string())?;
        let signals = conn.messages(rule).map_err(|e| e.to_string())?;
        let signals = signals.flatten().map(|msg| {
            let header = msg.header();
            Signal {
                path: header.path().map(|p| p.as_str().to_string()),
                member: header.member().map(|m| m.as_str().to_string()).unwrap_or_default(),
            }
        });
        Ok((own, signals))
    }

    /// Keep listening: when there is no bus, or it drops, say so once per try and go on, with a
    /// growing pause. Never returns.
    pub fn supervise(on_lock: Box<dyn Fn() + Send>) {
        keep_listening(connect, &*on_lock, |wait| {
            std::thread::sleep(wait);
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const OWN: &str = "/org/freedesktop/login1/session/_32";

    #[test]
    fn lock_of_our_own_session_locks() {
        assert_eq!(decide(OWN, Some(OWN), "Lock"), Action::Lock);
    }

    #[test]
    fn unlock_never_does_anything() {
        assert_eq!(decide(OWN, Some(OWN), "Unlock"), Action::Ignore);
    }

    #[test]
    fn another_sessions_lock_does_nothing() {
        assert_eq!(decide(OWN, Some("/org/freedesktop/login1/session/_33"), "Lock"), Action::Ignore);
        assert_eq!(decide(OWN, None, "Lock"), Action::Ignore);
        assert_eq!(decide("", Some(""), "Lock"), Action::Ignore, "no known session means no lock");
    }

    #[test]
    fn other_members_do_nothing() {
        for m in ["", "lock", "PropertiesChanged", "PrepareForSleep"] {
            assert_eq!(decide(OWN, Some(OWN), m), Action::Ignore, "{m:?}");
        }
    }

    #[test]
    fn session_ids_become_logind_paths() {
        assert_eq!(session_path("2"), OWN);
        assert_eq!(session_path("12"), "/org/freedesktop/login1/session/_312");
        assert_eq!(session_path("c1"), "/org/freedesktop/login1/session/c1");
        assert_eq!(session_path("a-b"), "/org/freedesktop/login1/session/a_2db");
    }

    #[test]
    fn the_pause_grows_to_a_cap_and_starts_over_after_a_healthy_run() {
        let s = Duration::from_secs;
        assert_eq!(next_pause(s(0), s(0)), s(1), "the first");
        assert_eq!(next_pause(s(1), s(0)), s(2));
        assert_eq!(next_pause(s(20), s(0)), s(30));
        assert_eq!(next_pause(s(30), s(0)), s(30));
        assert_eq!(next_pause(s(30), s(120)), s(1));
    }

    fn lock(path: &str) -> Signal {
        Signal { path: Some(path.to_string()), member: "Lock".to_string() }
    }

    /// Runs the loop over `connections` (each a result of one try to connect: its signals, or why
    /// not), with no real pause, and stops after the last. Returns how many locks were heard and
    /// the pauses asked for.
    fn run(connections: Vec<Result<Vec<Signal>, String>>) -> (usize, Vec<Duration>) {
        let heard = std::cell::Cell::new(0);
        let pauses = std::cell::RefCell::new(Vec::new());
        let mut left = connections.into_iter();
        let total = left.len();
        keep_listening(
            || match left.next() {
                Some(Ok(signals)) => Ok((OWN.to_string(), signals.into_iter())),
                Some(Err(why)) => Err(why),
                None => unreachable!("tried again after the last connection"),
            },
            &|| heard.set(heard.get() + 1),
            |wait| {
                pauses.borrow_mut().push(wait);
                pauses.borrow().len() < total
            },
        );
        (heard.get(), pauses.into_inner())
    }

    #[test]
    fn a_bus_that_goes_away_and_comes_back_is_heard_again() {
        let (heard, pauses) = run(vec![
            Ok(vec![lock(OWN)]),
            Err("no system bus".to_string()),
            Err("no system bus".to_string()),
            Ok(vec![lock("/org/freedesktop/login1/session/_33"), lock(OWN)]),
        ]);
        assert_eq!(heard, 2, "the lock before the loss and the lock after it, not the other session's");
        let s = Duration::from_secs;
        assert_eq!(pauses, vec![s(1), s(2), s(4), s(8)], "the pause grows between tries");
    }

    #[test]
    fn no_bus_at_the_start_is_tried_again() {
        let (heard, _) = run(vec![Err("no system bus".to_string()), Ok(vec![lock(OWN)])]);
        assert_eq!(heard, 1);
    }
}
