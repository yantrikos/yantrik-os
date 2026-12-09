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
    fn a_file_in_prepared_is_not_on_the_list() {
        assert_eq!(PREPARED_DIR, "Prepared");
        assert!(!MAKES.iter().any(|m| m.app == "files" || m.action.contains("write")));
    }
}
