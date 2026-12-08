//! #1554: a draft a helper made with `compose` is taken back by the shell's press, and nothing else is.

use serde_json::{json, Value};
use yantrik_app::App;
use yantrik_testing::Call;

use super::compose::type_into_composer;
use super::{act, act_as_the_shell, notice, quiet, started, with_inbox};
use crate::state::Draft;
use crate::Email;

fn made(app: &yantrik_testing::TestApp<Email>) -> Value {
    act(app, "compose", json!({ "to": "mom@example.com", "subject": "Sunday", "body": "Lunch?" })).unwrap()
}

fn press(app: &yantrik_testing::TestApp<Email>, answer: &Value) -> Result<Value, String> {
    let args = &answer["take_back"]["args"];
    act_as_the_shell(app, "take_back_draft", json!({ "id": args["id"], "key": args["key"] }))
}

#[test]
fn compose_answers_with_the_draft_and_a_key_only_this_app_can_make() {
    let app = started(&with_inbox());
    let answer = made(&app);
    let id = answer["object"]["id"].as_str().unwrap().to_string();
    assert_eq!(answer["object"], json!({ "kind": "draft", "id": id, "label": "Sunday" }));
    assert_eq!(answer["take_back"], json!({ "action": "take_back_draft", "args": { "id": id, "key": crate::take_back_key::mint(&id) } }));
    assert_eq!(answer["drafted"], true);
}

#[test]
fn the_take_back_discards_what_compose_made_and_only_the_shell_can_press_it() {
    let mail = with_inbox();
    let app = started(&mail);
    let answer = made(&app);
    let args = &answer["take_back"]["args"];
    assert!(app.act_as(Call::new("take_back_draft", json!({ "id": args["id"], "key": args["key"] })).as_agent("mind:7")).is_err(), "no helper may press it");
    assert!(app.ui(|ui| ui.get_is_composing()));
    let said = press(&app, &answer).unwrap();
    assert_eq!(said["discarded"], "Sunday");
    assert!(!app.ui(|ui| ui.get_is_composing()));
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "");
    assert!(mail.asked_for("email.send_message").is_empty(), "nothing was sent");
    // Pressed again, nothing is there.
    assert!(press(&app, &answer).is_err());
}

#[test]
fn a_wrong_key_or_another_drafts_key_discards_nothing() {
    let app = started(&with_inbox());
    let answer = made(&app);
    let id = answer["object"]["id"].as_str().unwrap();
    for key in [String::new(), "0".repeat(64), crate::take_back_key::mint("draft-other")] {
        assert!(act_as_the_shell(&app, "take_back_draft", json!({ "id": id, "key": key })).is_err());
    }
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "Lunch?", "still there");
}

#[test]
fn an_edited_draft_is_not_taken_back() {
    let app = started(&with_inbox());
    let answer = made(&app);
    type_into_composer(&app, &Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch? Or dinner?".into(), ..Draft::default() });
    quiet(&app);
    assert!(press(&app, &answer).is_err());
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "Lunch? Or dinner?");
}

#[test]
fn a_draft_that_was_already_sent_is_refused_and_nothing_sent_is_touched() {
    let mail = with_inbox().answering("email.send_message", json!({}));
    let app = started(&mail);
    let answer = made(&app);
    app.ui(|ui| ui.invoke_send_email("mom@example.com".into(), "".into(), "".into(), "Sunday".into(), "Lunch?".into()));
    quiet(&app);
    assert_eq!(mail.asked_for("email.send_message").len(), 1);
    let refused = press(&app, &answer).unwrap_err();
    assert!(refused.contains("sent"), "{refused}");
    assert_eq!(mail.asked_for("email.send_message").len(), 1);
    let _ = notice(&app);
}

/// A person's draft kept on file by Cancel, then the composer closed.
fn with_kept_draft(app: &yantrik_testing::TestApp<Email>, d: &Draft) {
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(app, d);
    app.ui(|ui| ui.invoke_cancel_compose());
    quiet(app);
}

fn person_draft() -> Draft {
    Draft { to: "ananya@example.com".into(), cc: "boss@example.com".into(), bcc: "me@example.com".into(), subject: "Plans".into(), body: "Mine.".into() }
}

