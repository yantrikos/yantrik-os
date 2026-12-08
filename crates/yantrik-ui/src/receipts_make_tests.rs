//! #1554, make never change: the list of exempt make actions (`yantrik_ipc_transport::make_list`)
//! and the receipts' take-back table (`take_back_for`) say the same thing.
use super::*;
use yantrik_ipc_transport::make_list::{is_make, unbacked, MAKES};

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
    object_of(answer).is_some_and(|(object, key)| made_at(f, app, object, &key, &Said { action, claimed: "an agent", verified: "an agent", args_sha: "", grant: "" }))
}

fn probe(app: &str, action: &str) -> bool {
    ["event", "note", "draft", "file"].iter().any(|kind| {
        let object = Object { kind: kind.to_string(), id: "x".into(), label: "x".into() };
        take_back_for(app, action, &object, &"ab".repeat(32)).is_some()
    })
}

/// A row added to `take_back_for` and forgotten in the list (or the other way round) fails here, so
/// the shell never runs unasked something the receipt cannot take back.
#[test]
fn a_make_action_is_marked_backed_exactly_when_the_receipts_have_a_take_back_for_it() {
    for m in &MAKES {
        assert_eq!(m.take_back, probe(m.app, m.action), "{}.{}: the list and take_back_for disagree", m.app, m.action);
        assert_eq!(unbacked(m.app, m.action), !m.take_back);
    }
}

/// Nothing outside the list has a take-back row that the list leaves out: a row for a new make action
/// is a prompt to add it to the list, in the one place.
#[test]
fn every_action_with_a_take_back_row_is_on_the_make_list() {
    for (app, action) in [("calendar", "add_event"), ("calendar", "update_event"), ("calendar", "delete_event"), ("notes", "new_note"), ("email", "compose"), ("notes", "append")] {
        if probe(app, action) {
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
