//! "Make, never change" (#1554): the one list of the actions that make a new thing, and the one
//! question asked of it.
//!
//! Pranab's decision of 7 December 2026: Y may **make** a new thing without a card (a draft, a new
//! calendar event, a new note). Every **change**, every **send** and every **delete** still needs a
//! pressed card. The rule rests on the person being able to take back what was made, so a make
//! action is exempt only while its app **publishes** the take-back for it: the app's own
//! `shell_only` action, listed here by name and published by the app's `describe` under
//! `take_backs` (names only; nothing a caller can press, `app.act` refuses it to everyone).
//!
//! # How the shell reads it
//!
//! `request_approval` reads `describe` (it already does, for the grade), asks [`backed_by`] with the
//! names published there, and hands the answer to `Modes::decide` as `Declared::take_back`. A listed
//! make whose app does not publish its take-back (an installed build from before it existed, a
//! withdrawn one) is treated as an action that "runs whatever it is given": asked about in Ask and
//! Auto, answered by a session rule, never in either bypass. The grade and the app's own "cannot
//! be undone" still decide first: nothing here makes an action *quieter* than its grade says, and
//! nothing off this list is exempt.
//!
//! The door (`gate::decide`) does not read this list: it runs inside the app, which has its own
//! take-back by construction, so the shell's reading of the published surface is the check that can
//! fail.
//!
//! An action that makes something and also changes something else, or that leaves the machine, is
//! not "make" and is not here. A make that would reach an existing item (Email's `compose` over a
//! draft the person has) refuses in the app and does not make anything.

/// One make action and the take-back action its app publishes for it.
pub struct Make {
    pub app: &'static str,
    pub action: &'static str,
    /// The app's `shell_only` take-back action. A `yantrik-ui` test holds this equal to what
    /// `receipts::take_back_for` presses, so a row added there cannot be forgotten here.
    pub take_back: &'static str,
}

/// The make actions that may run without a card. Nothing else is exempt.
pub const MAKES: [Make; 3] = [
    Make { app: "calendar", action: "add_event", take_back: "take_back_event" },
    Make { app: "notes", action: "new_note", take_back: "take_back_note" },
    // A draft is never sent: the composer opens and the person sends it. Only when it reaches nothing.
    Make { app: "email", action: "compose", take_back: "take_back_draft" },
];

/// The folder under Documents where Y puts what it prepared. A file written into it is a make,
/// but it is judged by where it lands, not by an app and action, and it has no take-back row
/// (Discard moves the folder aside, it does not undo a write), so it is not exempt: out of scope here.
///
/// Look only is the shell's and the bridge's to enforce; a raw socket caller still reaches a
/// `standard` action at the door (`gate::SOCKET_FLOOR`, #43), so "Look only makes nothing" holds
/// for callers that go through the shell or the bridge.
pub const PREPARED_DIR: &str = "Prepared";

/// What a card and a receipt say of a listed make whose app gave no take-back.
pub const NO_TAKE_BACK: &str = "It makes something this app has no take-back for, so it asks first and cannot be taken back.";

/// What a receipt says of a listed make that ran with no take-back from its app: it never claims an ask that did not happen.
pub const RECEIPT_NO_TAKE_BACK: &str = "This app gave no take-back for it, so it cannot be taken back.";

/// Whether `app.action` is on the list.
pub fn is_make(app: &str, action: &str) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action)
}

/// The names of the take-back actions the list knows, for an app's `describe` to say which of them it has.
pub fn take_back_actions() -> impl Iterator<Item = &'static str> {
    MAKES.iter().map(|m| m.take_back)
}

/// The list as the shell publishes it to the bridge (`describe shell`, under `mind_mode.make_list`): the one
/// source `yos-mcp` reads, so the bridge's decision cannot name a make this list does not.
pub fn published() -> serde_json::Value {
    MAKES.iter().map(|m| serde_json::json!({ "app": m.app, "action": m.action, "take_back": m.take_back })).collect()
}

/// Whether `app.action` is a listed make whose app publishes its take-back (`published`: the names
/// in its `describe`'s `take_backs`). `false` for anything off the list, which is not this list's to quiet.
pub fn backed_by(app: &str, action: &str, published: &[String]) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action && published.iter().any(|p| p == m.take_back))
}

