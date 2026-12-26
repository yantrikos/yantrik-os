use super::*;
use std::os::unix::fs::PermissionsExt;

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-receipts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("receipts.jsonl")
}

fn draft<'a>(app: &'a str, action: &'a str, sha: Option<&'a str>) -> Draft<'a> {
    Draft { source: "unasked", claimed: "a helper", verified: "the program the kernel names", agent: "", companion: false, app, action, card: None, args_sha: sha, sent: false, object: None, recipients: vec![] }
}

/// #1931 round 3: the press that takes back a line is Notes' own `take_back_line`, built only from what Notes made.
#[test]
fn a_line_is_taken_back_only_by_the_press_built_from_what_notes_answered() {
    let args = json!({ "id": "note-1.md", "key": key(), "added": "- [ ] milk\n" });
    let press = TakeBack::for_a_line(&args).expect("a take-back of a line");
    assert_eq!((press.app(), press.action()), ("notes", "take_back_line"));
    assert_eq!(press.args(), &args);
    for (what, bad) in [
        ("no key", json!({ "id": "note-1.md", "added": "x\n" })),
        ("a key that is not hex", json!({ "id": "note-1.md", "key": "zz".repeat(32), "added": "x\n" })),
        ("a short key", json!({ "id": "note-1.md", "key": "ab", "added": "x\n" })),
        ("a path for a file name", json!({ "id": "../x.md", "key": key(), "added": "x\n" })),
        ("a hidden file", json!({ "id": ".trash", "key": key(), "added": "x\n" })),
        ("no text", json!({ "id": "note-1.md", "key": key(), "added": "" })),
        ("no id", json!({ "key": key(), "added": "x\n" })),
        ("too much text", json!({ "id": "note-1.md", "key": key(), "added": "x".repeat(4001) })),
    ] {
        assert_eq!(TakeBack::for_a_line(&bad), None, "{what}");
    }
    // Extra arguments are not carried: only the three Notes made.
    let extra = json!({ "id": "note-1.md", "key": key(), "added": "x\n", "title": "Other", "command": "rm" });
    assert_eq!(TakeBack::for_a_line(&extra).unwrap().args(), &json!({ "id": "note-1.md", "key": key(), "added": "x\n" }));
}

/// #1989: the press that takes back a note the lane made is Notes' own `take_back_note`, built only from what Notes answered.
#[test]
fn a_note_made_is_taken_back_only_by_the_press_built_from_what_notes_answered() {
    let args = json!({ "id": "note-1.md", "key": key() });
    let press = TakeBack::for_a_note(&args).expect("a take-back of a note");
    assert_eq!((press.app(), press.action()), ("notes", "take_back_note"));
    assert_eq!(press.args(), &args);
    for (what, bad) in [
        ("no key", json!({ "id": "note-1.md" })),
        ("a key that is not hex", json!({ "id": "note-1.md", "key": "zz".repeat(32) })),
        ("a short key", json!({ "id": "note-1.md", "key": "ab" })),
        ("a path for a file name", json!({ "id": "../x.md", "key": key() })),
        ("a hidden file", json!({ "id": ".trash", "key": key() })),
        ("no id", json!({ "key": key() })),
    ] {
        assert_eq!(TakeBack::for_a_note(&bad), None, "{what}");
    }
    let extra = json!({ "id": "note-1.md", "key": key(), "added": "x\n", "command": "rm" });
    assert_eq!(TakeBack::for_a_note(&extra).unwrap().args(), &args, "only the two Notes made");
}

/// The key the app made: 64 hex characters.
fn key() -> String {
    "ab".repeat(32)
}

fn event(id: &str) -> Value {
    json!({ "added": "Review", "object": { "kind": "event", "id": id, "label": "Review" }, "take_back": { "action": "delete_event", "args": { "id": "anything else", "key": key() } } })
}

/// What the app says it made (its answer's `object` and key), as `record_made` hands it on.
fn said(f: &Path, app: &str, action: &str, answer: &Value) -> bool {
    said_with(f, app, action, answer, "", "an agent via yos-mcp")
}

