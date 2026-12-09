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
//! # The ratchet: apps still under the old rule
//!
//! Flipping every app at once would put a card in front of nearly everything, so the apps whose tables have
//! not declared kinds yet are listed, once, in [`NOT_YET_DECLARED`]: they keep being decided by their grade
//! alone ([`table_kind`] answers `None`). The shell publishes the list (`mind_mode.kinds_not_declared`) and the
//! bridge reads it; neither keeps its own. For **every app not on it**, an action with no kind, or a word this OS
//! does not define, is a `change`, and so is an app nobody has heard of. The list only ever shrinks: a test
//! (`the_list_only_shrinks`) fails when an app on it declares a kind (it comes off the list, with a `kinds.rs`
//! table test) and when an app off it has no such test, so an app cannot join it without the test changing in
//! review. Follow-up: declare the apps still on it.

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

/// The surfaces whose tables have not declared kinds yet, by the id they publish (`describe`'s `app`). Notes, Email
/// and Calendar have declared and are not here; the other apps of the framework are, with the shell and the
/// surfaces that are not Rust apps. Only ever shrinks (see the module).
pub const NOT_YET_DECLARED: &[&str] = &[
    "arcade", "blender", "browser", "containers", "documents", "download-manager", "editor", "image-viewer",
    "mind-desk", "music", "network", "notifications", "presentation", "shell", "snippets", "spreadsheet",
    "studio", "system-monitor", "terminal", "weather",
];

/// The kind of `action` of surface `app`, as its `describe` actions publish it: `None` for a surface on
/// [`NOT_YET_DECLARED`] (left to its grade) and for an action the table does not have. For every other
/// surface an action with no kind, or a word this OS does not define, is a `change`: fail closed.
pub fn table_kind(app: &str, actions: &[Value], action: &str) -> Option<ActionKind> {
    if NOT_YET_DECLARED.contains(&app) {
        return None;
    }
    let entry = actions.iter().find(|a| a["name"].as_str() == Some(action))?;
    Some(entry["kind"].as_str().and_then(ActionKind::parse).unwrap_or(ActionKind::Change))
}

#[cfg(test)]
#[path = "action_kind_ratchet_tests.rs"]
mod ratchet;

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
    fn no_kind_is_a_change_except_for_an_app_still_on_the_list() {
        let table = [json!({"name": "a", "kind": "read"}), json!({"name": "b"}), json!({"name": "c", "kind": "tidy"})];
        assert_eq!(table_kind("notes", &table, "a"), Some(ActionKind::Read));
        assert_eq!(table_kind("notes", &table, "b"), Some(ActionKind::Change));
        assert_eq!(table_kind("notes", &table, "c"), Some(ActionKind::Change));
        assert_eq!(table_kind("notes", &table, "missing"), None);
        assert_eq!(table_kind("an-app-nobody-listed", &[json!({"name": "b"})], "b"), Some(ActionKind::Change), "fail closed");
        assert_eq!(table_kind("weather", &table, "b"), None, "on the list: left to its grade");
    }
}
