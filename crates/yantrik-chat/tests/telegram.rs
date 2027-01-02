//! The Telegram provider against a stand-in for Telegram on this machine, never the real one.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_chat::model::{ConversationRef, InboundEvent, OutboundMessage};
use yantrik_chat::provider::{ChatError, ChatProvider};
use yantrik_chat::providers::telegram::{looks_like_a_key, TelegramProvider};

const KEY: &str = "123456:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr";

type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// The path and the JSON body of one request.
fn request(stream: &TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (first.split(' ').nth(1).unwrap_or_default().to_string(), serde_json::from_slice(&body).unwrap_or_default())
}

/// Answers `getMe`, hands out `updates`, and keeps what it was asked.
fn fake(updates: Vec<Value>) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let kept = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (path, body) = request(&stream);
            let answer = match path.rsplit('/').next().unwrap() {
                _ if !path.starts_with(&format!("/bot{KEY}/")) => json!({ "ok": false, "error_code": 401, "description": "Unauthorized" }),
                "getMe" => json!({ "ok": true, "result": { "username": "yantrik_test_bot" } }),
                "getUpdates" => {
                    let offset = body["offset"].as_i64().unwrap();
                    // As Telegram does: a negative offset counts from the end.
                    let from = if offset < 0 { updates.len() as i64 + offset } else { 0 };
                    let new: Vec<&Value> = updates.iter().skip(from.max(0) as usize).filter(|u| u["update_id"].as_i64() >= Some(offset)).take(100).collect();
                    json!({ "ok": true, "result": new })
                }
                _ => json!({ "ok": true, "result": { "message_id": 7 } }),
            }
            .to_string();
            kept.lock().unwrap().push((path, body));
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    (url, asked)
}

fn message(update: i64, chat: i64, kind: &str, what: Value) -> Value {
    let mut message = json!({ "message_id": update, "date": 0, "chat": { "id": chat, "type": kind }, "from": { "id": chat, "first_name": "Ada" } });
    message.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
    json!({ "update_id": update, "message": message })
}

fn heard(events: Vec<InboundEvent>) -> Vec<(String, &'static str, String)> {
    let said = |e| match e {
        InboundEvent::Message(m) => (m.sender.id, m.content.kind_str(), m.content.text().unwrap_or_default().to_string()),
        other => panic!("{other:?}"),
    };
    events.into_iter().map(said).collect()
}

#[test]
fn a_key_is_checked_by_its_shape_and_then_by_telegram() {
    assert!(looks_like_a_key(KEY));
    for not in ["", "hello", "123456", "123456:short", "x:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr", &format!("{KEY}/../x"), &format!("{KEY}\"")] {
        assert!(!looks_like_a_key(not), "{not}");
    }
    let (url, _) = fake(vec![]);
    assert_eq!(TelegramProvider::for_linking(KEY.into()).at(&url).bot_name().unwrap(), "yantrik_test_bot");
    let wrong = TelegramProvider::for_linking(KEY.replace("AA", "BB")).at(&url).bot_name().unwrap_err();
    assert!(matches!(wrong, ChatError::Auth(_)) && !wrong.to_string().contains("BBbb"), "{wrong}");
    assert!(matches!(TelegramProvider::for_linking(KEY.into()).at("http://127.0.0.1:1").bot_name(), Err(ChatError::Network(_))));
}

#[test]
fn only_the_linked_chat_is_heard_and_nothing_twice() {
    let (url, _) = fake(vec![
        message(2, 99, "private", json!({ "text": "a stranger" })),
        message(3, 42, "private", json!({ "text": "what is on today" })),
        message(4, 42, "private", json!({ "video_note": { "file_id": "v" } })),
        message(5, 42, "private", json!({ "pinned_message": {} })),
    ]);
    let mut bot = TelegramProvider::new(KEY.into(), "42".into()).at(&url);
    assert_eq!(heard(bot.poll().unwrap()), [("42".into(), "text", "what is on today".into()), ("42".into(), "unsupported", String::new())]);
    assert!(bot.poll().unwrap().is_empty());
}

#[test]
fn while_linking_every_private_chat_is_heard_and_no_group() {
    let said = |n, chat, kind| message(n, chat, kind, json!({ "text": "123456" }));
    let (url, _) = fake(vec![said(1, 42, "private"), said(2, -5, "group"), said(3, 99, "private")]);
    let mut bot = TelegramProvider::for_linking(KEY.into()).at(&url);
    assert_eq!(heard(bot.poll().unwrap()).iter().map(|(who, ..)| who.as_str()).collect::<Vec<_>>(), ["42", "99"]);
}

