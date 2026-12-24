//! The text of one mail, for the shell's judge, through the adapter.

use super::*;

fn raw_of(h: &Header, body: &str) -> Vec<u8> {
    format!("Message-ID: <{}>\r\nFrom: {}\r\nSubject: Pump hire\r\n\r\n{body}\r\n", h.message_id, h.from).into_bytes()
}

/// An adapter that is on and has announced mail 2; and the key the shell knows it by.
fn announced(tag: &str) -> (Dir, MailAdapter, Shared, String) {
    let (dir, a, world) = adapter(tag);
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "x@x.org", T - 10));
    call(&a, method::SYNC, json!({}));
    let h = mail(2, "x@x.org", T);
    let raw = raw_of(&h, "Can you call me on Friday?");
    {
        let mut w = world.lock().unwrap();
        w.raw.insert(2, raw);
        w.put("INBOX", h);
    }
    call(&a, method::SYNC, json!({}));
    let id = call(&a, method::PENDING, json!({}))["signals"][0]["id"].as_str().unwrap().to_string();
    call(&a, method::ACK, json!({"identities": [id]}));
    (dir, a, world, yantrik_ipc_contracts::email::mail_key(&id))
}

fn text(a: &MailAdapter, key: &str) -> Value {
    call(a, method::TEXT_FOR_JUDGE, json!({ "key": key }))
}

#[test]
fn the_text_of_an_announced_mail_is_read_after_it_was_settled_and_nothing_of_it_is_kept() {
    let (dir, a, _world, key) = announced("text");
    let got = text(&a, &key);
    assert_eq!(got["status"], "text");
    assert_eq!(got["subject"], "Pump hire");
    assert!(got["body"].as_str().unwrap().contains("Can you call me on Friday?"));
    assert_eq!(got["cut"], false);
    for f in std::fs::read_dir(&dir.0).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!bytes.windows(11).any(|w| w == b"call me on "), "the body is in a file");
    }
}

#[test]
fn a_mail_that_is_not_surely_the_one_named_is_gone() {
    let (_dir, a, world, key) = announced("text-gone");
    assert_eq!(text(&a, "0000")["status"], "gone");
    // Another message under the number.
    let was = world.lock().unwrap().raw.insert(2, raw_of(&mail(9, "y@y.org", T), "Pay me")).unwrap();
    assert_eq!(text(&a, &key), json!({"status": "gone"}));
    world.lock().unwrap().raw.insert(2, was.clone());
    assert_eq!(text(&a, &key)["status"], "text");
    // The mailbox was renumbered.
    world.lock().unwrap().boxes.get_mut("INBOX").unwrap().uv = 7;
    assert_eq!(text(&a, &key)["status"], "gone");
    world.lock().unwrap().boxes.get_mut("INBOX").unwrap().uv = 1;
    // Deleted.
    world.lock().unwrap().raw.clear();
    assert_eq!(text(&a, &key)["status"], "gone");
    world.lock().unwrap().raw.insert(2, was);
    // The account points to another server now, or is taken out.
    let moved = Account { imap_server: "imap.elsewhere.org".into(), ..account() };
    let p = json!({ "key": key });
    assert_eq!(a.call(method::TEXT_FOR_JUDGE, &p, &[account()], &|_| Ok(moved.clone())).unwrap()["status"], "gone");
    assert_eq!(a.call(method::TEXT_FOR_JUDGE, &p, &[], &|_| Ok(account())).unwrap()["status"], "gone");
}

#[test]
fn off_gives_no_text_and_off_while_it_is_read_drops_it() {
    let (dir, a, world, key) = announced("text-off");
    let path = dir.0.join("mail-index.db");
    world.lock().unwrap().after_read = Some(Arc::new(move || Db::open(&path).unwrap().set_enabled(false).unwrap()));
    assert_eq!(text(&a, &key), json!({"status": "disabled"}));
    world.lock().unwrap().after_read = None;
    assert_eq!(text(&a, &key), json!({"status": "disabled"}));
}

#[test]
fn an_error_while_reading_a_mail_does_not_name_the_account() {
    let (_dir, a, world, key) = announced("text-err");
    world.lock().unwrap().fail = true;
    let e = a.call(method::TEXT_FOR_JUDGE, &json!({ "key": key }), &[account()], &|_| Ok(account())).unwrap_err();
    assert!(e.message.contains("server down") && !e.message.contains("me@example.org"), "{}", e.message);
}
