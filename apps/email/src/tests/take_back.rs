//! #1554: a draft a helper made with `compose` is taken back by the shell's press, and nothing else is.

use serde_json::{json, Value};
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
