//! "Make, never change" (#1554): the one list of the actions that make a new thing, and the one
//! question asked of it.
//!
//! Pranab's decision of 7 December 2026: Y may **make** a new thing without a card (a draft, a new
//! calendar event, a new note). Every **change**, every **send** and every **delete** still needs a
//! pressed card. The rule rests on the person being able to take back what was made, so a make
//! action is exempt only while its app has a take-back for it (`yantrik-ui`'s
//! `receipts::take_back_for`, the receipt's Take back).
//!
//! # How the two deciders read it
//!
//! Both [`gate::decide`](crate::gate::decide) (the door every app's dispatch uses) and the shell's
//! `Modes::decide` ask [`unbacked`], and treat a `true` as they treat an action that "runs whatever
//! it is given": asked about in Ask and Auto, answered by a session rule, never in either bypass.
//! The list is read, never copied, so the door and the shell cannot disagree.
//!
//! # Fails closed
//!
//! A make action on this list whose app has no take-back **asks**. That is not a new kind of card:
//! it is the card the action's grade would not have raised, raised because nothing could undo it.
//! Nothing off this list is exempt, and nothing here makes an action *quieter* than its grade
//! says: the grade and the app's own "cannot be undone" still decide first.
//!
//! An action that makes something and also changes something else, or that leaves the machine, is
//! not "make" and is not here.

/// One make action: the app, the action, and whether the app answers it with a take-back.
pub struct Make {
    pub app: &'static str,
    pub action: &'static str,
    /// The app has a take-back row for this action. A `yantrik-ui` test holds this equal to
    /// `receipts::take_back_for`, so a row added there cannot be forgotten here.
    pub take_back: bool,
}

/// The make actions that may run without a card. Nothing else is exempt.
///
/// Notes and Email have no take-back row yet ("Notes has no row until it keeps a key"), so they ask
/// until they do; flipping `take_back` here, with the row, is the whole of making them exempt.
pub const MAKES: [Make; 3] = [
    Make { app: "calendar", action: "add_event", take_back: true },
    Make { app: "notes", action: "new_note", take_back: false },
    // A draft is never sent: the composer opens and the person sends it.
    Make { app: "email", action: "compose", take_back: false },
];

/// The folder under Documents where Y puts what it prepared. A file written into it is a make,
/// but it is judged by where it lands, not by an app and action, and it has no take-back row
/// (Discard moves the folder aside, it does not undo a write), so it is not exempt yet.
pub const PREPARED_DIR: &str = "Prepared";

/// Whether `app.action` is on the list.
pub fn is_make(app: &str, action: &str) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action)
}

/// Whether `app.action` is a make action with no take-back: it must ask. `false` for anything off
/// the list and for a listed action whose app does have a take-back.
pub fn unbacked(app: &str, action: &str) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action && !m.take_back)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_backed_make_is_exempt() {
        assert!(is_make("calendar", "add_event") && !unbacked("calendar", "add_event"));
        for (app, action) in [("notes", "new_note"), ("email", "compose")] {
            assert!(is_make(app, action) && unbacked(app, action), "{app}.{action} has no take-back, so it asks");
        }
    }

    #[test]
    fn a_change_a_send_and_a_delete_are_not_makes() {
        for (app, action) in [
            ("calendar", "update_event"), ("calendar", "delete_event"), ("calendar", "push_to_google"),
            ("calendar", "take_back_event"), ("notes", "append"), ("notes", "trash"),
            ("email", "send"), ("email", "mark_read"), ("shell", "send_mail"), ("shell", "change_item"),
        ] {
            assert!(!is_make(app, action) && !unbacked(app, action), "{app}.{action} is not exempt, and not this list's to quiet");
        }
    }

    #[test]
    fn a_file_in_prepared_is_not_exempt_without_a_take_back() {
        assert_eq!(PREPARED_DIR, "Prepared");
        assert!(!MAKES.iter().any(|m| m.app == "files" || m.action.contains("write")));
    }

    fn at_the_door(mode: &str, app: &str, action: &str, graded: &str) -> Result<(), String> {
        use crate::gate::{decide, Authority, Mode};
        decide(&Authority { ceiling: "dangerous".into(), mode: Mode::named(mode), granted: false, asks_above: None }, app, action, graded, "Make one")
    }

    /// The door agrees with the shell: a backed make runs in Ask, one with no take-back asks in Ask and Auto,
    /// the bypasses and a grant run it, and a change or delete asks as its grade says.
    #[test]
    fn the_door_asks_for_a_make_with_no_take_back_and_not_for_a_backed_one() {
        for mode in ["ask", "auto", "bypass", "bypass_all"] {
            assert!(at_the_door(mode, "calendar", "add_event", "standard").is_ok(), "{mode}: a backed make runs");
        }
        for (app, action) in [("notes", "new_note"), ("email", "compose")] {
            for mode in ["ask", "auto"] {
                let err = at_the_door(mode, app, action, "standard").unwrap_err();
                assert!(err.contains("cannot take back"), "{mode}: {err}");
            }
            for mode in ["bypass", "bypass_all"] {
                assert!(at_the_door(mode, app, action, "standard").is_ok(), "{mode}");
            }
            assert!(at_the_door("plan", app, action, "standard").is_err(), "plan: nothing is made");
        }
        assert!(at_the_door("ask", "calendar", "update_event", "sensitive").is_err(), "a change asks");
        assert!(at_the_door("ask", "calendar", "delete_event", "sensitive").is_err(), "a delete asks");
        assert!(at_the_door("auto", "shell", "send_mail", "sensitive").is_err(), "a send asks");
    }
}