/// [`said`] with the hash of the act's arguments the app sent, and who the shell sorted the caller as.
fn said_with(f: &Path, app: &str, action: &str, answer: &Value, sha: &str, verified: &str) -> bool {
    object_of(answer).is_some_and(|(object, key)| made_at(f, app, object, &key, &Said { companion: false, action, claimed: "an agent via yos-mcp", verified, agent: "", args_sha: sha, grant: "" }))
}

/// A receipt for an event a helper added (a line written for the act), completed by the app's word.
fn made(f: &Path, sha: &str) -> String {
    let id = write_at(f, Draft { claimed: "an agent", ..draft("calendar", "add_event", Some(sha)) }).unwrap();
    assert!(said_with(f, "calendar", "add_event", &event("ev-1"), sha, "an agent"));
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
    assert_eq!(r.take_back, Some(TakeBack { app: "calendar".into(), action: "take_back_event".into(), args: json!({ "id": "ev-1", "key": key() }) }), "the caller's `delete_event` is ignored");
    let shown = r.to_json().to_string();
    assert!(!shown.contains(&key()), "the key is never published: {shown}");
}

#[test]
fn an_object_is_kept_once_and_only_for_an_action_with_a_take_back() {
    let f = file("once");
    let id = made(&f, "sha1");
    // Said again for the same object: one receipt, unchanged. Another object for the same act is its own.
    assert!(said(&f, "calendar", "add_event", &event("ev-1")));
    assert_eq!(fold(&f).iter().filter(|r| r.app == "calendar").count(), 1);
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.unwrap().id, "ev-1");
    assert!(said(&f, "calendar", "add_event", &event("ev-2")));
    assert_eq!(fold(&f).len(), 2, "a second event is a second receipt, not a change to the first");
    // No row in the table for the action, the app or the kind: nothing is written.
    let before = fold(&f).len();
    assert!(!said(&f, "calendar", "delete_event", &event("ev-3")));
    assert!(!said(&f, "notes", "trash", &json!({ "object": { "kind": "note", "id": "x.md", "label": "x" }, "take_back": { "args": { "key": key() } } })));
    assert!(!said(&f, "calendar", "add_event", &json!({ "object": { "kind": "note", "id": "x.md", "label": "x" }, "take_back": { "args": { "key": key() } } })));
    assert_eq!(fold(&f).len(), before);
}

#[test]
fn a_made_thing_with_no_key_or_a_key_that_is_not_hex_is_not_kept() {
    let f = file("nokey");
    let mut keyless = event("ev-1");
    keyless["take_back"]["args"] = json!({ "id": "ev-1" });
    let mut odd = event("ev-1");
    odd["take_back"]["args"]["key"] = json!("not hex");
    assert!(!said(&f, "calendar", "add_event", &keyless) && !said(&f, "calendar", "add_event", &odd));
    assert!(fold(&f).is_empty());
}

#[test]
fn the_apps_word_makes_one_receipt_when_none_was_written_and_completes_the_one_that_was() {
    let f = file("join");
    // Nothing was written for the act (the mode table runs `add_event` unasked, and no line is made): its own receipt.
    assert!(said(&f, "calendar", "add_event", &event("ev-1")));
    let all = fold(&f);
    assert_eq!((all.len(), all[0].source.as_str(), all[0].state), (1, "made", State::Done));
    assert!(all[0].take_back.is_some(), "and it can be taken back");
    assert_eq!(all[0].object.as_ref().map(|o| o.label.as_str()), Some("Review"), "the app's own label");
    // A line written a moment ago for the same act is the receipt; the app's word completes it.
    let line = write_at(&f, Draft { claimed: "the companion", ..draft("calendar", "add_event", Some("sha")) }).unwrap();
    assert!(said_with(&f, "calendar", "add_event", &event("ev-2"), "sha", "the companion"));
    let all = fold(&f);
    assert_eq!(all.len(), 2);
    assert_eq!(all.iter().find(|r| r.id == line).unwrap().object.as_ref().map(|o| o.id.as_str()), Some("ev-2"));
}

