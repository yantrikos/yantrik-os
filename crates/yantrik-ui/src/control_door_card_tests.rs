//! The door card as the person reads it (#1455): `shown`'s escapes are drawn once.
use super::shown;
use crate::approvals::{Card, Status, Verified};

fn drawn(sentence: &str) -> String {
    let card = Card {
        id: "appr-1".into(),
        requester: "pi 0.87".into(),
        verified: Verified::default(),
        app: "files".into(),
        action: "import_from_door".into(),
        grade: "dangerous".into(),
        purpose: "Bring a changed file out of the door.".into(),
        summary: "Bring a changed file out of the door.".into(),
        args: vec![],
        target: String::new(),
        explained: crate::approvals::stored::as_stored(sentence),
        warning: String::new(),
        said: String::new(),
        open_ended: false,
        caller_says: String::new(),
        can_session: false,
        wording: Default::default(),
        status: Status::Pending,
        record: String::new(),
        decided_at: String::new(),
        session: false,
        was: None,
        age_secs: 1,
    };
    crate::control_approvals::row_for(card)
        .explained
        .to_string()
}

#[test]
fn the_card_draws_a_newline_as_one_backslash_and_n() {
    let said = format!("The new text is exactly: {}", shown("a6 added inside\n"));
    assert_eq!(said, "The new text is exactly: a6 added inside\\n");
    assert_eq!(
        drawn(&said),
        said,
        "what the person reads is the stored sentence, one backslash"
    );
    assert!(!drawn(&said).contains("\\\\"));
}

#[test]
fn the_card_draws_a_real_backslash_as_two() {
    let said = format!("The new text is exactly: {}", shown("a\\b"));
    assert_eq!(said, "The new text is exactly: a\\\\b");
    assert_eq!(drawn(&said), said);
}

#[test]
fn a_sentence_cannot_smuggle_a_control_character_onto_the_card() {
    use crate::approval_wording::visible_sentence;
    assert_eq!(visible_sentence("a\nb\u{202e}c\\n"), "a\\nb<U+202E>c\\n");
}