/// What `describe` publishes beside an action, as the shell reads it for a card, in two fields that cannot be mixed up: the
/// names of the take-backs the app has (only names this OS knows, `take_back_actions()`, so an app cannot smuggle anything
/// else in) and the action's kind (#1576).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Published {
    pub take_backs: Vec<String>,
    /// `None` for an app still on `NOT_YET_DECLARED`; otherwise the kind, `change` when the action declares none.
    pub kind: Option<yantrik_ipc_contracts::action_kind::ActionKind>,
}

/// One read of one `describe` reply, so the take-back and the kind cannot come from two revisions of the app.
pub fn published_facts(app: &str, reply: &serde_json::Value, action: &str) -> Published {
    let known: Vec<&str> = take_back_actions().collect();
    let take_backs = reply["take_backs"].as_array().map(|l| l.iter().filter_map(|n| n.as_str()).filter(|n| known.contains(n)).map(String::from).collect()).unwrap_or_default();
    let kind = reply["actions"].as_array().and_then(|list| yantrik_ipc_contracts::action_kind::table_kind(app, list, action));
    Published { take_backs, kind }
}

/// Whether Ask me first puts a card up for `app.action` by its declared kind (#1576): `None` (a table that has not
/// declared kinds) leaves it to the grade; a `read` runs; a `make` runs only when it is on the list AND its app
/// published the take-back (`take_back`); every `change`, `send` and `delete` asks. The one rule both deciders apply:
/// the shell's `Modes::decide` and the bridge's `guard_act` (held to the same vectors in `make-vectors.json`).
pub fn asks_by_kind(kind: Option<yantrik_ipc_contracts::action_kind::ActionKind>, app: &str, action: &str, take_back: bool) -> bool {
    kind.is_some_and(|k| k.asks(is_make(app, action) && take_back))
}