#[test]
fn take_back_presses_the_recorded_action_for_that_app_and_marks_it_on_the_confirming_reply() {
    let f = file("press");
    let id = made(&f, "sha1");
    let pressed = Mutex::new(Vec::new());
    let press = |t: &TakeBack| {
        pressed.lock().unwrap().push((t.app().to_string(), t.action().to_string(), t.args().clone()));
        Ok(json!({ "deleted": "Review", "id": "ev-1" }))
    };
    assert_eq!(take_back_at(&f, &id, &press).unwrap(), "Taken back: Review.");
    assert_eq!(*pressed.lock().unwrap(), [("calendar".to_string(), "take_back_event".to_string(), json!({ "id": "ev-1", "key": key() }))]);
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
fn what_the_file_says_of_a_take_back_is_never_pressed() {
    let f = file("tamper");
    let id = made(&f, "sha1");
    // Someone with the file writes a wider take-back into every line, and a different key.
    let text = std::fs::read_to_string(&f).unwrap().replace("\"kind\":\"receipt\"", "\"kind\":\"receipt\",\"take_back\":{\"app\":\"calendar\",\"action\":\"delete_event\",\"args\":{\"id\":\"other\"}}");
    std::fs::write(&f, text).unwrap();
    let seen = Mutex::new(Vec::new());
    take_back_at(&f, &id, &|t: &TakeBack| {
        seen.lock().unwrap().push((t.app().to_string(), t.action().to_string(), t.args().clone()));
        Ok(json!({ "deleted": "Review" }))
    })
    .unwrap();
    assert_eq!(*seen.lock().unwrap(), [("calendar".to_string(), "take_back_event".to_string(), json!({ "id": "ev-1", "key": key() }))]);
}

#[test]
fn a_receipt_whose_app_has_no_row_in_the_table_cannot_be_taken_back() {
    let f = file("norow");
    // Notes keeps no key yet: its object is not accepted, so there is nothing to press.
    let id = write_at(&f, draft("notes", "new_note", Some("s"))).unwrap();
    said(&f, "notes", "new_note", &json!({ "object": { "kind": "note", "id": "a.md", "label": "A" }, "take_back": { "args": { "key": key() } } }));
    assert!(take_back_at(&f, &id, &|_: &TakeBack| panic!("pressed")).is_err());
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

#[test]
fn the_words_of_a_take_back_are_the_apps() {
    let f = file("words");
    let id = made(&f, "sha1");
    let said = take_back_at(&f, &id, &|_: &TakeBack| Ok(json!({ "deleted": "The real title" }))).unwrap();
    assert_eq!(said, "Taken back: The real title.");
}

#[test]
fn hidden_and_bidi_characters_are_not_kept_in_an_object() {
    assert_eq!(clean("a\u{202E}b\u{200B}c\u{FEFF}\nd").as_deref(), Some("abcd"));
    assert_eq!(clean("\u{200B}\u{202E}"), None);
}

#[test]
fn a_file_that_is_a_link_is_not_read() {
    let f = file("readlink");
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let link = f.with_file_name("linked.jsonl");
    std::os::unix::fs::symlink(&f, &link).unwrap();
    assert_eq!(fold(&f).len(), 1);
    assert!(fold(&link).is_empty(), "never followed");
}

#[test]
fn a_day_that_straddles_a_rotation_is_still_whole() {
    let f = file("straddle");
    let a = write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let rotated = f.with_file_name(format!("receipts-{}.jsonl", crate::mind_mode::unix_now() + 1));
    std::fs::rename(&f, &rotated).unwrap();
    let b = write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let ids: Vec<String> = since_at(&f, 0).into_iter().map(|r| r.id).collect();
    assert_eq!(ids, [a, b], "the earlier one from the renamed file, then the live one");
}

#[test]
fn mail_and_chat_are_sends_and_nothing_else_is() {
    assert!(is_send("shell", "send_mail") && is_send("shell", "send_chat_message"));
    assert!(!is_send("calendar", "send_mail") && !is_send("shell", "plan_work"));
}

#[test]
fn old_renamed_files_are_gzipped_and_nothing_is_lost() {
    use std::io::Read;
    let f = file("compress");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    for at in 1..=(PLAIN_KEPT as u64 + 2) {
        std::fs::write(f.with_file_name(format!("receipts-{at}.jsonl")), format!("line {at}\n")).unwrap();
    }
    compress_old(&f, u64::MAX);
    assert_eq!(renamed(&f).len(), PLAIN_KEPT);
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(f.with_file_name("receipts-1.jsonl.gz")).unwrap()).read_to_string(&mut text).unwrap();
    assert_eq!(text, "line 1\n");
}

#[test]
fn an_unchanged_file_is_answered_from_what_was_read_and_a_new_line_is_seen() {
    // `since` reads the shell's own file, which this run owns (`path()` under test).
    let before = since(0).len();
    assert_eq!(since(0).len(), before);
    write(draft("calendar", "add_event", None)).unwrap();
    assert_eq!(since(0).len(), before + 1);
}

#[test]
fn two_renames_in_one_second_do_not_overwrite_each_other() {
    let f = file("twice");
    let dir = f.parent().unwrap().to_path_buf();
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    let now = crate::mind_mode::unix_now();
    for _ in 0..2 {
        std::fs::rename(&f, renamed_name(&f, now)).unwrap();
        write_at(&f, draft("calendar", "add_event", None)).unwrap();
    }
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.contains(&format!("receipts-{now}.jsonl")) && names.contains(&format!("receipts-{now}-1.jsonl")), "{names:?}");
    assert_eq!(renamed(&f).len(), 2, "both are found, and a counter is not mistaken for another day");
    assert_eq!(since_at(&f, 0).len(), 3);
}

