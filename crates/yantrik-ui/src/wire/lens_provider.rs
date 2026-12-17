//! A transport failure in the Lens never hands the person's text to another
//! mind. Suggest a choice only with evidence that the mind recently answered.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const RECENT: i64 = 15 * 60;
type Outcome = (i64, bool);
static TURNS: LazyLock<Mutex<HashMap<String, Outcome>>> = LazyLock::new(Default::default);

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

pub(super) fn record(id: &str, answered: bool) {
    if let Ok(mut turns) = TURNS.lock() {
        let at = now();
        turns.retain(|_, (when, _)| at.saturating_sub(*when) <= RECENT);
        turns.insert(id.to_string(), (at, answered));
    }
}

// The gateway also sees calls outside the Lens. A newer failure rules out
// an older success. At equal timestamps prefer the completed Lens turn.
fn recent_success(at: i64, turn: Option<Outcome>, gateway: Option<Outcome>) -> Option<i64> {
    let (when, ok) = match (turn, gateway) {
        (Some(t), Some(g)) if g.0 > t.0 => g,
        (Some(t), _) => t,
        (_, g) => g?,
    };
    (ok && (0..=RECENT).contains(&at.saturating_sub(when))).then_some(when)
}

pub(super) fn transport_failure(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    ["connect proxy failed", "connection refused", "connection timed out", "connection reset",
     "could not reach", "couldn't connect", "failed to connect", "timeout: connect",
     "timeout: resolve", "timed out: connect", "timed out: resolve", "dns error",
     "network is unreachable", "upstream_502", "bad gateway", "http 502", "http 504"]
        .iter().any(|s| lower.contains(s))
}

fn sentence(name: Option<&str>) -> String {
    match name {
        Some(other) => format!("This mind couldn’t reach its provider — try {other} in the mind picker."),
        None => "This mind couldn’t reach its provider — try again or choose another mind.".into(),
    }
}

pub(super) fn offer(current: &str) -> String {
    record(current, false);
    let Some(host) = super::harness::host() else { return sentence(None) };
    let at = now();
    let other = host.list().into_iter()
        .filter(|e| e.id != current && e.takes_turns && !e.name.trim().is_empty())
        .filter_map(|e| {
            let turn = TURNS.lock().ok()?.get(&e.id).copied();
            let call = crate::gateway::log().last_for(&e.id).map(|c| (c.at, c.ok()));
            let when = recent_success(at, turn, call)?;
            Some((when, e.name))
        })
        .max_by_key(|(when, _)| *when);
    sentence(other.as_ref().map(|(_, name)| name.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_failure_disqualifies_a_previous_answer() {
        assert_eq!(recent_success(200, Some((180, true)), Some((199, false))), None);
        assert_eq!(recent_success(200, Some((200, false)), Some((190, true))), None);
        assert_eq!(recent_success(200, Some((195, true)), Some((190, false))), Some(195));
    }

    #[test]
    fn stale_unknown_and_future_answers_are_not_recommendations() {
        assert_eq!(recent_success(1000, None, Some((1, true))), None);
        assert_eq!(recent_success(1000, None, None), None);
        assert_eq!(recent_success(1000, Some((1001, true)), None), None);
        assert_eq!(recent_success(1000, None, Some((980, true))), Some(980));
    }

    #[test]
    fn proxy_diagnostics_do_not_reach_the_bubble() {
        assert!(transport_failure("CONNECT proxy failed: 502/502"));
        assert!(transport_failure("connection refused"));
        assert!(!transport_failure("Please sign in to continue"));
        assert!(!transport_failure("The person cancelled this turn"));
        assert!(sentence(Some("Hermes")).contains("try Hermes"));
        assert!(!sentence(None).contains("Hermes"));
        assert!(!sentence(None).contains("502"));
    }
}