#[test]
fn compose_with_a_kept_draft_refuses_and_leaves_that_draft_untouched() {
    let app = started(&with_inbox());
    let file = app.paths().data_dir().join(crate::files::DRAFT);
    with_kept_draft(&app, &person_draft());
    let refused = act(&app, "compose", json!({ "to": "mom@example.com", "subject": "Sunday", "body": "Lunch?" })).unwrap_err();
    assert!(refused.contains("saved draft") && refused.contains("Ask the person first"), "{refused}");
    assert!(!app.ui(|ui| ui.get_is_composing()), "nothing was opened");
    assert_eq!(crate::state::load_draft(&file).unwrap(), Some(person_draft()), "their draft on file is as they left it");
    app.ui(|ui| ui.invoke_compose_new());
    assert_eq!((app.ui(|ui| ui.get_compose_cc()).to_string(), app.ui(|ui| ui.get_compose_body()).to_string()), ("boss@example.com".to_string(), "Mine.".to_string()));
}

#[test]
fn compose_over_a_non_empty_open_composer_refuses_and_changes_nothing() {
    let app = started(&with_inbox());
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &person_draft());
    let refused = act(&app, "compose", json!({ "to": "mom@example.com", "subject": "Sunday", "body": "Lunch?" })).unwrap_err();
    assert_eq!(refused, "You have a draft open; I'd replace it. Ask the person first.");
    assert_eq!((app.ui(|ui| ui.get_compose_body()).to_string(), app.ui(|ui| ui.get_compose_bcc()).to_string()), ("Mine.".to_string(), "me@example.com".to_string()));
}

#[test]
fn compose_over_a_kept_draft_that_may_already_have_been_sent_refuses() {
    let mail = with_inbox().answering("email.send_message", json!({}));
    let paths = yantrik_app::Paths::temporary(Email::ID);
    let (app, _) = super::start_at(paths.clone(), &mail, yantrik_app::mind::fake::FakeMind::new());
    quiet(&app);
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &person_draft());
    app.ui(|ui| ui.invoke_send_email("ananya@example.com".into(), "".into(), "".into(), "Plans".into(), "Mine.".into()));
    let _ = app.shutdown();
    drop(app);
    let (again, _) = super::start_at(paths, &mail, yantrik_app::mind::fake::FakeMind::new());
    quiet(&again);
    let refused = act(&again, "compose", json!({ "to": "mom@example.com", "subject": "Sunday", "body": "Lunch?" })).unwrap_err();
    assert!(refused.contains("may already have been sent") || refused.contains("saved draft") || refused.contains("unsent message"), "{refused}");
    assert!(!again.ui(|ui| ui.get_is_composing()));
}

#[test]
fn y_draft_has_no_cc_or_bcc_and_a_take_back_afterwards_leaves_no_residue_for_a_later_draft() {
    let app = started(&with_inbox());
    let answer = made(&app);
    assert_eq!((app.ui(|ui| ui.get_compose_cc()).to_string(), app.ui(|ui| ui.get_compose_bcc()).to_string()), (String::new(), String::new()));
    press(&app, &answer).unwrap();
    assert!(!app.ui(|ui| ui.get_is_composing()));
    // The person writes their own draft next: the old receipt cannot reach it.
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &person_draft());
    assert!(press(&app, &answer).is_err());
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "Mine.");
}

#[test]
fn an_identical_draft_retyped_after_the_original_was_discarded_is_not_taken_back() {
    let app = started(&with_inbox());
    let answer = made(&app);
    app.ui(|ui| ui.invoke_cancel_compose());
    quiet(&app);
    // The person discards what was kept, then types the very same words again.
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch?".into(), ..Draft::default() });
    app.ui(|ui| ui.invoke_cancel_compose());
    quiet(&app);
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &Draft::default());
    app.ui(|ui| ui.invoke_cancel_compose());
    quiet(&app);
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch?".into(), ..Draft::default() });
    assert!(press(&app, &answer).is_err(), "the old receipt names a draft that is gone");
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "Lunch?");
}

