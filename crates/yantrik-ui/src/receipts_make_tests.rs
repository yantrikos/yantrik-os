//! #1554, make never change: the list of exempt make actions (`yantrik_ipc_transport::make_list`)
//! and the receipts' take-back table (`take_back_for`) say the same thing.
use super::*;
use yantrik_ipc_transport::make_list::{is_make, MAKES};

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-receipts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("receipts.jsonl")
}

fn key() -> String {
    "ab".repeat(32)
}

fn event(id: &str) -> Value {
    json!({ "object": { "kind": "event", "id": id, "label": "Dentist" }, "take_back": { "args": { "id": id, "key": key() } } })
}

fn said(f: &Path, app: &str, action: &str, answer: &Value) -> bool {
    object_of(answer).is_some_and(|(object, key)| made_at(f, app, object, &key, &Said { companion: false, action, claimed: "an agent", verified: "an agent", agent: "", args_sha: "", grant: "" }))
}

/// The take-back action `take_back_for` presses for `app.action`, whatever kind of object it made.
fn pressed_for(app: &str, action: &str) -> Option<String> {
    ["event", "note", "draft", "file"].iter().find_map(|kind| {
        let object = Object { kind: kind.to_string(), id: "x".into(), label: "x".into() };
        take_back_for(app, action, &object, &"ab".repeat(32)).map(|t| t.0.action)
    })
}

/// A row added to `take_back_for` and forgotten in the list (or the other way round, or named differently)
/// fails here, so the shell never lets through something the receipt cannot take back, and the name the app
/// is asked to publish is the one the receipt presses.
#[test]
fn a_make_names_the_take_back_the_receipts_press() {
    for m in &MAKES {
        assert_eq!(pressed_for(m.app, m.action).as_deref(), Some(m.take_back), "{}.{}: the list and take_back_for disagree", m.app, m.action);
    }
}

/// #2031: a correction names the take-back its app publishes, and each correction is an object of its own, so two in a row
/// leave two receipts, each pressing its own step.
#[test]
fn a_correction_leaves_a_receipt_of_its_own_with_the_take_back_its_app_publishes() {
    use yantrik_ipc_transport::make_list::CORRECTIONS;
    for c in &CORRECTIONS {
        let object = Object { kind: "correction".into(), id: "c-1".into(), label: "Moved “Dentist” from 15:00 to 16:30".into() };
        let (press, confirms) = take_back_for(c.app, c.action, &object, &"ab".repeat(32)).expect("a take-back row");
        assert_eq!(press.action, c.take_back);
        assert_eq!(confirms, "restored", "the word Calendar answers a put-back with");
        assert!(take_back_for(c.app, c.action, &Object { kind: "event".into(), id: "c-1".into(), label: String::new() }, &"ab".repeat(32)).is_none(), "an event is not a correction");
        assert!(take_back_for(c.app, c.action, &object, "").is_none(), "no key, no take-back");
    }
    let f = file("two-corrections");
    for i in 1..=2 {
        let id = format!("c-{i}");
        let answer = json!({ "object": { "kind": "correction", "id": id, "label": "Moved “Dentist”" }, "take_back": { "args": { "id": id, "key": key() } } });
        assert!(said(&f, "calendar", "update_own_event", &answer), "correction {i}");
    }
    let made: Vec<_> = fold(&f).into_iter().filter(|r| r.action == "update_own_event").collect();
    assert_eq!(made.len(), 2, "one receipt for each");
    assert!(made.iter().all(|r| r.take_back.is_some()));
}

/// Nothing outside the list has a take-back row that the list leaves out: a row for a new make action
/// is a prompt to add it to the list, in the one place.
#[test]
fn every_action_with_a_take_back_row_is_on_the_make_list() {
    for (app, action) in [("calendar", "add_event"), ("calendar", "update_event"), ("calendar", "delete_event"), ("notes", "new_note"), ("email", "compose"), ("notes", "append")] {
        if pressed_for(app, action).is_some() {
            assert!(is_make(app, action), "{app}.{action} has a take-back, so it must be on the make list");
        }
    }
}

/// Each exempt action leaves a receipt with a take-back when its app says what it made, and none when the app
/// gives no usable key (it asks again, see `mind_mode_make_tests`).
#[test]
fn an_exempt_make_leaves_a_receipt_with_a_take_back_and_one_with_no_key_leaves_none() {
    let f = file("make-never-change");
    for (i, m) in MAKES.iter().enumerate() {
        let kind = match m.app { "calendar" => "event", "notes" => "note", _ => "draft" };
        let id = format!("obj-{i}");
        let answer = json!({ "object": { "kind": kind, "id": id, "label": "Dentist" }, "take_back": { "args": { "id": id, "key": key() } } });
        assert!(said(&f, m.app, m.action, &answer), "{}.{}", m.app, m.action);
        let r = fold(&f).into_iter().find(|r| r.app == m.app && r.action == m.action).expect("a receipt");
        assert_eq!(r.object.as_ref().map(|o| o.id.as_str()), Some(id.as_str()));
        assert!(r.take_back.is_some(), "{}.{} can be taken back", m.app, m.action);
        // No key, no receipt: the take-back is the app's, never made up here.
        let keyless = json!({ "object": { "kind": kind, "id": format!("{id}-b"), "label": "x" }, "take_back": { "args": {} } });
        assert!(!said(&f, m.app, m.action, &keyless), "{}.{}: no key", m.app, m.action);
    }
}

/// A listed make with no receipt object says so in words, not with the bare "cannot".
#[test]
fn a_receipt_for_a_make_with_no_take_back_says_why() {
    let f = file("make-words");
    write_at(&f, Draft { source: "unasked", claimed: "an agent", verified: "an agent", agent: "", companion: false, app: "notes", action: "new_note", card: None, args_sha: None, sent: false, object: None, recipients: vec![] }).unwrap();
    write_at(&f, Draft { source: "unasked", claimed: "an agent", verified: "an agent", agent: "", companion: false, app: "shell", action: "set_theme", card: None, args_sha: None, sent: false, object: None, recipients: vec![] }).unwrap();
    let shown: Vec<_> = fold(&f).iter().map(|r| (r.app.clone(), r.to_json()["take_back"].clone())).collect();
    assert!(shown.contains(&("notes".into(), json!(yantrik_ipc_transport::make_list::RECEIPT_NO_TAKE_BACK))), "{shown:?}");
    assert!(shown.contains(&("shell".into(), json!("cannot"))), "{shown:?}");
}
