//! A read of what the store holds for one request, for a handler that must check that the card
//! the person pressed is the card it would have raised (`control_door`, #1448). Reads only, and
//! [`withdraw`]: the one way the shell takes back a card whose question is gone.

use super::{clip_at_word, locked, Store, EXPLAINED_CHARS};

/// What one request was raised for and the sentence its card carries, as the store keeps them.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub app: String,
    pub action: String,
    pub args: serde_json::Value,
    pub explained: String,
}

/// A sentence as the store keeps it: the shell's sanitising, then the store's own cut. The same
/// two functions the request goes through, so a comparison with [`Stored::explained`] is exact.
pub(crate) fn as_stored(sentence: &str) -> String {
    let flat = crate::control_approvals::sanitised_explanation(sentence);
    clip_at_word(flat.trim(), EXPLAINED_CHARS)
}

impl Store {
    pub(crate) fn stored(&self, id: &str) -> Option<Stored> {
        let r = self.records.iter().find(|r| r.id == id)?;
        Some(Stored {
            app: r.app.clone(),
            action: r.action.clone(),
            args: r.args.clone(),
            explained: r.explained.clone(),
        })
    }
}

/// The request `id` in this shell's store, whatever its state (a grant is spent before its handler
/// runs, and the record stays).
pub(crate) fn of(id: &str) -> Option<Stored> {
    locked().stored(id)
}

impl Store {
    /// Take back request `id` if it is still waiting: it becomes refused, never granted, and reads as
    /// `Outcome::Withdrawn`. Like `withdraw_for_agent` this only ever makes the desktop less permissive.
    pub(crate) fn withdraw_one(&mut self, id: &str, now: std::time::Instant, at: &str) -> bool {
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else { return false };
        if record.status(now) != super::Status::Pending {
            return false;
        }
        record.state = super::Status::Expired;
        record.withdrawn = true;
        record.decided = Some(now);
        record.decided_at = at.to_string();
        true
    }
}

/// Take back the card `id` while it is still waiting (the person left, or its question timed out).
/// **Never an action on the socket**: the shell's own code calls it (review of #1513, N1 and N6).
/// Whether it was taken back; a card already answered stays as answered.
pub(crate) fn withdraw(id: &str) -> bool {
    locked().withdraw_one(id, std::time::Instant::now(), &super::hhmm())
}

#[cfg(test)]
mod tests {
    use super::super::{Status, Store, Verified};
    use std::time::Instant;

    fn raised(store: &mut Store, now: Instant) -> String {
        store
            .request("y", Verified::default(), "shell", "ask_about_window", serde_json::json!({}), "sensitive", "Send?", "", "", now, "12:00")
            .unwrap()
            .id
    }

    #[test]
    fn a_withdrawn_card_is_refused_and_never_granted() {
        let (mut store, now) = (Store::new(), Instant::now());
        let id = raised(&mut store, now);
        assert!(store.withdraw_one(&id, now, "12:01"));
        assert!(matches!(store.outcome(&id, now), Some((crate::approvals::Outcome::Withdrawn, _))));
        assert!(store.grant(&id, now, "12:02").is_err(), "nobody can press it after");
        assert!(!store.withdraw_one(&id, now, "12:03"), "already withdrawn");
        assert!(!store.withdraw_one("nope", now, "12:03"));
    }

    #[test]
    fn an_answered_card_is_not_withdrawn() {
        let (mut store, now) = (Store::new(), Instant::now());
        let id = raised(&mut store, now);
        store.grant(&id, now, "12:01").unwrap();
        assert!(!store.withdraw_one(&id, now, "12:02"));
        assert_ne!(store.status(&id, now), Some(Status::Expired));
        assert!(matches!(store.outcome(&id, now), Some((crate::approvals::Outcome::Allowed, _))));
    }
}
