//! #1554: what the shell says when a listed make has no take-back to stand on.
//!
//! A make (`yantrik_ipc_transport::make_list`) runs without a card only while its app publishes the
//! take-back for it. When it asks for want of one, the card says why in the door's old sentence, so a
//! person is not shown a question about a `standard` action with no reason given; the card's warning
//! line (`approvals::warning_for`) reads only the grade and the app's sentence, so the line goes with
//! the notes the shell adds beside them (the card's `discrepancies`).

use yantrik_ipc_transport::make_list::{is_make, NO_TAKE_BACK};

/// The notes a card carries beside the asker: the grade's own note when it has one, and a listed
/// make's missing take-back (`backed` is `Declared::take_back`).
pub fn push_notes(notes: &mut Vec<String>, grade_note: String, app: &str, action: &str, backed: bool) {
    if !grade_note.is_empty() {
        notes.push(grade_note);
    }
    if is_make(app, action) && !backed {
        notes.push(NO_TAKE_BACK.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_make_with_no_take_back_says_so_and_nothing_else_does() {
        let mut notes = Vec::new();
        push_notes(&mut notes, String::new(), "notes", "new_note", false);
        assert_eq!(notes, [NO_TAKE_BACK]);
        let mut backed = Vec::new();
        push_notes(&mut backed, String::new(), "notes", "new_note", true);
        push_notes(&mut backed, String::new(), "calendar", "update_event", false);
        assert!(backed.is_empty(), "a backed make, and an action off the list, add nothing");
        let mut graded = Vec::new();
        push_notes(&mut graded, "the grade differs".into(), "email", "compose", false);
        assert_eq!(graded, ["the grade differs".to_string(), NO_TAKE_BACK.to_string()]);
    }
}
