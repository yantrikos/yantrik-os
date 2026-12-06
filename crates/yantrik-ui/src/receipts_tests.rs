use super::*;
use std::os::unix::fs::PermissionsExt;

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-receipts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("receipts.jsonl")
}

fn draft<'a>(app: &'a str, action: &'a str, sha: Option<&'a str>) -> Draft<'a> {
    Draft { source: "unasked", claimed: "a helper", verified: "the program the kernel names", app, action, card: None, args_sha: sha, sent: false, object: None, recipients: vec![] }
}

fn event(id: &str) -> Value {
    json!({ "added": "Review", "object": { "kind": "event", "id": id, "label": "Review" }, "take_back": { "action": "delete_event", "args": { "id": "anything else" } } })
}

/// A receipt for an event a helper added, with its object reported.
fn made(f: &Path, sha: &str) -> String {
    let id = write_at(f, draft("calendar", "add_event", Some(sha))).unwrap();
    object_reported_at(f, "calendar", "add_event", sha, &event("ev-1"));
    id
}

fn confirms(v: Value) -> impl Fn(&TakeBack) -> Result<Value, String> {
    move |_| Ok(v.clone())
}

#[test]
fn the_store_is_private_in_a_folder_of_its_own() {
    let f = file("private");
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&f), 0o600);
    assert_eq!(mode(f.parent().unwrap()), 0o700);
    // Narrowed again at the next write, whatever a umask or a person left.
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    assert_eq!(mode(&f), 0o600);
}

#[test]
fn a_link_in_the_store_is_never_written_through() {
    let f = file("link");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let elsewhere = f.with_file_name("elsewhere");
    std::fs::write(&elsewhere, "keep").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &f).unwrap();
    assert!(write_at(&f, draft("calendar", "add_event", None)).is_none());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep");
}

#[test]
fn ids_are_long_and_never_repeat() {
    let f = file("ids");
    let a = write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let b = write_at(&f, draft("calendar", "add_event", None)).unwrap();
    assert_eq!((a.len(), b.len()), (32, 32));
    assert_ne!(a, b);
}

#[test]
fn a_reported_object_gives_the_take_back_the_table_names_and_not_the_one_the_caller_sent() {
    let f = file("object");
    let id = made(&f, "sha1");
    let r = fold(&f).into_iter().find(|r| r.id == id).unwrap();
    assert_eq!(r.object.as_ref().map(|o| (o.kind.as_str(), o.id.as_str())), Some(("event", "ev-1")));
    assert_eq!(r.take_back, Some(TakeBack { app: "calendar".into(), action: "take_back_event".into(), args: json!({ "id": "ev-1" }) }), "the caller's `delete_event` is ignored");
}

#[test]
fn an_object_is_kept_once_and_only_for_an_action_with_a_take_back() {
    let f = file("once");
    let id = made(&f, "sha1");
    object_reported_at(&f, "calendar", "add_event", "sha1", &event("ev-2"));
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.unwrap().id, "ev-1", "a second report changes nothing");
    let other = write_at(&f, draft("calendar", "delete_event", Some("sha2"))).unwrap();
    object_reported_at(&f, "calendar", "delete_event", "sha2", &event("ev-3"));
    assert!(fold(&f).into_iter().find(|r| r.id == other).unwrap().object.is_none());
    // The wrong hash matches nothing; a kind the table does not name for the action is refused.
    let third = write_at(&f, draft("calendar", "add_event", Some("sha3"))).unwrap();
    object_reported_at(&f, "calendar", "add_event", "nope", &event("ev-4"));
    object_reported_at(&f, "calendar", "add_event", "sha3", &json!({ "object": { "kind": "note", "id": "x.md", "label": "x" } }));
    assert!(fold(&f).into_iter().find(|r| r.id == third).unwrap().object.is_none());
}

#[test]
fn take_back_presses_the_recorded_action_for_that_app_and_marks_it_on_the_confirming_reply() {
    let f = file("press");
    let id = made(&f, "sha1");
    let pressed = Mutex::new(Vec::new());
    let press = |t: &TakeBack| {
        pressed.lock().unwrap().push((t.app.clone(), t.action.clone(), t.args.clone()));
        Ok(json!({ "deleted": "Review", "id": "ev-1" }))
    };
    assert_eq!(take_back_at(&f, &id, &press).unwrap(), "Taken back: Review.");
    assert_eq!(*pressed.lock().unwrap(), [("calendar".to_string(), "take_back_event".to_string(), json!({ "id": "ev-1" }))]);
    let r = fold(&f).into_iter().find(|r| r.id == id).unwrap();
    assert_eq!(r.state, State::TakenBack);
    assert!(r.taken_back_unix.is_some());
    assert!(PRESSING.lock().unwrap().iter().all(|p| p != &id));
}

