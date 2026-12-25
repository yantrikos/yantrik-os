//! logind's `Lock` signal for this session (#1958).
//!
//! `loginctl lock-session`, a laptop's lid handler and other tools ask a session to lock by making
//! logind emit `Lock` on that session's object. The shell answers it the way it answers Super+L:
//! it asks for the lock through the same hook, which raises the same lock screen. It never acts on
//! `Unlock`: only the password unlocks. A `Lock` for another session is not this shell's to act on.
//!
//! [`decide`] is the whole decision and is pure; [`bus::supervise`] is the thin loop that feeds it
//! from the system bus. A missing or dropped bus is not an error the person sees: the loop logs
//! it and tries again, with a growing pause.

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
        (pause * 2).min(Duration::from_secs(30))
    }
}

#[cfg(target_os = "linux")]
pub use bus::supervise;

#[cfg(target_os = "linux")]
mod bus {
    use super::*;
    use std::time::{Duration, Instant};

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
                .and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedObjectPath>().ok())
            {
                return Ok(path.as_str().to_string());
            }
        }
        match std::env::var("XDG_SESSION_ID") {
            Ok(id) if !id.is_empty() => Ok(session_path(&id)),
            _ => Err("this process has no logind session".to_string()),
        }
    }

    /// One run: until the bus goes away. Blocks.
    fn watch(on_lock: &dyn Fn()) -> Result<(), String> {
        let own = own_session_path()?;
        let conn = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
        // Only `Lock`, only of our own session, is asked for from the bus; `decide` checks again.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.login1")
            .map_err(|e| e.to_string())?
            .interface("org.freedesktop.login1.Session")
            .map_err(|e| e.to_string())?
            .member("Lock")
            .map_err(|e| e.to_string())?
            .path(own.as_str())
            .map_err(|e| e.to_string())?
            .build();
        let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None).map_err(|e| e.to_string())?;
        for msg in signals.flatten() {
            let header = msg.header();
            let path = header.path().map(|p| p.as_str().to_string());
            let member = header.member().map(|m| m.as_str().to_string()).unwrap_or_default();
            if decide(&own, path.as_deref(), &member) == Action::Lock {
                tracing::info!("logind asked this session to lock");
                on_lock();
            }
        }
        Ok(())
    }

    /// Keep listening: when there is no bus, or it drops, say so once per try and go on, with a
    /// growing pause. Never returns.
    pub fn supervise(on_lock: Box<dyn Fn() + Send>) {
        let mut pause = Duration::from_secs(1);
        loop {
            let started = Instant::now();
            let why = match watch(&*on_lock) {
                Ok(()) => "the system bus connection closed".to_string(),
                Err(e) => e,
            };
            tracing::warn!(%why, retry_in_s = pause.as_secs(), "Not hearing logind's lock signal; trying again");
            std::thread::sleep(pause);
            pause = next_pause(pause, started.elapsed());
        }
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
        assert_eq!(next_pause(s(1), s(0)), s(2));
        assert_eq!(next_pause(s(20), s(0)), s(30));
        assert_eq!(next_pause(s(30), s(0)), s(30));
        assert_eq!(next_pause(s(30), s(120)), s(1));
    }
}
