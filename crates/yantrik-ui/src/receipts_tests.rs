use super::*;
use std::os::unix::fs::PermissionsExt;

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-receipts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("receipts.jsonl")
}

/// What the kernel named for the helper that wrote the unasked lines: its program and its agent.
const REPORTER: &str = "/usr/bin/a-helper|";

fn draft<'a>(app: &'a str, action: &'a str, sha: Option<&'a str>) -> Draft<'a> {
    Draft { source: "unasked", claimed: "a helper", verified: "the program the kernel names", app, action, card: None, args_sha: sha, sent: false, object: None, recipients: vec![], reporter: REPORTER.into() }
}

/// The key the app made: 64 hex characters.
fn key() -> String {
    "ab".repeat(32)
}

fn event(id: &str) -> Value {
    json!({ "added": "Review", "object": { "kind": "event", "id": id, "label": "Review" }, "take_back": { "action": "delete_event", "args": { "id": "anything else", "key": key() } } })
}

/// A receipt for an event a helper added, with its object reported.
fn made(f: &Path, sha: &str) -> String {
    let id = write_at(f, draft("calendar", "add_event", Some(sha))).unwrap();
    object_reported_at(f, "a helper", REPORTER, "calendar", "add_event", sha, &event("ev-1"));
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
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "sha1", &event("ev-2"));
    assert_eq!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.unwrap().id, "ev-1", "a second report changes nothing");
    let other = write_at(&f, draft("calendar", "delete_event", Some("sha2"))).unwrap();
    object_reported_at(&f, "a helper", REPORTER, "calendar", "delete_event", "sha2", &event("ev-3"));
    assert!(fold(&f).into_iter().find(|r| r.id == other).unwrap().object.is_none());
    // The wrong hash matches nothing; a kind the table does not name for the action is refused.
    let third = write_at(&f, draft("calendar", "add_event", Some("sha3"))).unwrap();
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "nope", &event("ev-4"));
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "sha3", &json!({ "object": { "kind": "note", "id": "x.md", "label": "x" } }));
    assert!(fold(&f).into_iter().find(|r| r.id == third).unwrap().object.is_none());
}

#[test]
fn a_report_from_another_requester_or_with_no_key_is_kept_by_nothing() {
    let f = file("reporter");
    let id = write_at(&f, draft("calendar", "add_event", Some("sha"))).unwrap();
    object_reported_at(&f, "another helper", REPORTER, "calendar", "add_event", "sha", &event("ev-1"));
    let mut keyless = event("ev-1");
    keyless["take_back"]["args"] = json!({ "id": "ev-1" });
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "sha", &keyless);
    let mut odd = event("ev-1");
    odd["take_back"]["args"]["key"] = json!("not hex");
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "sha", &odd);
    assert!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.is_none());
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
    object_reported_at(&f, "a helper", REPORTER, "notes", "new_note", "s", &json!({ "object": { "kind": "note", "id": "a.md", "label": "A" }, "take_back": { "args": { "key": key() } } }));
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
fn the_words_of_a_take_back_are_the_apps_and_not_the_reporters() {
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
fn a_report_from_a_program_the_receipt_did_not_verify_is_refused() {
    let f = file("verified");
    let id = write_at(&f, draft("calendar", "add_event", Some("s1"))).unwrap();
    // Same name, another program; same program, another agent; nothing established.
    for other in ["/usr/bin/another-helper|", "/usr/bin/a-helper|pi:c-7f3a91", ""] {
        object_reported_at(&f, "a helper", other, "calendar", "add_event", "s1", &event("ev-1"));
    }
    assert!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.is_none());
    object_reported_at(&f, "a helper", REPORTER, "calendar", "add_event", "s1", &event("ev-1"));
    assert!(fold(&f).into_iter().find(|r| r.id == id).unwrap().object.is_some());
}

#[test]
fn reports_are_rate_limited_and_recover() {
    let mut recent = Vec::new();
    assert!((0..REPORTS_PER_MINUTE).all(|_| report_allowed(1000, &mut recent)));
    assert!(!report_allowed(1030, &mut recent));
    assert!(report_allowed(1061, &mut recent));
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