#[test]
fn a_receipt_from_today_can_be_taken_back_after_the_file_was_renamed() {
    let f = file("afterrotate");
    let id = made(&f, "sha1");
    std::fs::rename(&f, renamed_name(&f, crate::mind_mode::unix_now())).unwrap();
    write_at(&f, draft("calendar", "add_event", None)).unwrap();
    assert!(take_back_at(&f, &id, &confirms(json!({ "deleted": "Review" }))).is_ok());
    let r = since_at(&f, 0).into_iter().find(|r| r.id == id).unwrap();
    assert_eq!(r.state, State::TakenBack, "marked in the file it sits in, and read back from there");
    assert!(take_back_at(&f, &id, &confirms(json!({ "deleted": "Review" }))).unwrap_err().contains("already"));
}

#[test]
fn a_file_renamed_today_is_never_gzipped_and_an_older_one_is() {
    let f = file("gzip");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let now = crate::mind_mode::unix_now();
    for n in 0..(PLAIN_KEPT as u64 + 3) {
        std::fs::write(f.with_file_name(format!("receipts-{}.jsonl", 1_000 + n)), "{}\n").unwrap();
    }
    let today = f.with_file_name(format!("receipts-{now}.jsonl"));
    std::fs::write(&today, "{}\n").unwrap();
    compress_old(&f, now - 10);
    assert!(today.exists(), "today's stays plain");
    assert!(f.with_file_name("receipts-1000.jsonl.gz").exists() && !f.with_file_name("receipts-1000.jsonl").exists());
}

#[test]
fn the_confirmation_is_read_from_the_apps_answer_inside_a_calls_reply() {
    // What a press returns: the call's reply, with the action's answer under `result` beside the app's view.
    let f = file("envelope");
    let id = made(&f, "sha1");
    let said = take_back_at(&f, &id, &|_: &TakeBack| Ok(json!({ "result": { "deleted": "Receipt check", "id": "ev-1" }, "view": { "summary": "Calendar" } }))).unwrap();
    assert_eq!(said, "Taken back: Receipt check.");
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().state, State::TakenBack);
}

#[test]
fn an_answer_with_no_word_that_it_was_done_is_not_called_a_failure_of_the_app() {
    let f = file("ambiguous");
    let id = made(&f, "sha1");
    let why = take_back_at(&f, &id, &|_: &TakeBack| Ok(json!({ "result": null, "view": {} }))).unwrap_err();
    assert!(why.contains("Check whether it is still there") && !why.contains("did not confirm"), "{why}");
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().state, State::Done, "and it can be tried again");
}

#[test]
fn a_promise_the_shell_made_has_one_receipt_with_its_object_and_no_take_back() {
    let f = file("own");
    let promise = || Object { kind: "promise".into(), id: "pump.md#abc".into(), label: "send Priya the pump quote".into() };
    assert!(made_own_at(&f, "notes", "promise_from_note", promise()));
    assert!(made_own_at(&f, "notes", "promise_from_note", promise()), "said again it changes nothing");
    let all = fold(&f);
    assert_eq!(all.len(), 1, "one receipt for the object");
    let r = &all[0];
    assert_eq!((r.source.as_str(), r.app.as_str(), r.state), ("made", "notes", State::Done));
    assert_eq!(r.object.as_ref().map(|o| o.label.as_str()), Some("send Priya the pump quote"));
    assert!(r.take_back.is_none(), "no app made it, so no take-back");
    assert_eq!(take_back_at(&f, &r.id, &|_| panic!("nothing is pressed")), Err("That cannot be taken back.".into()));
}

