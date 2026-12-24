//! The card of a mail that matters (#1828): bounds, one card per thread, the day's two interrupts, one summary
//! updated in place, and what a mind may see of it.

use chrono::Local;
use serde_json::json;
use yantrik_ipc_contracts::notifications::notice::Attention;

use crate::mail_notice::{announce, Ready, MAIL_CARD, MAIL_SUMMARY};
use crate::store::Store;

fn test_store() -> Store {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!("mail-notice-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_file(&path);
    Store::open(path)
}

const SECRET_TITLE: &str = "SECRET-TITLE Ravi asks you something";
const SECRET_WHY: &str = "SECRET-WHY It asks you a question.";

fn card(thread: &str, interrupt: bool) -> serde_json::Value {
    news(thread, 1, interrupt)
}
/// The `n`th piece of news of a thread: its own card, in the place of the one before.
fn news(thread: &str, n: u32, interrupt: bool) -> serde_json::Value {
    let mut p = json!({ "kind": "card", "thread": thread, "n": n, "title": SECRET_TITLE, "why": SECRET_WHY, "interrupt": interrupt });
    if n > 1 {
        p["supersedes"] = format!("{MAIL_CARD}{thread}-{}", n - 1).into();
    }
    p
}
fn ready(p: serde_json::Value) -> Ready {
    Ready::parse(&p).unwrap()
}
fn cards(store: &Store) -> Vec<yantrik_ipc_contracts::notifications::Notification> {
    store.list().into_iter().filter(|n| n.notice.is_some()).collect()
}

#[test]
fn the_request_is_read_with_bounds_and_a_bad_one_is_refused() {
    assert!(Ready::parse(&card("0123abcdef", true)).is_ok());
    let long = "a".repeat(65);
    for bad in [
        json!({}),
        json!({ "kind": "other", "thread": "ab", "title": "t", "why": "w" }),
        card("", true),
        card("../etc", true),
        card("has space", true),
        card("ab:cd", true),
        card(&long, true),
        json!({ "kind": "card", "thread": "ab", "n": 1, "title": "", "why": "w", "interrupt": true }),
        json!({ "kind": "card", "thread": "ab", "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 0, "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 100000, "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 2, "supersedes": "mail:zz-1", "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 2, "supersedes": "mail:ab-2", "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 2, "supersedes": "mailmore-1", "title": "t", "why": "w" }),
        json!({ "kind": "card", "thread": "ab", "n": 1, "title": "t", "why": "", "interrupt": true }),
        json!({ "kind": "more", "id": "no spaces allowed", "title": "t", "body": "b" }),
        json!({ "kind": "more", "id": "other-1", "title": "t", "body": "b" }),
        json!({ "kind": "more", "id": "mailmore-2026-12-24-1", "supersedes": "../x", "title": "t", "body": "b" }),
        json!({ "kind": "more", "id": "mailmore-2026-12-24-1", "title": "", "body": "b" }),
        json!({ "kind": "more", "id": "x".repeat(97), "title": "t", "body": "b" }),
    ] {
        assert!(Ready::parse(&bad).is_err(), "{bad}");
    }
    // What is too long is cut, not refused.
    let r = ready(json!({ "kind": "card", "thread": "ab", "n": 1, "title": "t".repeat(500), "why": "w".repeat(500), "interrupt": false }));
    let store = test_store();
    assert_eq!(announce(&store, &r, Local::now())["stored"], true);
    assert!(cards(&store)[0].title.chars().count() <= 200);
}

#[test]
fn a_card_is_one_per_thread_filed_as_the_desktops_with_its_reason() {
    let store = test_store();
    let now = Local::now();
    let answer = announce(&store, &ready(card("t1", true)), now);
    assert_eq!(answer["stored"], true, "{answer}");
    let c = cards(&store);
    assert_eq!(c.len(), 1);
    let notice = c[0].notice.as_ref().unwrap();
    assert_eq!(notice.notice_id, format!("{MAIL_CARD}t1-1"));
    assert_eq!(c[0].title, SECRET_TITLE);
    assert_eq!(notice.why, SECRET_WHY, "Why you got this");
    let button = notice.action.as_ref().unwrap();
    assert_eq!((button.kind.as_str(), button.reference.as_str(), button.label.as_str()), ("open_email", "email", "Open Email"));
    assert!(notice.more.is_empty(), "it names no mail and sends nothing");
    assert!(notice.ask.is_none());
    // The same thread again is the same card.
    assert_eq!(announce(&store, &ready(card("t1", true)), now)["duplicate"], true);
    assert_eq!(cards(&store).len(), 1);
    // Another thread is another card.
    assert_eq!(announce(&store, &ready(card("t2", false)), now)["stored"], true);
    assert_eq!(cards(&store).len(), 2);
}

#[test]
fn only_what_may_interrupt_asks_to_and_only_two_a_day_do() {
    let store = test_store();
    let now = Local::now();
    for i in 0..3 {
        announce(&store, &ready(card(&format!("i{i}"), true)), now);
    }
    announce(&store, &ready(card("quiet", false)), now);
    let granted: Vec<Attention> = cards(&store).iter().filter_map(|n| n.notice.as_ref().map(|c| c.granted.clone())).collect();
    assert_eq!(granted.iter().filter(|g| **g == Attention::Interrupt).count(), 2, "{granted:?}");
    assert_eq!(granted.iter().filter(|g| **g == Attention::Inbox).count(), 2, "{granted:?}");
}

#[test]
fn the_summary_is_one_card_updated_in_place() {
    let store = test_store();
    let now = Local::now();
    let more = |id: &str, supersedes: Option<&str>, title: &str| {
        let mut p = json!({ "kind": "more", "id": id, "title": title, "body": "They are in For you." });
        if let Some(s) = supersedes {
            p["supersedes"] = s.into();
        }
        ready(p)
    };
    assert_eq!(announce(&store, &more("mailmore-2026-12-24-1", None, "2 more mails"), now)["stored"], true);
    assert_eq!(announce(&store, &more("mailmore-2026-12-24-2", Some("mailmore-2026-12-24-1"), "5 more mails"), now)["stored"], true);
    assert_eq!(announce(&store, &more("mailmore-2026-12-24-3", Some("mailmore-2026-12-24-2"), "6 more mails"), now)["stored"], true);
    let showing = cards(&store);
    assert_eq!(showing.len(), 1, "one card, not one each");
    assert_eq!(showing[0].title, "6 more mails");
    assert_eq!(showing[0].notice.as_ref().unwrap().notice_id, format!("{MAIL_SUMMARY}2026-12-24-3"));
    assert_eq!(showing[0].notice.as_ref().unwrap().granted, Attention::Inbox, "a summary never interrupts");
}

/// The mail's sentence is about the person's mail. What a mind reads of the store is how many there are.
#[test]
fn a_mind_reads_neither_the_title_nor_the_reason_of_a_mail_card() {
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(card("t1", true)), now);
    announce(&store, &ready(json!({ "kind": "more", "id": "mailmore-2026-12-24-1", "title": "SECRET-MORE 4 more mails", "body": "SECRET-BODY" })), now);
    // Another card of the desktop's own is not touched by this.
    store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
    for (what, listed) in [("list", store.list_for(false)), ("since", store.since_for(0, false).changed)] {
        let text = serde_json::to_string(&listed).unwrap();
        assert!(!text.contains("SECRET"), "{what}: {text}");
        let mails: Vec<_> = listed.iter().filter(|n| n.notice.as_ref().is_some_and(|c| c.notice_id.starts_with("mail"))).collect();
        assert_eq!(mails.len(), 2, "{what}: they are counted");
        assert!(listed.iter().any(|n| n.title == "A reminder"), "{what}: the rest is as it was");
    }
    let desktop = serde_json::to_string(&store.list_for(true)).unwrap();
    assert!(desktop.contains("SECRET-TITLE") && desktop.contains("SECRET-WHY"), "the person sees their own mail's card");
}

#[test]
fn a_card_is_useful_for_a_few_days_and_not_for_ever() {
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(card("t1", false)), now);
    let c = cards(&store);
    let until = c[0].notice.as_ref().unwrap().useful_until.clone();
    assert!(until.is_some(), "a card of mail is useful for a few days, not for ever");
}

/// The same through the service's own answer to a caller that is not the desktop (no credentials, as a mind's
/// socket call is): `notifications.list` and `notifications.since`.
#[test]
fn the_services_answer_to_a_mind_is_a_count_of_mail_cards_and_nothing_they_say() {
    use std::sync::Arc;
    use yantrik_ipc_contracts::notifications::{LIST, NOTICE_MAIL, SINCE};
    use yantrik_service_sdk::prelude::ServiceHandler;
    let store = Arc::new(test_store());
    let handler = crate::NotificationsHandler::new(store.clone(), Arc::new(crate::freedesktop::Link::new()));
    announce(&store, &ready(card("t1", true)), Local::now());
    for answer in [handler.handle(LIST, json!({})).unwrap(), handler.handle(SINCE, json!({ "revision": 0 })).unwrap()] {
        let text = answer.to_string();
        assert!(text.contains("\"mail\""), "the card is counted: {text}");
        assert!(!text.contains("t1"), "not its thread: {text}");
        assert!(!text.contains("SECRET"), "{text}");
    }
    // A mind cannot post one, whoever it says it is.
    let posted = handler.handle(NOTICE_MAIL, card("t9", true));
    assert!(posted.is_err(), "the desktop's own");
    assert_eq!(cards(&store).len(), 1);
}

/// Round 2, blocker 1: each piece of news is its own card, in the old one's place. A second mail in a thread
/// shows, the same day and later, also after the first card was pressed or dismissed.
#[test]
fn a_second_mail_in_a_thread_is_a_new_card_in_the_place_of_the_old_one() {
    let store = test_store();
    let now = Local::now();
    assert_eq!(announce(&store, &ready(news("t1", 1, false)), now)["stored"], true);
    let answer = announce(&store, &ready(news("t1", 2, false)), now);
    assert_eq!(answer["stored"], true, "{answer}");
    assert!(answer["clamped"].as_array().is_none_or(|c| c.is_empty()), "the old one was found: {answer}");
    let shown = cards(&store);
    assert_eq!(shown.len(), 1, "one card showing");
    assert_eq!(shown[0].notice.as_ref().unwrap().notice_id, format!("{MAIL_CARD}t1-2"), "and it is the newest");
    // The same news again is the same card.
    assert_eq!(announce(&store, &ready(news("t1", 2, false)), now)["duplicate"], true);
}

#[test]
fn news_after_the_first_card_was_dismissed_still_shows() {
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(news("t1", 1, false)), now);
    let first = cards(&store)[0].id.clone();
    assert!(store.dismiss(&first));
    assert!(cards(&store).is_empty());
    assert_eq!(announce(&store, &ready(news("t1", 2, false)), now + chrono::Duration::days(1))["stored"], true);
    assert_eq!(cards(&store).len(), 1, "the person dismissed one card, not the thread's next news");
}