#[test]
fn an_answer_is_sent_as_it_is_written_and_a_long_one_in_three() {
    let (url, asked) = fake(vec![]);
    let bot = TelegramProvider::new(KEY.into(), "42".into()).at(&url);
    let to = ConversationRef::direct("telegram", "42");
    let sender = bot.outbound().unwrap();
    sender.send(&to, &OutboundMessage::text("a < b & \"c\"\nhttps://example.org")).unwrap();
    sender.send(&to, &OutboundMessage::text("line\n".repeat(4000))).unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].1["text"], "a < b & \"c\"\nhttps://example.org");
    assert!(asked[0].1.get("parse_mode").is_none() && asked[0].1["link_preview_options"]["is_disabled"] == true);
    assert_eq!(asked.len(), 4);
    assert!(asked[1..].iter().all(|(_, body)| body["chat_id"] == "42" && body["text"].as_str().unwrap().encode_utf16().count() <= 4096));
}

#[test]
fn only_what_the_person_wrote_themselves_and_just_now_is_heard() {
    let said = |n, more: Value| {
        let mut what = json!({ "text": "delete it all" });
        what.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        message(n, 42, "private", what)
    };
    let edited = json!({ "update_id": 9, "edited_message": said(9, json!({ "edit_date": 5 }))["message"] });
    let (url, asked) = fake(vec![
        said(1, json!({ "via_bot": { "id": 7, "is_bot": true } })),
        said(2, json!({ "edit_date": 5 })),
        said(3, json!({ "sender_chat": { "id": -5 } })),
        said(4, json!({ "forward_origin": { "type": "user" } })),
        said(5, json!({ "forward_date": 3 })),
        edited,
        said(10, json!({})),
    ]);
    let mut bot = TelegramProvider::new(KEY.into(), "42".into()).at(&url);
    let events = bot.poll().unwrap();
    for event in &events[..2] {
        let InboundEvent::Message(passed_on) = event else { panic!("{event:?}") };
        assert!(passed_on.raw.is_none() && !format!("{passed_on:?}").contains("delete"), "nothing of it is kept");
    }
    assert_eq!(heard(events), [("42".into(), "forwarded", String::new()), ("42".into(), "forwarded", String::new()), ("42".into(), "text", "delete it all".into())]);
    assert_eq!(asked.lock().unwrap()[0].1["allowed_updates"], json!(["message"]), "edits are not even asked for");
}

#[test]
fn what_was_written_before_the_poller_began_is_skipped_once() {
    let (url, asked) = fake(vec![message(6, 42, "private", json!({ "text": "yesterday" })), message(7, 42, "private", json!({ "text": "an hour ago" }))]);
    for mut bot in [TelegramProvider::new(KEY.into(), "42".into()), TelegramProvider::for_linking(KEY.into())].map(|bot| bot.at(&url)) {
        bot.connect().unwrap();
        assert!(bot.poll().unwrap().is_empty());
        // A connection that broke is no new beginning.
        bot.disconnect().unwrap();
        bot.connect().unwrap();
    }
    let asked = asked.lock().unwrap();
    let offsets: Vec<i64> = asked.iter().filter(|(path, _)| path.ends_with("getUpdates")).map(|(_, body)| body["offset"].as_i64().unwrap()).collect();
    assert_eq!(offsets, [-1, 8, -1, 8]);
}

#[test]
fn a_poller_that_goes_on_says_once_that_its_own_chat_wrote_meanwhile() {
    let at = |n, chat| message(n, chat, if chat < 0 { "group" } else { "private" }, json!({ "text": "are you there?" }));
    // More than one page of others, with the person among them.
    let mut flood: Vec<Value> = (1..=150).map(|n| at(n, 99)).collect();
    flood[20] = at(21, 42);
    for (updates, said) in [(flood, true), (vec![at(1, 99), at(2, -5)], false), (vec![], false)] {
        let last = updates.last().map_or(0, |u| u["update_id"].as_i64().unwrap());
        let (url, asked) = fake(updates);
        let mut bot = TelegramProvider::new(KEY.into(), "42".into()).telling_what_was_missed().at(&url);
        bot.connect().unwrap();
        let first = bot.poll().unwrap();
        if said {
            let InboundEvent::Message(missed) = &first[0] else { panic!("{first:?}") };
            assert!(missed.raw.is_none() && !format!("{missed:?}").contains("there"), "not what it was");
        }
        assert_eq!(heard(first), if said { vec![("42".into(), "missed", String::new())] } else { vec![] });
        assert!(bot.poll().unwrap().is_empty(), "once");
        assert_eq!(asked.lock().unwrap().last().unwrap().1["offset"], last + 1, "and none of it is read again");
    }
}