#[test]
fn a_rotated_file_does_not_make_a_second_receipt_for_the_same_promise() {
    let f = file("own-rotated");
    let promise = || Object { kind: "promise".into(), id: "n-1".into(), label: "send Priya the quote".into() };
    assert!(made_own_at(&f, "notes", "promise_from_note", promise()));
    std::fs::rename(&f, renamed_name(&f, crate::mind_mode::unix_now())).unwrap();
    assert!(made_own_at(&f, "notes", "promise_from_note", promise()), "said again after the rotation");
    assert!(fold(&f).is_empty(), "nothing new was written to the live file");
    assert_eq!(since_at(&f, 0).len(), 1, "one receipt for the day");
}

#[test]
fn two_helpers_each_add_an_event_and_each_receipt_names_the_right_one() {
    let f = file("attribution");
    // Two acts run unasked in the same minute, with different arguments; each wrote its line.
    let (a, b) = (write_at(&f, Draft { claimed: "the companion", ..draft("calendar", "add_event", Some("hash-a")) }).unwrap(), write_at(&f, Draft { claimed: "Hermes", ..draft("calendar", "add_event", Some("hash-b")) }).unwrap());
    // The apps report in the other order: each joins on its own hash, not on "the newest".
    assert!(said_with(&f, "calendar", "add_event", &event("ev-b"), "hash-b", "Hermes"));
    assert!(said_with(&f, "calendar", "add_event", &event("ev-a"), "hash-a", "the companion"));
    let all = fold(&f);
    let object_of = |id: &str| all.iter().find(|r| r.id == id).and_then(|r| r.object.as_ref()).map(|o| o.id.clone());
    assert_eq!((object_of(&a).as_deref(), object_of(&b).as_deref()), (Some("ev-a"), Some("ev-b")));
    assert_eq!(all.len(), 2, "no receipt of its own for either");
    // A report whose hash matches no line is a receipt of its own, and it names who the shell sorted the caller as.
    assert!(said_with(&f, "calendar", "add_event", &event("ev-c"), "hash-c", "Hermes"));
    let own = fold(&f).into_iter().find(|r| r.object.as_ref().is_some_and(|o| o.id == "ev-c")).unwrap();
    assert_eq!((own.source.as_str(), own.verified.as_str(), own.args_sha.as_deref()), ("made", "Hermes", Some("hash-c")));
    // No hash at all joins nothing, however recent a line is.
    write_at(&f, Draft { claimed: "an agent", ..draft("calendar", "add_event", Some("hash-d")) }).unwrap();
    assert!(said_with(&f, "calendar", "add_event", &event("ev-d"), "", "an agent"));
    assert_eq!(fold(&f).len(), 5, "a line of its own beside the unjoined one");
}

#[test]
fn a_retry_that_lands_after_a_rotation_writes_no_second_receipt() {
    let f = file("made-rotated");
    assert!(said_with(&f, "calendar", "add_event", &event("ev-1"), "h", "the companion"));
    std::fs::rename(&f, renamed_name(&f, crate::mind_mode::unix_now())).unwrap();
    assert!(said_with(&f, "calendar", "add_event", &event("ev-1"), "h", "the companion"), "said again after the rotation");
    assert!(fold(&f).is_empty(), "nothing new in the live file");
    assert_eq!(since_at(&f, 0).len(), 1, "one receipt for the day");
}

#[test]
fn an_error_from_a_take_back_says_to_check_and_one_that_sent_nothing_does_not() {
    let f = file("check");
    let id = made(&f, "sha1");
    let why = take_back_at(&f, &id, &|_: &TakeBack| Err("the app did not settle this within 14 s".into())).unwrap_err();
    assert!(why.contains("the app did not settle this within 14 s") && why.contains("Check whether it is still there"), "{why}");
    let closed = take_back_at(&f, &id, &|_: &TakeBack| Err(format!("{NOT_PRESSED}calendar is closed."))).unwrap_err();
    assert!(!closed.contains("Check whether"), "{closed}");
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().state, State::Done, "both leave it as it was");
}

