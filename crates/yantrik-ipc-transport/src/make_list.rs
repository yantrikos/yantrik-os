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
/// Each is backed by an app-minted take-back: Calendar's `take_back_event`, Notes' `take_back_note` (a
/// note still as Y wrote it goes to the Trash) and Email's `take_back_draft` (a draft never sent is
/// discarded). A make with `take_back: false` asks, and an app whose take-back is withdrawn is set back
/// to `false` here, in this one place.
pub const MAKES: [Make; 3] = [
    Make { app: "calendar", action: "add_event", take_back: true },
    Make { app: "notes", action: "new_note", take_back: true },
    // A draft is never sent: the composer opens and the person sends it.
    Make { app: "email", action: "compose", take_back: true },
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
    #[cfg(test)]
    if FORCED.with(|f| f.borrow().iter().any(|(a, x)| *a == app && *x == action)) {
        return true;
    }
    MAKES.iter().any(|m| m.app == app && m.action == action && !m.take_back)
}

#[cfg(test)]
thread_local! {
    /// Listed makes a test says have lost their take-back, on this thread only.
    static FORCED: std::cell::RefCell<Vec<(&'static str, &'static str)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `f`, with `app.action` as a make whose app returns no take-back.
#[cfg(test)]
pub fn with_no_take_back<T>(app: &'static str, action: &'static str, f: impl FnOnce() -> T) -> T {
    FORCED.with(|v| v.borrow_mut().push((app, action)));
    let out = f();
    FORCED.with(|v| v.borrow_mut().pop());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_make_is_backed_today_and_one_that_loses_its_take_back_asks() {
        for m in &MAKES {
            assert!(is_make(m.app, m.action) && m.take_back && !unbacked(m.app, m.action), "{}.{}", m.app, m.action);
            assert!(with_no_take_back(m.app, m.action, || unbacked(m.app, m.action)), "{}.{}: fails closed", m.app, m.action);
        }
        assert_eq!(MAKES.map(|m| (m.app, m.action)), [("calendar", "add_event"), ("notes", "new_note"), ("email", "compose")]);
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

    /// The door (plan mode's refusal is the shell's, `Modes::decide`; the door's floor is `standard`): a backed make runs; one whose app returns no take-back asks in Ask and
    /// Auto (the bypasses run it, as they run everything not impossible to undo); a change, a send and a delete
    /// ask as their grade says.
    #[test]
    fn the_door_runs_a_backed_make_and_asks_for_one_with_no_take_back() {
        for m in &MAKES {
            for mode in ["ask", "auto", "bypass", "bypass_all"] {
                assert!(at_the_door(mode, m.app, m.action, "standard").is_ok(), "{mode}: {}.{} is backed", m.app, m.action);
            }
            with_no_take_back(m.app, m.action, || {
                for mode in ["ask", "auto"] {
                    let err = at_the_door(mode, m.app, m.action, "standard").unwrap_err();
                    assert!(err.contains("cannot take back"), "{mode}: {err}");
                }
                for mode in ["bypass", "bypass_all"] {
                    assert!(at_the_door(mode, m.app, m.action, "standard").is_ok(), "{mode}");
                }
            });
        }
        assert!(at_the_door("ask", "calendar", "update_event", "sensitive").is_err(), "a change asks");
        assert!(at_the_door("ask", "calendar", "delete_event", "sensitive").is_err(), "a delete asks");
        assert!(at_the_door("auto", "shell", "send_mail", "sensitive").is_err(), "a send asks");
    }
}