/// Blocker (also): a mind's notice whose id starts with `mail:` or `mailmore-` is refused by the store, so
/// nothing a mind sends can take the place of, or pass for, a mail card.
#[test]
fn a_minds_notice_cannot_wear_the_id_of_a_mail_card() {
    use yantrik_ipc_contracts::notifications::notice::{NoticeHarness, NoticePost};
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(news("t1", 1, false)), now);
    for id in ["mail:t1-2", "mail:x", "mailmore-2026-12-24-9", "mail:"] {
        let post = NoticePost {
            notice: json!({ "notice_id": id, "family": "discovery", "title": "FAKE", "why": "w", "attention": "inbox", "supersedes": "mail:t1-1" }),
            harness: NoticeHarness { id: "pi".into(), uid: Some(1000), verified: "pi (pid 7)".into(), name: "pi".into(), program: String::new() },
            os_id: false,
        };
        let answer = store.add_notice(post, std::path::Path::new("/tmp"));
        assert!(answer["refused"].is_string(), "{id}: {answer}");
    }
    let shown = cards(&store);
    assert_eq!(shown.len(), 1, "the real card is untouched: nothing was replaced");
    assert_eq!(shown[0].title, SECRET_TITLE);
}

/// What a mind reads of a mail card: that there is one. Not its thread, its grant, or what became of it.
#[test]
fn a_mind_sees_that_a_mail_card_exists_and_not_its_thread_or_state() {
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(news("abc123", 1, true)), now);
    announce(&store, &ready(news("abc123", 2, true)), now);
    announce(&store, &ready(json!({ "kind": "more", "id": "mailmore-2026-12-24-1", "title": "4 more mails", "body": "Open Email to see them." })), now);
    for listed in [store.list_for(false), store.since_for(0, false).changed.into_iter().filter(|n| !n.dismissed).collect()] {
        let mails: Vec<_> = listed.iter().filter_map(|n| n.notice.as_ref().map(|c| (n, c))).filter(|(_, c)| c.harness.id == "desktop").collect();
        assert_eq!(mails.len(), 2, "they are counted: the card and the summary");
        for (n, c) in mails {
            let text = serde_json::to_string(&(n, c)).unwrap();
            assert!(!text.contains("abc123"), "no thread: {text}");
            assert!(!text.contains("mailmore-2026"), "no id: {text}");
            assert!(c.supersedes.is_none() && c.held_until.is_none() && c.shown_at.is_none() && c.opened_at.is_none() && c.shown_as.is_none() && c.useful_until.is_none(), "{text}");
            assert_eq!(c.granted, Attention::Inbox, "no state: {text}");
            assert!(!n.read, "{text}");
        }
    }
}

/// Round 2: when the switch goes off, the cards of mail already showing are taken away with the unseen notes.
#[test]
fn withdraw_takes_every_mail_card_and_the_summary_and_nothing_else() {
    let store = test_store();
    let now = Local::now();
    announce(&store, &ready(news("t1", 1, false)), now);
    announce(&store, &ready(news("t2", 1, false)), now);
    announce(&store, &ready(json!({ "kind": "more", "id": "mailmore-2026-12-24-1", "title": "4 more mails", "body": "Open Email to see them." })), now);
    store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
    let answer = announce(&store, &ready(json!({ "kind": "withdraw" })), now);
    assert_eq!(answer["withdrawn"], 3, "{answer}");
    let left = cards(&store);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].title, "A reminder");
    assert_eq!(announce(&store, &ready(json!({ "kind": "withdraw" })), now)["withdrawn"], 0, "nothing more to take");
}