#[test]
fn two_composes_of_the_same_words_have_different_ids_and_an_edit_clears_the_nonce() {
    let app = started(&with_inbox());
    let first = made(&app);
    press(&app, &first).unwrap();
    let second = made(&app);
    assert_ne!(first["object"]["id"], second["object"]["id"]);
    type_into_composer(&app, &Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch? x".into(), ..Draft::default() });
    type_into_composer(&app, &Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch?".into(), ..Draft::default() });
    assert!(press(&app, &second).is_err(), "edited and put back is still a different draft");
    assert!(app.model(|m| m.composer.made.is_none()));
}

#[test]
fn compose_while_the_persons_draft_is_still_being_saved_refuses_and_their_draft_is_on_file() {
    let app = started(&with_inbox());
    let file = app.paths().data_dir().join(crate::files::DRAFT);
    app.ui(|ui| ui.invoke_compose_new());
    type_into_composer(&app, &person_draft());
    app.ui(|ui| ui.invoke_cancel_compose());
    // The composer is closed and the Save is still running: `kept` has not changed yet.
    let refused = act(&app, "compose", json!({ "to": "mom@example.com", "subject": "Sunday", "body": "Lunch?" })).unwrap_err();
    assert_eq!(refused, "A draft is being saved; I'd write over it. Ask the person first.");
    quiet(&app);
    assert_eq!(crate::state::load_draft(&file).unwrap(), Some(person_draft()), "theirs is the draft on file");
}

#[test]
fn an_open_composer_edited_after_save_draft_is_not_taken_back_and_the_file_keeps_ys_text() {
    let app = started(&with_inbox());
    let file = app.paths().data_dir().join(crate::files::DRAFT);
    let answer = made(&app);
    app.ui(|ui| ui.invoke_save_draft());
    quiet(&app);
    let ys = Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch?".into(), ..Draft::default() };
    assert_eq!(crate::state::load_draft(&file).unwrap(), Some(ys.clone()));
    // The person keeps typing in the open composer.
    type_into_composer(&app, &Draft { body: "Lunch? Or dinner?".into(), ..ys.clone() });
    let refused = press(&app, &answer).unwrap_err();
    assert!(refused.contains("Nothing was discarded"), "{refused}");
    assert_eq!(crate::state::load_draft(&file).unwrap(), Some(ys), "the file still holds Y's text");
    assert_eq!(app.ui(|ui| ui.get_compose_body()), "Lunch? Or dinner?", "and their edit is still open");
}

#[test]
fn take_back_pressed_while_save_draft_is_still_writing_refuses_and_discards_nothing() {
    let app = started(&with_inbox());
    let file = app.paths().data_dir().join(crate::files::DRAFT);
    let answer = made(&app);
    app.ui(|ui| ui.invoke_save_draft());
    // Before the write lands.
    let refused = press(&app, &answer).unwrap_err();
    assert!(refused.contains("being saved") && refused.contains("Nothing was discarded"), "{refused}");
    quiet(&app);
    // The save landed with Y's text, untouched by the early press, and the receipt still works.
    let ys = Draft { to: "mom@example.com".into(), subject: "Sunday".into(), body: "Lunch?".into(), ..Draft::default() };
    assert_eq!(crate::state::load_draft(&file).unwrap(), Some(ys));
    assert_eq!(press(&app, &answer).unwrap()["discarded"], "Sunday");
    quiet(&app);
    assert_eq!(crate::state::load_draft(&file).unwrap(), None, "now the saved draft is gone");
}

#[test]
fn cancel_on_an_unedited_draft_keeps_the_receipt_good_until_the_write_lands_and_after() {
    let app = started(&with_inbox());
    let file = app.paths().data_dir().join(crate::files::DRAFT);
    let answer = made(&app);
    app.ui(|ui| ui.invoke_cancel_compose());
    // Mid-write: refused for the write, not for a cause nobody knows, and the receipt survives it.
    let refused = press(&app, &answer).unwrap_err();
    assert!(refused.contains("being saved"), "{refused}");
    quiet(&app);
    assert!(crate::state::load_draft(&file).unwrap().is_some(), "Y's draft was kept when the composer closed");
    assert_eq!(press(&app, &answer).unwrap()["discarded"], "Sunday");
    quiet(&app);
    assert_eq!(crate::state::load_draft(&file).unwrap(), None, "the saved draft is cleared");
}

/// Email publishes its take-back by name (#1554), and never as an action a caller can call.
#[test]
fn describe_names_the_take_back_and_does_not_list_it_as_an_action() {
    let app = started(&with_inbox());
    let described = app.describe();
    assert!(described["take_backs"].as_array().unwrap().iter().any(|n| n == "take_back_draft"), "{}", described["take_backs"]);
    assert!(!described["actions"].as_array().unwrap().iter().any(|a| a["name"] == "take_back_draft"));
}
