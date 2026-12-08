//! #1554: the shell's take-back of a note a helper made. It moves the note to the Trash, recoverable, and only
//! while the note still says what the helper wrote.

use serde_json::{json, Value};
use yantrik_testing::{Call, TestApp};

use super::{act, autosave, note, settle, started};
use crate::Notes;

fn press(app: &TestApp<Notes>, id: &str, key: &str) -> Result<Value, String> {
    let pending = app.act_as(Call::new("take_back_note", json!({ "id": id, "key": key })).pressed().as_the_shell())?;
    settle(app);
    pending.settle()
}

/// A note a helper made, and what it answered with.
fn made(app: &TestApp<Notes>) -> (String, String) {
    let answer = note(app, "Dentist", "Tuesday at 3");
    let back = &answer["take_back"];
    assert_eq!(back["action"], json!("take_back_note"));
    (answer["filename"].as_str().unwrap().to_string(), back["args"]["key"].as_str().unwrap().to_string())
}

#[test]
fn new_note_answers_with_the_object_and_a_take_back_the_receipt_can_keep() {
    let app = started();
    let answer = note(&app, "Dentist", "Tuesday at 3");
    assert_eq!(answer["object"], json!({ "kind": "note", "id": answer["filename"], "label": "Dentist" }));
    let key = answer["take_back"]["args"]["key"].as_str().unwrap();
    assert!(key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(answer["take_back"]["args"]["id"], answer["filename"]);
}

#[test]
fn the_take_back_moves_the_note_to_the_trash_where_restore_can_find_it() {
    let app = started();
    let (id, key) = made(&app);
    let said = press(&app, &id, &key).expect("taken back");
    assert_eq!((said["trashed"].as_str(), said["in_trash"].as_bool()), (Some("Dentist"), Some(true)));
    assert!(app.model({ let id = id.clone(); move |m| m.library.iter().any(|n| n.id == id && n.trash) }), "it is in the Trash, not gone");
    assert!(!app.model({ let id = id.clone(); move |m| m.vault.dir().join(&id).exists() }));
    // And a second press finds it in the Trash and moves nothing.
    assert!(press(&app, &id, &key).is_err());
}

#[test]
fn a_wrong_key_or_another_notes_key_takes_nothing_back() {
    let app = started();
    let (id, key) = made(&app);
    let other = note(&app, "Groceries", "milk");
    let other_key = other["take_back"]["args"]["key"].as_str().unwrap().to_string();
    for bad in ["", &"0".repeat(64), &other_key] {
        assert!(press(&app, &id, bad).is_err(), "{bad}");
    }
    assert!(press(&app, "note-unknown.md", &key).is_err(), "a note that is not there");
    assert!(app.model(|m| m.library.iter().filter(|n| !n.trash).count() == 2));
}

#[test]
fn a_note_edited_since_is_the_persons_and_is_refused_with_a_reason() {
    let app = started();
    let (id, key) = made(&app);
    act(&app, "append", json!({ "text": "and bring the card" })).unwrap();
    act(&app, "save", json!({})).unwrap();
    autosave(&app);
    let why = press(&app, &id, &key).unwrap_err();
    assert!(why.contains("not as it was made"), "{why}");
    assert!(app.model({ let id = id.clone(); move |m| m.library.iter().any(|n| n.id == id && !n.trash) }), "it stays in the library");
}

#[test]
fn text_typed_and_not_saved_is_refused_too() {
    let app = started();
    let (id, key) = made(&app);
    act(&app, "append", json!({ "text": "typed, not saved" })).unwrap();
    let why = press(&app, &id, &key).unwrap_err();
    assert!(why.contains("not as it was made"), "{why}");
}

#[test]
fn a_take_back_leaves_the_note_the_person_has_open_alone() {
    let app = started();
    let (id, key) = made(&app);
    let other = note(&app, "Groceries", "milk");
    press(&app, &id, &key).expect("taken back");
    assert_eq!(app.model(|m| m.current().map(|c| c.id().to_string())), Some(other["filename"].as_str().unwrap().to_string()));
}

#[test]
fn describe_publishes_the_take_back_by_name_and_not_as_an_action() {
    let app = started();
    let described = app.describe();
    assert_eq!(described["take_backs"], json!(["take_back_note"]));
    assert!(!described["actions"].as_array().unwrap().iter().any(|a| a["name"] == "take_back_note"));
}
