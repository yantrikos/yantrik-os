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

// ── #1931, round 3: the line a plain command added to a list ───────────────────────────────────

fn press_line(app: &TestApp<Notes>, args: Value) -> Result<Value, String> {
    let pending = app.act_as(Call::new("take_back_line", args).pressed().as_the_shell())?;
    settle(app);
    pending.settle()
}

fn text_of(app: &TestApp<Notes>) -> String {
    super::state(app)["content"].as_str().unwrap_or_default().to_string()
}

/// An append, and what it answered with.
fn appended_to(app: &TestApp<Notes>, title: &str, text: &str) -> Value {
    act(app, "append", json!({ "title": title, "text": text })).expect("appended")
}

#[test]
fn an_append_answers_with_the_one_press_that_takes_that_line_back() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    let back = &answer["take_back"];
    assert_eq!(back["action"], json!("take_back_line"));
    let args = &back["args"];
    assert!(args["key"].as_str().is_some_and(|k| k.len() == 64 && k.chars().all(|c| c.is_ascii_hexdigit())));
    assert_eq!(args["id"], answer["filename"]);
    assert_eq!(args["added"], json!("- [ ] milk\n"), "exactly what was added, and nothing else");
}

#[test]
fn the_press_takes_back_exactly_that_line_and_leaves_the_rest() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let before = text_of(&app);
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    assert!(text_of(&app).ends_with("- [ ] milk\n"));
    press_line(&app, answer["take_back"]["args"].clone()).expect("taken back");
    assert_eq!(text_of(&app), before, "the note is as it was before the line");
}

#[test]
fn a_line_is_taken_back_with_the_break_that_was_put_before_it() {
    let app = started();
    note(&app, "Plain", "x");
    act(&app, "set_content", json!({ "text": "# Plain\n\nno final newline" })).unwrap();
    let before = text_of(&app);
    let answer = appended_to(&app, "Plain", "milk\n");
    assert_eq!(answer["take_back"]["args"]["added"], json!("\nmilk\n"));
    press_line(&app, answer["take_back"]["args"].clone()).expect("taken back");
    assert_eq!(text_of(&app), before);
}

#[test]
fn a_line_that_something_followed_is_not_taken_back() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    appended_to(&app, "Shopping list", "- [ ] eggs\n");
    let after = text_of(&app);
    let refused = press_line(&app, answer["take_back"]["args"].clone()).unwrap_err();
    assert!(refused.contains("changed") || refused.contains("not as"), "it says why: {refused}");
    assert_eq!(text_of(&app), after, "nothing was removed");
}

#[test]
fn a_line_is_not_taken_back_from_another_note_or_with_another_key_or_text() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    let args = answer["take_back"]["args"].clone();
    let after = text_of(&app);
    for (what, wrong) in [
        ("a key of nothing", json!({ "key": "0".repeat(64) })),
        ("no key", json!({ "key": "" })),
        ("a longer text than was added", json!({ "added": "- [ ] bread\n- [ ] milk\n" })),
        ("another file", json!({ "id": "note-other.md" })),
    ] {
        let mut a = args.clone();
        for (k, v) in wrong.as_object().unwrap() {
            a[k] = v.clone();
        }
        assert!(press_line(&app, a).is_err(), "{what}");
        assert_eq!(text_of(&app), after, "{what}: nothing removed");
    }
    // Another note open: the press does not reach into this one.
    note(&app, "Trip", "ferry\n");
    assert!(press_line(&app, args).is_err());
}

#[test]
fn a_line_is_not_taken_back_once_the_person_has_typed_in_the_note() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    app.model(|_| ());
    // The line was taken back once; the same press again finds the note changed (the line is gone).
    press_line(&app, answer["take_back"]["args"].clone()).expect("taken back once");
    assert!(press_line(&app, answer["take_back"]["args"].clone()).is_err(), "and not twice");
}

#[test]
fn take_back_line_is_the_shells_alone_and_refused_to_every_caller() {
    let app = started();
    note(&app, "Shopping list", "- [ ] bread\n");
    let answer = appended_to(&app, "Shopping list", "- [ ] milk\n");
    let args = answer["take_back"]["args"].clone();
    assert!(app.act("take_back_line", args).is_err(), "`app.act` refuses it");
    let described = app.describe();
    assert!(!described["actions"].as_array().unwrap().iter().any(|a| a["name"] == "take_back_line"), "not published as an action");
    assert_eq!(described["take_backs"], json!(["take_back_note"]), "and not a make, so not on the list of takes-back of makes");
}