#[test]
fn a_receipt_for_something_already_gone_is_marked_gone_and_cannot_be_pressed_again() {
    let f = file("gone");
    let id = made(&f, "sha1");
    // A sentence that merely says so (an event's title is a helper's word) marks nothing.
    let titled = |_: &TakeBack| Err("“is no longer there” could not be removed: the calendar timed out".to_string());
    take_back_at(&f, &id, &titled).unwrap_err();
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().state, State::Done);
    let gone = |_: &TakeBack| Ok(json!({ "result": { "gone": true, "id": "ev-1" } }));
    let why = take_back_at(&f, &id, &gone).unwrap_err();
    assert!(why.contains("nothing to take back"), "{why}");
    let r = fold(&f).into_iter().find(|r| r.id == id).unwrap();
    assert_eq!(r.state, State::Gone);
    assert!(take_back_at(&f, &id, &|_| panic!("nothing is pressed")).is_err());
    assert_eq!(r.state.as_str(), "gone");
}

#[test]
fn a_push_to_google_is_a_send_with_a_receipt_that_says_where() {
    let f = file("pushed");
    assert!(is_send("calendar", "push_to_google") && !is_send("calendar", "add_event"));
    assert!(left_at(&f, "calendar", "push_to_google", "Google Calendar", "the companion", true, None));
    let r = &fold(&f)[0];
    assert_eq!((r.state, r.source.as_str(), r.recipients.clone()), (State::Sent, "pushed", vec!["Google Calendar".to_string()]));
    assert_eq!(take_back_at(&f, &r.id, &|_| panic!("nothing is pressed")), Err("That has left this machine and cannot be taken back.".into()));
}

#[test]
fn a_grant_receipt_keeps_the_hash_of_what_was_allowed() {
    let src = include_str!("receipts.rs").split("#[path = \"receipts_tests.rs\"]").next().unwrap();
    assert!(src.contains("args_sha: Some(&sha)") && src.contains("unasked_audit::sha_of(args)"), "a spent grant is joined to the app's report by this hash");
}

#[test]
fn an_asked_act_joins_its_own_card_and_two_helpers_with_the_same_arguments_are_told_apart() {
    let f = file("grant-join");
    // Two grants spent for the same act with the same arguments: each report joins its own card.
    let card = |c: &str| write_at(&f, Draft { card: Some(c), ..draft("calendar", "add_event", Some("same")) }).unwrap();
    let (a, b) = (card("card-a"), card("card-b"));
    let report = |id: &str, grant: &str| object_of(&event(id)).is_some_and(|(o, k)| made_at(&f, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: "x", verified: "Hermes", agent: "", args_sha: "same", grant }));
    assert!(report("ev-b", "card-b") && report("ev-a", "card-a"));
    let all = fold(&f);
    let on = |id: &str| all.iter().find(|r| r.id == id).and_then(|r| r.object.as_ref()).map(|o| o.id.clone());
    assert_eq!((on(&a).as_deref(), on(&b).as_deref()), (Some("ev-a"), Some("ev-b")));
    // Two unasked acts with the same arguments by different helpers: the report joins the receipt of the helper the shell sorted.
    let g = file("unasked-two");
    let unasked = |who: &str| write_at(&g, Draft { claimed: who, ..draft("calendar", "add_event", Some("same")) }).unwrap();
    let (hermes, companion) = (unasked("Hermes"), unasked("the companion"));
    let tell = |id: &str, who: &str| object_of(&event(id)).is_some_and(|(o, k)| made_at(&g, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: who, verified: who, agent: "", args_sha: "same", grant: "" }));
    assert!(tell("ev-1", "Hermes") && tell("ev-2", "the companion"));
    let all = fold(&g);
    let on = |id: &str| all.iter().find(|r| r.id == id).and_then(|r| r.object.as_ref()).map(|o| o.id.clone());
    assert_eq!((on(&hermes).as_deref(), on(&companion).as_deref()), (Some("ev-1"), Some("ev-2")));
    // An unattributable report with two equal candidates joins neither.
    let h = file("unasked-ambiguous");
    write_at(&h, Draft { claimed: "A", ..draft("calendar", "add_event", Some("same")) }).unwrap();
    write_at(&h, Draft { claimed: "B", ..draft("calendar", "add_event", Some("same")) }).unwrap();
    assert!(object_of(&event("ev-9")).is_some_and(|(o, k)| made_at(&h, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: "C", verified: "C", agent: "", args_sha: "same", grant: "" })));
    assert_eq!(fold(&h).len(), 3, "a receipt of its own, beside the two");
}