#[test]
fn a_replayed_forged_or_empty_id_presses_nothing() {
    let f = file("replay");
    let id = made(&f, "sha1");
    let count = Mutex::new(0);
    let press = |_: &TakeBack| {
        *count.lock().unwrap() += 1;
        Ok(json!({ "deleted": "Review" }))
    };
    for forged in ["", "0", &"0".repeat(32), &id.to_uppercase(), &format!("{id} "), "ev-1"] {
        assert!(take_back_at(&f, forged, &press).is_err(), "{forged:?}");
    }
    assert_eq!(*count.lock().unwrap(), 0);
    take_back_at(&f, &id, &press).unwrap();
    assert!(take_back_at(&f, &id, &press).unwrap_err().contains("already"));
    assert_eq!(*count.lock().unwrap(), 1, "the second press never reached the app");
}

#[test]
fn a_reply_that_does_not_confirm_or_an_error_leaves_the_receipt_as_it_was() {
    let f = file("unconfirmed");
    let id = made(&f, "sha1");
    assert!(take_back_at(&f, &id, &confirms(json!({ "accepted": true }))).is_err());
    assert!(take_back_at(&f, &id, &|_: &TakeBack| Err("that is not yours".to_string())).is_err());
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().state, State::Done);
    assert!(take_back_at(&f, &id, &confirms(json!({ "deleted": "Review" }))).is_ok(), "and it can still be taken back");
}

#[test]
fn a_take_back_the_table_does_not_name_is_never_pressed() {
    let f = file("tamper");
    let id = made(&f, "sha1");
    // Someone with the file widens the take-back to another app's action.
    let text = std::fs::read_to_string(&f).unwrap().replace("take_back_event", "delete_event");
    std::fs::write(&f, text).unwrap();
    let count = Mutex::new(0);
    let press = |_: &TakeBack| {
        *count.lock().unwrap() += 1;
        Ok(json!({ "deleted": "x" }))
    };
    // A take-back that came with an object report is derived from the table, not read from the file.
    let held = fold(&f).into_iter().find(|r| r.id == id).unwrap().take_back.unwrap();
    assert_eq!(held.action, "take_back_event");
    // A receipt line itself carrying a wider take-back is refused when pressed.
    let sent = write_at(&f, Draft { object: Some(Object { kind: "event".into(), id: "ev-9".into(), label: "x".into() }), ..draft("calendar", "add_event", None) }).unwrap();
    let text = std::fs::read_to_string(&f).unwrap().replace("\"action\":\"take_back_event\"", "\"action\":\"delete_event\"");
    std::fs::write(&f, text).unwrap();
    assert!(take_back_at(&f, &sent, &press).unwrap_err().contains("not the one"));
    assert_eq!(*count.lock().unwrap(), 0);
}

#[test]
fn a_send_and_a_receipt_without_an_object_cannot_be_taken_back() {
    let f = file("sent");
    let sent = write_at(&f, Draft { sent: true, recipients: vec!["Priya".into()], ..draft("shell", "send_mail", None) }).unwrap();
    let plain = write_at(&f, draft("calendar", "add_event", Some("sha"))).unwrap();
    let press = |_: &TakeBack| -> Result<Value, String> { panic!("pressed") };
    assert!(take_back_at(&f, &sent, &press).unwrap_err().contains("left this machine"));
    assert!(take_back_at(&f, &plain, &press).unwrap_err().contains("cannot"));
}

#[test]
fn a_receipt_is_only_pressed_for_the_app_that_made_it() {
    let f = file("app");
    // Notes' action made a "note" object; a calendar action cannot be given one.
    let id = write_at(&f, draft("notes", "new_note", Some("s"))).unwrap();
    object_reported_at(&f, "notes", "new_note", "s", &json!({ "object": { "kind": "note", "id": "a.md", "label": "A" } }));
    let seen = Mutex::new(None);
    take_back_at(&f, &id, &|t: &TakeBack| {
        *seen.lock().unwrap() = Some((t.app.clone(), t.action.clone()));
        Ok(json!({ "trashed": "A" }))
    })
    .unwrap();
    assert_eq!(seen.lock().unwrap().clone(), Some(("notes".into(), "take_back_note".into())));
}

#[test]
fn a_second_press_while_the_first_waits_is_refused() {
    let f = file("inflight");
    let id = made(&f, "sha1");
    let again = take_back_at(&f, &id, &|_: &TakeBack| {
        let inner = take_back_at(&f, &id, &|_: &TakeBack| panic!("a second press reached the app"));
        assert!(inner.unwrap_err().contains("now"));
        Ok(json!({ "deleted": "Review" }))
    });
    assert!(again.is_ok());
}

#[test]
fn recipients_are_first_names_from_the_cards_quoting() {
    let quoted = |t: &str| Value::String(Value::String(t.into()).to_string());
    let args = json!({ "to": quoted("priya@example.com, Sam Lee <sam@x.com>"), "cc": "lee@x.com" });
    assert_eq!(recipients_of(&args), ["Priya", "Sam", "Lee"]);
}

#[test]
fn a_full_file_is_renamed_whole_and_never_deleted() {
    let f = file("rotate");
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let filler = "x".repeat(FILE_MAX as usize);
    std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(format!("{{\"pad\":\"{filler}\"}}\n").as_bytes()).unwrap();
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let names: Vec<String> = std::fs::read_dir(f.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.starts_with("receipts-") && n.ends_with(".jsonl")), "{names:?}");
    assert_eq!(fold(&f).len(), 1);
}
