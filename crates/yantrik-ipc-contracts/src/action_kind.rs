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
///
/// One that is on the list may say of single actions that they read, for a request from a phone, which runs
/// nothing else (#2211). At the desk a read asks nobody by its kind, as an action left to its grade does not.
pub fn table_kind(app: &str, actions: &[Value], action: &str) -> Option<ActionKind> {
    let entry = actions.iter().find(|a| a["name"].as_str() == Some(action))?;
    let declared = entry["kind"].as_str().and_then(ActionKind::parse);
    if NOT_YET_DECLARED.contains(&app) {
        return declared.filter(|kind| *kind == ActionKind::Read);
    }
    Some(declared.unwrap_or(ActionKind::Change))
}

/// The apps of the framework that have declared their kinds, by the name the person calls them: the ones the Ask me
/// first words may promise a card for. An app with no action has nothing to ask before and is not named. Built from
/// `FRAMEWORK_APPS` and `not_declared`, never typed out.
fn declared_names(not_declared: &[&str]) -> String {
    let names: Vec<&str> = crate::framework_apps::FRAMEWORK_APPS.iter().filter(|a| a.has_actions && !not_declared.contains(&a.id)).map(|a| a.name).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.to_string(),
        None => String::new(),
    }
}

/// What Ask me first says it asks before, true now: while `not_declared` is not empty only the apps that have declared
/// say "every change, send or delete"; when it is empty, everything does. `long` is the menu's and Settings' sentence,
/// the short one the one-line label's.
pub fn ask_sentence(not_declared: &[&str], long: bool) -> String {
    let take_back = if long { " A new event, note or draft it makes can be taken back. It may correct an event it made itself in this chat without asking, and each correction leaves a receipt with Take back." } else { "" };
    let asks = if long { "It asks" } else { "Asks" };
    if not_declared.is_empty() {
        format!("{asks} before it changes, sends or deletes anything.{take_back}")
    } else {
        format!("{asks} before anything sensitive, and before every change, send or delete in {}.{take_back}", declared_names(not_declared))
    }
}

/// [`ask_sentence`] for the list as it stands, said once.
pub fn ask_meaning() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| ask_sentence(NOT_YET_DECLARED, true))
}

/// The one-line form of [`ask_meaning`], for the label under a mode's name.
pub fn ask_line() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| ask_sentence(NOT_YET_DECLARED, false))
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
    fn the_ask_words_are_chosen_by_whether_the_list_is_empty() {
        let now = ask_sentence(NOT_YET_DECLARED, true);
        assert_eq!(
            now,
            "It asks before anything sensitive, and before every change, send or delete in Calendar, Email and Notes. A new event, note or draft it makes can be taken back. It may correct an event it made itself in this chat without asking, and each correction leaves a receipt with Take back."
        );
        assert_eq!(ask_line(), "Asks before anything sensitive, and before every change, send or delete in Calendar, Email and Notes.");
        assert_eq!(ask_meaning(), now);
        // The list emptied: this change's own sentence, with no app names left to say.
        assert_eq!(ask_sentence(&[], true), "It asks before it changes, sends or deletes anything. A new event, note or draft it makes can be taken back. It may correct an event it made itself in this chat without asking, and each correction leaves a receipt with Take back.");
        assert_eq!(ask_sentence(&[], false), "Asks before it changes, sends or deletes anything.");
        // The names follow the apps that declared: one more app off the list is one more name.
        let fewer: Vec<&str> = NOT_YET_DECLARED.iter().copied().filter(|id| *id != "weather").collect();
        assert!(ask_sentence(&fewer, false).ends_with("in Calendar, Email, Notes and Weather."), "{}", ask_sentence(&fewer, false));
    }

    #[test]
    fn an_app_with_no_action_is_not_named_in_the_ask_words() {
        let resident = crate::framework_apps::by_id("resident").expect("it is an app of the framework");
        assert!(!resident.has_actions);
        assert!(!ask_sentence(NOT_YET_DECLARED, true).contains("Resident"), "it has nothing to ask before");
        assert!(!ask_line().contains("Resident"));
        for app in crate::framework_apps::FRAMEWORK_APPS.iter().filter(|a| a.has_actions && !NOT_YET_DECLARED.contains(&a.id)) {
            assert!(ask_line().contains(app.name), "{} has actions and has declared them: it is named", app.name);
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
        assert_eq!(table_kind("shell", &table, "a"), Some(ActionKind::Read), "but for a read it declares");
        assert_eq!(table_kind("shell", &table, "c"), None);
        assert_eq!(table_kind("shell", &[json!({"name": "d", "kind": "change"})], "d"), None, "and nothing else is taken from it");
    }
}