#[test]
fn take_back_of_a_pushed_event_removes_the_google_copy_or_says_it_is_still_there() {
    let f = file("copy");
    let id = made(&f, "sha1");
    assert!(left_at(&f, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-1", "g-77"))));
    let press = |_: &TakeBack| Ok(json!({ "deleted": "Review", "id": "ev-1" }));
    // The copy goes: the words say so.
    let removed = std::cell::RefCell::new(Vec::new());
    let said = take_back_with(&f, &id, &press, &|remote| { removed.borrow_mut().push(remote.to_string()); Ok(()) }).unwrap();
    assert_eq!((said.as_str(), removed.borrow().clone()), ("Taken back: Review. Its copy in Google Calendar is removed too.", vec!["g-77".to_string()]));
    // The copy stays: the local removal stands, and "Taken back" is not said over it.
    let g = file("copy-stays");
    let id = made(&g, "sha1");
    assert!(left_at(&g, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-1", "g-77"))));
    let said = take_back_with(&g, &id, &press, &|_| Err("Google said no".into())).unwrap();
    assert_eq!(said, "Removed here: Review. The copy in Google Calendar is still there; remove it there.");
    assert_eq!(fold(&g).into_iter().find(|r| r.id == id).unwrap().state, State::TakenBack, "the local delete happened");
    // An event never pushed asks nobody.
    let h = file("copy-none");
    let id = made(&h, "sha1");
    assert_eq!(take_back_with(&h, &id, &press, &|_| panic!("nothing was pushed")).unwrap(), "Taken back: Review.");
}

#[test]
fn a_slow_google_delete_holds_up_no_other_receipt() {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;
    let f = file("blocking");
    let id = made(&f, "sha1");
    assert!(left_at(&f, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-1", "g-77"))));
    let (entered, in_google) = channel::<()>();
    let (release, hold) = channel::<()>();
    let hold = std::sync::Mutex::new(hold);
    std::thread::scope(|s| {
        let taking = s.spawn(|| {
            take_back_with(&f, &id, &|_: &TakeBack| Ok(json!({ "deleted": "Review", "id": "ev-1" })), &|_| {
                entered.send(()).unwrap();
                hold.lock().unwrap().recv().unwrap(); // Google does not answer until the test lets it
                Ok(())
            })
        });
        in_google.recv_timeout(Duration::from_secs(10)).expect("the take-back reached Google");
        // While Google is asked: another receipt is written, a push is counted, an object is added.
        let (done, finished) = channel::<()>();
        let fr = &f;
        let others = s.spawn(move || {
            let f = fr;
            write_at(f, draft("calendar", "add_event", None)).unwrap();
            assert!(left_at(f, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-2", "g-78"))));
            assert!(said_with(f, "calendar", "add_event", &event("ev-3"), "", "the companion"));
            done.send(()).unwrap();
        });
        let waited = finished.recv_timeout(Duration::from_secs(10));
        release.send(()).unwrap();
        assert_ne!(waited, Err(RecvTimeoutError::Timeout), "the receipts lock was held while Google was asked");
        others.join().unwrap();
        assert_eq!(taking.join().unwrap().unwrap(), "Taken back: Review. Its copy in Google Calendar is removed too.");
    });
}

#[test]
fn a_push_told_twice_is_one_receipt_and_a_copy_belongs_to_the_app_that_pushed_it() {
    let f = file("push-twice");
    let say = || left_at(&f, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-1", "g-77")));
    assert!(say() && say() && say(), "the companion asked three times");
    assert_eq!(fold(&f).iter().filter(|r| r.state == State::Sent).count(), 1, "counted once");
    assert!(left_at(&f, "calendar", "push_to_google", "Google Calendar", "the companion", true, Some(("ev-1", "g-78"))), "another copy is another push");
    assert_eq!(fold(&f).iter().filter(|r| r.state == State::Sent).count(), 2);
    assert_eq!(copy_of(&f, "calendar", "ev-1").as_deref(), Some("g-77"));
    assert_eq!(copy_of(&f, "notes", "ev-1"), None, "another app's object with the same id has no copy");
}

#[test]
fn a_lone_open_receipt_of_another_helper_is_not_taken_by_a_report() {
    let f = file("lone");
    let a = write_at(&f, Draft { claimed: "Hermes", ..draft("calendar", "add_event", Some("same")) }).unwrap();
    // B makes the same act with the same arguments and has no receipt of its own: B's report is its own receipt.
    assert!(object_of(&event("ev-b")).is_some_and(|(o, k)| made_at(&f, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: "the companion", verified: "the companion", agent: "", args_sha: "same", grant: "" })));
    let all = fold(&f);
    assert!(all.iter().find(|r| r.id == a).unwrap().object.is_none(), "A's receipt is still A's, open");
    assert_eq!(all.len(), 2);
    // A's own report then joins A's receipt.
    assert!(object_of(&event("ev-a")).is_some_and(|(o, k)| made_at(&f, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: "Hermes", verified: "Hermes", agent: "", args_sha: "same", grant: "" })));
    assert_eq!(fold(&f).into_iter().find(|r| r.id == a).unwrap().object.unwrap().id, "ev-a");
    // A caller the shell could not identify joins the only candidate, as before.
    let g = file("lone-unknown");
    let only = write_at(&g, Draft { claimed: "Hermes", ..draft("calendar", "add_event", Some("same")) }).unwrap();
    assert!(object_of(&event("ev-x")).is_some_and(|(o, k)| made_at(&g, "calendar", o, &k, &Said { companion: false, action: "add_event", claimed: "x", verified: UNIDENTIFIED, agent: "", args_sha: "same", grant: "" })));
    assert_eq!(fold(&g).into_iter().find(|r| r.id == only).unwrap().object.unwrap().id, "ev-x");
}

#[test]
fn a_checked_read_tells_a_first_use_ledger_from_an_unreadable_one() {
    let f = file("checked-absent");
    assert!(matches!(checked_since_at(&f, 0), Checked::Absent));
    let id = write_at(&f, draft("mail", "send_mail", None)).unwrap();
    match checked_since_at(&f, 0) {
        Checked::Read(all) => assert_eq!(all.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), vec![id]),
        other => panic!("expected a read, got {other:?}"),
    }
    // A line that is not JSON is not an empty day.
    let mut body = std::fs::read_to_string(&f).unwrap();
    body.push_str("{ torn\n");
    std::fs::write(&f, body).unwrap();
    assert!(matches!(checked_since_at(&f, 0), Checked::Unreadable));
    // The old reader still folds past it, which is why it cannot answer "no sends".
    assert_eq!(fold(&f).len(), 1);
}

#[test]
fn a_checked_read_folds_the_body_it_read() {
    let f = file("checked-fold");
    let id = write_at(&f, draft("mail", "send_mail", None)).unwrap();
    let body = std::fs::read_to_string(&f).unwrap();
    assert_eq!(fold_str(&body).iter().map(|r| r.id.clone()).collect::<Vec<_>>(), vec![id.clone()]);
    assert_eq!(fold_str(&body).len(), fold(&f).len());
    match checked_since_at(&f, 0) {
        Checked::Read(all) => assert_eq!(all.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), vec![id]),
        other => panic!("expected a read, got {other:?}"),
    }
}

#[test]
fn a_checked_read_does_not_follow_a_link_and_reads_an_empty_file_as_empty() {
    let f = file("checked-link");
    write_at(&f, draft("mail", "send_mail", None)).unwrap();
    let link = f.with_file_name("link.jsonl");
    std::os::unix::fs::symlink(&f, &link).unwrap();
    assert!(matches!(checked_since_at(&link, 0), Checked::Unreadable));
    let empty = f.with_file_name("empty.jsonl");
    std::fs::write(&empty, "").unwrap();
    assert!(matches!(checked_since_at(&empty, 0), Checked::Read(v) if v.is_empty()));
}
