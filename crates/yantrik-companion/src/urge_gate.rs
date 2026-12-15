//! One gate in front of every model-turn urge, and the memory of what the person dismissed (#1757).
//!
//! A template urge passes idle, quiet hours, deep work, the daily budget and the cooldowns
//! *before* it is said. A model-turn urge (`EXECUTE Task: ...`) used to be run first and
//! gated after, so a closed gate still spent a model call and the selector's quota. This is the
//! same gate, asked before either: [`run_model_urge`] does not call its closure unless it is open.

use std::collections::HashMap;

/// What the gate needs to know, read at the moment of asking.
#[derive(Debug, Clone, Copy)]
pub struct GateInputs {
    /// 0.0 = deep work, 1.0 = free. Below [`DEEP_WORK_BELOW`] the person is not to be interrupted.
    pub interruptibility: f32,
    /// The person's quiet hours are in force now.
    pub quiet_hours: bool,
    /// Today's proactive budget is spent.
    pub over_budget: bool,
    /// A conversation is live (they spoke, or a mind is answering).
    pub conversation_active: bool,
    /// Seconds since the person last did anything; `f64::MAX` when never.
    pub idle_seconds: f64,
}

/// Interruptibility under this is deep work.
pub const DEEP_WORK_BELOW: f32 = 0.5;
/// A live conversation holds proactive output until the person has been quiet this long.
pub const CONVERSATION_QUIET_SECS: f64 = 300.0;

/// Why the gate is closed, or `None` when open.
pub fn closed_reason(g: &GateInputs) -> Option<&'static str> {
    if g.quiet_hours {
        Some("quiet hours")
    } else if g.interruptibility < DEEP_WORK_BELOW {
        Some("deep work mode")
    } else if g.over_budget {
        Some("daily budget exceeded")
    } else if g.conversation_active && g.idle_seconds < CONVERSATION_QUIET_SECS {
        Some("not idle: a conversation is live")
    } else {
        None
    }
}

/// Run `call` (a model turn, or anything that spends quota) only if the gate is open.
/// A closed gate returns its reason and `call` is never invoked.
pub fn run_model_urge<T>(g: &GateInputs, call: impl FnOnce() -> T) -> Result<T, &'static str> {
    match closed_reason(g) {
        Some(why) => Err(why),
        None => Ok(call()),
    }
}

// ── Dismissals ──────────────────────────────────────────────────────────────

/// How long a dismissal holds back the whole family it came from.
pub const DISMISSAL_HOLD_SECS: f64 = 24.0 * 3600.0;

/// The family of an urge key: the instinct, before the first `:` (`socratic:style` -> `socratic`).
pub fn family(key: &str) -> &str {
    key.split(':').next().unwrap_or(key)
}

/// Which families the person dismissed, and when. A dismissal is its own outcome — not "typed
/// something afterwards", not "ignored" — and the next delivery of that family waits it out.
#[derive(Debug, Default, Clone)]
pub struct DismissalLedger {
    at: HashMap<String, f64>,
}

impl DismissalLedger {
    pub fn record(&mut self, key: &str, now: f64) {
        self.at.insert(family(key).to_string(), now);
    }

    /// Whether a delivery under `key` must still wait because its family was dismissed.
    pub fn holds(&self, key: &str, now: f64) -> bool {
        self.at.get(family(key)).is_some_and(|t| now - t < DISMISSAL_HOLD_SECS)
    }

    /// Rebuild from the silence policy's stored outcomes (survives a restart).
    pub fn load(conn: &rusqlite::Connection, now: f64) -> Self {
        let mut ledger = Self::default();
        let since = now - DISMISSAL_HOLD_SECS;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT source, MAX(recorded_at) FROM silence_outcomes
             WHERE outcome = 'dismissed' AND recorded_at >= ?1 GROUP BY source",
        ) {
            if let Ok(rows) = stmt.query_map([since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))) {
                for (source, t) in rows.flatten() {
                    ledger.at.insert(family(&source).to_string(), t);
                }
            }
        }
        ledger
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::silence_policy::{InterventionOutcome, SilencePolicy};
    use std::cell::Cell;

    const OPEN: GateInputs = GateInputs {
        interruptibility: 1.0,
        quiet_hours: false,
        over_budget: false,
        conversation_active: false,
        idle_seconds: 900.0,
    };

    fn calls_with(g: GateInputs) -> (Result<(), &'static str>, u32) {
        let counter = Cell::new(0u32); // the counting fake model
        let r = run_model_urge(&g, || counter.set(counter.get() + 1));
        (r, counter.get())
    }

    #[test]
    fn an_open_gate_makes_exactly_one_call() {
        assert_eq!(calls_with(OPEN), (Ok(()), 1));
    }

    #[test]
    fn a_closed_gate_makes_no_model_call() {
        for (name, g) in [
            ("deep work", GateInputs { interruptibility: 0.3, ..OPEN }),
            ("quiet hours", GateInputs { quiet_hours: true, ..OPEN }),
            ("over budget", GateInputs { over_budget: true, ..OPEN }),
            ("live conversation", GateInputs { conversation_active: true, idle_seconds: 10.0, ..OPEN }),
        ] {
            let (r, calls) = calls_with(g);
            assert!(r.is_err(), "{name} must close the gate");
            assert_eq!(calls, 0, "{name}: no model call may be made");
        }
    }

    #[test]
    fn a_dismissal_is_stored_as_a_dismissal_and_the_family_waits() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        SilencePolicy::ensure_table(&conn);
        let mut policy = SilencePolicy::new();
        policy.record_outcome("socratic:open", InterventionOutcome::Dismissed, &conn);
        let (stored,): (String,) = conn
            .query_row("SELECT outcome FROM silence_outcomes", [], |r| Ok((r.get(0)?,)))
            .unwrap();
        assert_eq!(stored, "dismissed", "not 'ignored', not 'accepted'");
        assert_eq!(SilencePolicy::stats(&conn, 1.0).dismissed, 1);

        let now = crate::silence_policy::now_ts();
        let ledger = DismissalLedger::load(&conn, now);
        assert!(ledger.holds("socratic:other-style", now + 60.0), "same family waits");
        assert!(!ledger.holds("socratic:other-style", now + DISMISSAL_HOLD_SECS + 1.0), "then it may speak");
        assert!(!ledger.holds("humor:x", now + 60.0), "another family is untouched");
    }

    #[test]
    fn the_ledger_records_in_memory_too() {
        let mut l = DismissalLedger::default();
        l.record("check_in:evening", 100.0);
        assert!(l.holds("check_in:morning", 200.0));
        assert!(!l.holds("check_in:morning", 100.0 + DISMISSAL_HOLD_SECS));
    }
}