/// What is wrong with one app's action table as far as kinds go (#1576), for the one test each app runs over its own
/// table: an action with no kind (it would count as `change`, which is safe but is a hole in the declaration), a listed make
/// the app does not declare `make`, and an Ask decision that does not follow from the kind (a `read` that asks, a
/// `change`, `send` or `delete` that does not, a make that asks when listed or runs when not). Empty when it is sound.
pub fn kind_problems(app: &str, specs: &[yantrik_ipc_contracts::control_surface::Action]) -> Vec<String> {
    use yantrik_ipc_contracts::action_kind::ActionKind;
    let mut out = Vec::new();
    for spec in specs {
        let Some(kind) = spec.kind else {
            out.push(format!("{app}.{} declares no kind", spec.name));
            continue;
        };
        if is_make(app, &spec.name) && kind != ActionKind::Make {
            out.push(format!("{app}.{} is a listed make but declares `{}`", spec.name, kind.as_str()));
        }
        // With its take-back published, and without it.
        for backed in [true, false] {
            let asks = asks_by_kind(Some(kind), app, &spec.name, backed);
            let expected = match kind {
                ActionKind::Read => false,
                ActionKind::Make => !(is_make(app, &spec.name) && backed),
                ActionKind::Change | ActionKind::Send | ActionKind::Delete => true,
            };
            if asks != expected {
                out.push(format!("{app}.{} ({}, take_back {backed}) asks {asks}, expected {expected}", spec.name, kind.as_str()));
            }
        }
    }
    for m in MAKES.iter().filter(|m| m.app == app) {
        if !specs.iter().any(|s| s.name == m.action) {
            out.push(format!("{app}.{} is on the make list and not in the table", m.action));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_make_is_backed_only_by_the_take_back_its_app_publishes() {
        for m in &MAKES {
            assert!(is_make(m.app, m.action));
            assert!(backed_by(m.app, m.action, &said(&[m.take_back])), "{}.{}", m.app, m.action);
            assert!(!backed_by(m.app, m.action, &[]), "{}.{}: nothing published fails closed", m.app, m.action);
            assert!(!backed_by(m.app, m.action, &said(&["take_back_something_else"])), "{}.{}", m.app, m.action);
        }
        // Another make's take-back does not back this one.
        assert!(!backed_by("notes", "new_note", &said(&["take_back_event"])));
        assert_eq!(MAKES.map(|m| (m.app, m.action)), [("calendar", "add_event"), ("notes", "new_note"), ("email", "compose")]);
    }

    #[test]
    fn a_change_a_send_and_a_delete_are_not_makes_and_are_never_backed() {
        let all: Vec<String> = take_back_actions().map(String::from).collect();
        for (app, action) in [
            ("calendar", "update_event"), ("calendar", "delete_event"), ("calendar", "push_to_google"),
            ("calendar", "take_back_event"), ("notes", "append"), ("notes", "trash"),
            ("email", "send"), ("email", "mark_read"), ("shell", "send_mail"), ("shell", "change_item"),
        ] {
            assert!(!is_make(app, action) && !backed_by(app, action, &all), "{app}.{action} is not this list's to quiet");
        }
    }

    /// The bridge's fallback for a shell that does not publish the list (`MAKES_IF_UNREAD` in `yos-mcp`) names exactly
    /// these makes, so a make added here and forgotten there fails this test, not a person's Ask.
    #[test]
    fn the_bridges_fallback_names_the_same_makes() {
        let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
        let start = bridge.find("MAKES_IF_UNREAD = (").expect("the fallback is in the bridge");
        let table = bridge[start..].lines().next().unwrap();
        for m in &MAKES {
            assert!(table.contains(&format!("(\"{}\", \"{}\", \"{}\")", m.app, m.action, m.take_back)), "{}.{} is missing from MAKES_IF_UNREAD", m.app, m.action);
        }
        assert_eq!(table.matches("(\"").count(), MAKES.len(), "the bridge names a make this list does not");
        let published = published();
        assert_eq!(published.as_array().unwrap().len(), MAKES.len());
        assert_eq!(published[1], serde_json::json!({ "app": "notes", "action": "new_note", "take_back": "take_back_note" }));
    }

    #[test]
    fn a_kind_decides_the_ask_and_a_make_needs_the_list_and_its_take_back() {
        use yantrik_ipc_contracts::action_kind::ActionKind::*;
        assert!(!asks_by_kind(None, "notes", "append", false), "an undeclared table is left to its grade");
        assert!(!asks_by_kind(Some(Read), "notes", "search", false));
        assert!(!asks_by_kind(Some(Make), "notes", "new_note", true));
        assert!(asks_by_kind(Some(Make), "notes", "new_note", false), "no take-back published");
        assert!(asks_by_kind(Some(Make), "notes", "copy", true), "a make that is not on the list is not exempt");
        // An app cannot put a kind, or anything else, in the take-back names (review of #1584, finding 4).
        let sneaky = serde_json::json!({ "take_backs": ["kind:read", "take_back_note"], "actions": [{ "name": "append", "kind": "change" }] });
        let facts = published_facts("notes", &sneaky, "append");
        assert_eq!((facts.take_backs, facts.kind), (vec!["take_back_note".to_string()], Some(Change)));
        for k in [Change, Send, Delete] {
            assert!(asks_by_kind(Some(k), "notes", "append", true));
        }
        let reply = serde_json::json!({ "take_backs": ["take_back_note"], "actions": [{ "name": "new_note", "kind": "make" }, { "name": "append" }] });
        assert_eq!(published_facts("notes", &reply, "new_note").kind, Some(Make));
        assert_eq!(published_facts("notes", &reply, "append").kind, Some(Change));
        assert!(backed_by("notes", "new_note", &published_facts("notes", &reply, "new_note").take_backs));
        let bare = serde_json::json!({ "actions": [{ "name": "append" }] });
        assert_eq!(published_facts("notes", &bare, "append").kind, Some(Change), "no kind in a declared app is a change");
        assert_eq!(published_facts("an-app-nobody-listed", &bare, "append").kind, Some(Change), "so is an unknown app");
        assert_eq!(published_facts("weather", &bare, "append").kind, None, "an app still on the list is left to its grade");
    }

    #[test]
    fn a_file_in_prepared_is_not_on_the_list() {
        assert_eq!(PREPARED_DIR, "Prepared");
        assert!(!MAKES.iter().any(|m| m.app == "files" || m.action.contains("write")));
    }
}
