//! What an action DOES to the person's things, declared once on the action (#1576).
//!
//! Pranab's rule: Y may **make** a new thing without a card, but every **change**, every **send**
//! and every **delete** needs one. The rule used to rest on the grade (`standard` ran unasked in
//! Ask me first even when it changed, deleted or sent something) and on a hand-kept list of makes.
//! Now each action says what it is, on the `Action` builder, and both deciders read that one word
//! out of the app's published `describe`: the shell's `Modes::decide` and the bridge's `guard_act`.
//! Neither keeps a list of its own.
//!
//! | kind     | what it is                                                        | Ask me first |
//! |----------|-------------------------------------------------------------------|--------------|
//! | `read`   | looks, searches, moves the window; changes nothing kept           | runs         |
//! | `make`   | puts a NEW thing in being (a note, an event, a draft)             | runs with a receipt when the app publishes its take-back (`make_list`); else asks |
//! | `change` | alters something that already exists                              | asks         |
//! | `send`   | sends the person's words or data off the machine                  | asks         |
//! | `delete` | removes or discards something                                     | asks         |
//!
//! An action that declares no kind counts as `change`: the rule fails closed. A read that sends what
//! it is given off the machine is a `send`: `email.search` hands its query to the mail server (see
//! `apps/email/src/intents.rs` for the decision and why).
//!
//! # Tables that have not declared yet
//!
//! The rule is applied per app table, and a table that publishes no kind on ANY of its actions has
//! not been moved over yet: it keeps being decided by its grade alone ([`table_kind`] answers
//! `None`). The moment one action in a table declares a kind, every action in it that does not is
//! a `change`. Notes, Email and Calendar have declared; a test per table holds that none is missing.

use serde_json::Value;

/// What an action does. See the module's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Read,
    Make,
    Change,
    Send,
    Delete,
}

impl ActionKind {
    /// The word `describe` publishes.
    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::Read => "read",
            ActionKind::Make => "make",
            ActionKind::Change => "change",
            ActionKind::Send => "send",
            ActionKind::Delete => "delete",
        }
    }

    /// The kind a published word names; `None` for a word this OS does not define.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Read, Self::Make, Self::Change, Self::Send, Self::Delete].into_iter().find(|k| k.as_str() == word)
    }

    /// Whether Ask me first puts a card in front of the person for this kind. A `make` asks unless it is
    /// `quiet`: listed in `make_list` AND its app publishes the take-back. Everything but `read` and a quiet
    /// make asks.
    pub fn asks(self, quiet_make: bool) -> bool {
        match self {
            ActionKind::Read => false,
            ActionKind::Make => !quiet_make,
            ActionKind::Change | ActionKind::Send | ActionKind::Delete => true,
        }
    }
}

/// The kind of `action` as an app's `describe` actions publish it, or `None` when the table has not
/// declared kinds yet (no action in it carries one). Inside a declared table an action with no kind, or a
/// word this OS does not define, is a `change`: fail closed.
pub fn table_kind(actions: &[Value], action: &str) -> Option<ActionKind> {
    if !actions.iter().any(|a| a.get("kind").is_some()) {
        return None;
    }
    let entry = actions.iter().find(|a| a["name"].as_str() == Some(action))?;
    Some(entry["kind"].as_str().and_then(ActionKind::parse).unwrap_or(ActionKind::Change))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_kind_round_trips_and_an_unknown_word_is_not_one() {
        for k in [ActionKind::Read, ActionKind::Make, ActionKind::Change, ActionKind::Send, ActionKind::Delete] {
            assert_eq!(ActionKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(ActionKind::parse("tidy"), None);
    }

    #[test]
    fn only_a_read_and_a_backed_make_run_in_ask() {
        assert!(!ActionKind::Read.asks(false));
        assert!(!ActionKind::Make.asks(true));
        assert!(ActionKind::Make.asks(false));
        for k in [ActionKind::Change, ActionKind::Send, ActionKind::Delete] {
            assert!(k.asks(true) && k.asks(false));
        }
    }

    #[test]
    fn no_kind_in_a_declared_table_is_a_change_and_an_undeclared_table_is_left_to_its_grade() {
        let declared = [json!({"name": "a", "kind": "read"}), json!({"name": "b"}), json!({"name": "c", "kind": "tidy"})];
        assert_eq!(table_kind(&declared, "a"), Some(ActionKind::Read));
        assert_eq!(table_kind(&declared, "b"), Some(ActionKind::Change));
        assert_eq!(table_kind(&declared, "c"), Some(ActionKind::Change));
        assert_eq!(table_kind(&declared, "missing"), None);
        assert_eq!(table_kind(&[json!({"name": "b"})], "b"), None);
    }
}
