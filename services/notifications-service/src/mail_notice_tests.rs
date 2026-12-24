//! The cards of a mail that matters (#1828, round 3): one call, the whole set, idempotent. Bounds, the same rev
//! left alone (also when swept), another rev in the old one's place, what is not wanted gone and not archived, an
//! interrupt once per rev and the day's two, and what a mind may see of a card.

use chrono::Local;
use serde_json::json;
use yantrik_ipc_contracts::notifications::notice::Attention;

use crate::mail_notice::{announce, Ready, MAIL_CARD, MAIL_SUMMARY};
use crate::store::Store;

pub(crate) fn test_store() -> Store {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!("mail-notice-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_file(&path);
    Store::open(path)
}

const SECRET_TITLE: &str = "SECRET-TITLE Ravi asks you something";
const SECRET_WHY: &str = "SECRET-WHY It asks you a question.";

/// A thread's key: 32 hex digits.
pub(crate) fn key(n: u32) -> String {
    format!("{n:032x}")
}

pub(crate) fn card(thread: u32, rev: &str, interrupt: bool) -> serde_json::Value {
    json!({ "thread": key(thread), "rev": rev, "title": SECRET_TITLE, "why": SECRET_WHY, "interrupt": interrupt, "mail": format!("{thread:x}{rev}") })
}

/// The next order number: one that only grows, as the shell's does.
pub(crate) fn next_order() -> serde_json::Value {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    json!({ "generation": 1, "count": N.fetch_add(1, Ordering::Relaxed) })
}

pub(crate) fn set(cards: Vec<serde_json::Value>, more: Option<serde_json::Value>) -> serde_json::Value {
    json!({ "kind": "set", "order": next_order(), "cards": cards, "more": more })
}

fn summary(rev: &str) -> serde_json::Value {
    json!({ "rev": rev, "title": "SECRET-MORE 4 more mails", "body": "SECRET-BODY Open Email to see them." })
}

pub(crate) fn send(store: &Store, p: serde_json::Value) -> serde_json::Value {
    announce(store, &Ready::parse(&p).unwrap(), Local::now())
}

pub(crate) fn shown(store: &Store) -> Vec<yantrik_ipc_contracts::notifications::Notification> {
    store.list().into_iter().filter(|n| n.notice.is_some() && !n.dismissed).collect()
}

fn held(answer: &serde_json::Value) -> Vec<String> {
    answer["held"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

#[test]
fn the_request_is_read_with_bounds_and_a_bad_one_is_refused() {
    assert!(Ready::parse(&set(vec![card(1, "ab12", true)], Some(summary("cd34")))).is_ok());
    assert!(Ready::parse(&set(vec![], None)).is_ok(), "the empty set is the set for Off");
    let long = "a".repeat(17);
    let many: Vec<_> = (0..49).map(|i| card(i, "ab", false)).collect();
    let with = |k: &str, v: serde_json::Value| {
        let mut c = card(1, "ab", true);
        c[k] = v;
        set(vec![c], None)
    };
    for bad in [
        json!({}),
        json!({ "kind": "card", "thread": key(1), "n": 1, "title": "t", "why": "w" }),
        json!({ "kind": "withdraw" }),
        json!({ "kind": "set" }),
        json!({ "kind": "set", "cards": "x" }),
        set(many, None),
        set(vec![card(1, "ab", true), card(1, "cd", true)], None),
        with("thread", json!("ab")),
        with("thread", json!("../etc")),
        with("thread", json!(key(10).to_uppercase())),
        with("rev", json!("")),
        with("rev", json!(long.clone())),
        with("rev", json!("xyz")),
        with("title", json!("")),
        with("why", json!("")),
        with("title", json!("t".repeat(500))),
        set(vec![], Some(json!({ "rev": "zz", "title": "t", "body": "b" }))),
        set(vec![], Some(json!({ "rev": "ab", "title": "", "body": "b" }))),
        set(vec![], Some(json!({ "rev": "ab", "title": "t", "body": "" }))),
        set(vec![], Some(json!({ "rev": long, "title": "t", "body": "b" }))),
    ] {
        assert!(Ready::parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_set_is_made_and_the_same_set_again_changes_nothing() {
    let store = test_store();
    let p = set(vec![card(1, "aa", true), card(2, "bb", false)], Some(summary("cc")));
    let answer = send(&store, p.clone());
    assert_eq!(answer["complete"], true, "{answer}");
    let mut want = vec![format!("{MAIL_CARD}{}-aa", key(1)), format!("{MAIL_CARD}{}-bb", key(2)), format!("{MAIL_SUMMARY}cc")];
    want.sort();
    assert_eq!(held(&answer), want);
    let first = store.list();
    let again = send(&store, p);
    assert_eq!(held(&again), want);
    assert_eq!(store.list().len(), first.len(), "no card twice");
    assert_eq!(serde_json::to_value(store.list()).unwrap(), serde_json::to_value(first).unwrap(), "nothing changed");
    let c = shown(&store);
    assert_eq!(c.len(), 3);
    let first_card = c.iter().find(|n| n.title == SECRET_TITLE && n.notice.as_ref().unwrap().granted == Attention::Interrupt);
    assert!(first_card.is_some(), "a card that may interrupt, within the day's two");
    let n = c.iter().find(|n| n.notice.as_ref().unwrap().notice_id.starts_with(MAIL_SUMMARY)).unwrap();
    assert_eq!(n.notice.as_ref().unwrap().granted, Attention::Inbox, "a summary never interrupts");
    assert_eq!(n.notice.as_ref().unwrap().action.as_ref().map(|a| a.reference.as_str()), Some("email"));
}

#[test]
fn another_rev_takes_the_old_ones_place_and_what_is_not_in_the_set_goes() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], Some(summary("51"))));
    let answer = send(&store, set(vec![card(1, "a2", false)], Some(summary("52"))));
    let mut want = vec![format!("{MAIL_CARD}{}-a2", key(1)), format!("{MAIL_SUMMARY}52")];
    want.sort();
    assert_eq!(held(&answer), want);
    assert_eq!(answer["complete"], true);
    assert_eq!(shown(&store).len(), 2);
    assert_eq!(store.list().into_iter().filter(|n| n.notice.is_some()).count(), 2, "none is kept");
    // The empty set takes the rest.
    let none = send(&store, set(vec![], None));
    assert_eq!((held(&none).len(), none["complete"].clone()), (0, json!(true)));
    assert!(store.list().into_iter().all(|n| n.notice.is_none()));
}

#[test]
fn the_same_rev_is_left_alone_also_when_the_person_swept_it_away() {
    let store = test_store();
    let p = set(vec![card(1, "aa", false)], Some(summary("51")));
    send(&store, p.clone());
    for n in shown(&store) {
        assert!(store.dismiss(&n.id));
    }
    assert!(shown(&store).is_empty());
    let answer = send(&store, p);
    assert_eq!(answer["complete"], true, "{answer}");
    assert!(shown(&store).is_empty(), "swept stays swept");
    // News is another rev: it shows.
    send(&store, set(vec![card(1, "a2", false)], Some(summary("51"))));
    assert_eq!(shown(&store).len(), 1);
    // And what was swept and is no longer wanted does not stay behind.
    send(&store, set(vec![], None));
    assert!(store.list().into_iter().all(|n| n.notice.is_none()), "a swept card of mail is not kept");
}

#[test]
fn nothing_taken_away_goes_to_the_archive() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], Some(summary("51"))));
    send(&store, set(vec![], None));
    let archive = store.archive_path();
    let text = std::fs::read_to_string(&archive).unwrap_or_default();
    assert!(!text.contains("SECRET"), "{text}");
    assert!(!text.contains("mail:"), "{text}");
}

#[test]
fn an_interrupt_is_asked_for_once_per_rev_and_only_two_a_day_are_granted() {
    let store = test_store();
    // Three cards that ask to interrupt: two are, the third waits in the inbox.
    send(&store, set(vec![card(1, "aa", true), card(2, "bb", true), card(3, "cc", true)], None));
    let granted = |s: &Store| shown(s).iter().filter(|n| n.notice.as_ref().unwrap().granted == Attention::Interrupt).count();
    assert_eq!(granted(&store), 2);
    // The same set many times asks for nothing more.
    for _ in 0..5 {
        send(&store, set(vec![card(1, "aa", true), card(2, "bb", true), card(3, "cc", true)], None));
    }
    assert_eq!(granted(&store), 2);
    assert_eq!(shown(&store).len(), 3);
}

#[test]
fn a_mind_reads_neither_the_title_nor_the_reason_of_a_mail_card_only_how_many() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", true)], Some(summary("51"))));
    store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
    for (what, listed) in [("list", store.list_for(false)), ("since", store.since_for(0, false).changed)] {
        let text = serde_json::to_string(&listed).unwrap();
        assert!(!text.contains("SECRET"), "{what}: {text}");
        assert!(!text.contains(&key(1)), "no thread: {what}: {text}");
        assert!(!text.contains("mailmore-"), "no id: {what}: {text}");
        let mails: Vec<_> = listed.iter().filter(|n| n.notice.as_ref().is_some_and(|c| c.notice_id == "mail")).collect();
        assert_eq!(mails.len(), 2, "{what}: they are counted");
        for n in mails {
            let c = n.notice.as_ref().unwrap();
            assert!(c.supersedes.is_none() && c.held_until.is_none() && c.shown_at.is_none() && c.opened_at.is_none() && c.shown_as.is_none() && c.useful_until.is_none());
            assert_eq!(c.granted, Attention::Inbox);
            assert!(!n.read);
            assert!(c.action.is_none());
        }
        assert!(listed.iter().any(|n| n.title == "A reminder"), "{what}: the rest is as it was");
    }
    let desktop = serde_json::to_string(&store.list_for(true)).unwrap();
    assert!(desktop.contains("SECRET-TITLE") && desktop.contains("SECRET-WHY"), "the person sees their own mail's card");
}

#[test]
fn a_card_does_not_expire_on_the_services_own_clock() {
    // It leaves with its mails' three days, by what is wanted, not by the service's `useful_until`.
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    assert!(shown(&store)[0].notice.as_ref().unwrap().useful_until.is_none());
    store.expire_due(chrono::Utc::now() + chrono::Duration::days(30));
    assert_eq!(shown(&store).len(), 1, "nothing of mail is expired, archived or taken by the service's clock");
}

/// Round 4, 1: what is taken away is named in the poll, with the revision it went at.
#[test]
fn the_poll_names_what_was_taken_away_and_a_reader_that_is_too_old_reads_anew() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    let seen = store.since_for(0, true);
    let ids: Vec<String> = seen.changed.iter().map(|n| n.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    send(&store, set(vec![card(2, "bb", false)], None));
    let after = store.since_for(seen.revision, true);
    assert_eq!(after.removed.len(), 1, "{after:?}");
    assert!(ids.contains(&after.removed[0]) && !after.reset);
    // A reader that is current is told nothing it knows already.
    assert!(store.since_for(after.revision, true).removed.is_empty());
    // Only the last MAX_REMOVED are remembered: older than that, read everything anew.
    for i in 0..(yantrik_ipc_contracts::notifications::MAX_REMOVED as u32 + 20) {
        send(&store, set(vec![card(100 + i, "cc", false)], None));
    }
    let old = store.since_for(after.revision, true);
    assert!(old.reset, "a reader older than the removals the store remembers is told to start again");
    assert!(old.changed.iter().all(|n| !n.dismissed));
    // A reader ahead of the store (a restart that lost what it never wrote) reads anew too.
    assert!(store.since_for(store.revision() + 50, true).reset);
}

#[test]
fn what_a_restart_forgets_is_said_and_not_pretended() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    send(&store, set(vec![], None));
    let revision = store.revision();
    let path = std::env::temp_dir().join(format!("mail-notice-restart-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let one = Store::open(path.clone());
    send(&one, set(vec![card(1, "aa", false)], None));
    send(&one, set(vec![], None));
    let before = one.since_for(0, true).revision;
    let two = Store::open(path);
    assert!(two.since_for(before.saturating_sub(1), true).reset, "removals before this start are not remembered");
    assert!(two.since_for(before, true).reset, "a desktop that was up all the while reads everything anew");
    let now = two.since_for(0, true).revision;
    assert!(!two.since_for(now, true).reset, "once");
    let _ = revision;
}

/// Round 4, 6: done means on disk, and an older order is refused.
#[test]
fn complete_is_said_only_when_the_file_is_saved() {
    let store = test_store();
    let answer = send(&store, set(vec![card(1, "aa", false)], None));
    assert_eq!(answer["complete"], true);
    // The file cannot be written: the cards are made, but it is not complete, and the next call is.
    let main = store.path_for_tests();
    let temp = main.with_extension(format!("tmp{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let hurt = send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    assert_eq!(hurt["complete"], false, "not on disk, not done: {hurt}");
    std::fs::remove_dir(&temp).unwrap();
    let healed = send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    assert_eq!(healed["complete"], true, "{healed}");
}

#[test]
fn a_set_older_than_the_newest_taken_is_refused_and_changes_nothing() {
    let store = test_store();
    let order = |g: u64, c: u64| json!({ "generation": g, "count": c });
    let with = |o: serde_json::Value, cards: Vec<serde_json::Value>| {
        let mut p = set(cards, None);
        p["order"] = o;
        p
    };
    assert_eq!(send(&store, with(order(2, 50), vec![card(1, "aa", false)]))["complete"], true);
    let late = send(&store, with(order(2, 49), vec![card(2, "bb", false)]));
    assert_eq!(late["refused"], "older");
    assert_eq!(late["last"], json!([2, 50]));
    assert_eq!(late["complete"], false);
    assert_eq!(shown(&store).len(), 1, "what shows is what the newer set said");
    let older_generation = send(&store, with(order(1, 9_999_999), vec![]));
    assert_eq!(older_generation["refused"], "older", "generation first, then the count");
    assert_eq!(send(&store, with(order(2, 50), vec![card(1, "aa", false)]))["complete"], true, "the same order again is the same set");
    assert_eq!(send(&store, with(order(3, 1), vec![]))["complete"], true);
    // It is kept: a restart of the service does not forget it.
    let path = store.path_for_tests();
    drop(store);
    let again = Store::open(path);
    assert_eq!(send(&again, with(order(2, 51), vec![]))["refused"], "older");
}

/// Round 4, 7: an interrupt is asked for once per mail, ever.
#[test]
fn a_mail_asks_to_interrupt_once_even_when_its_card_is_made_again() {
    let store = test_store();
    let mut c = card(1, "aa", true);
    c["mail"] = json!("abc1");
    send(&store, set(vec![c.clone()], None));
    assert_eq!(shown(&store)[0].notice.as_ref().unwrap().granted, Attention::Interrupt);
    // Taken away, and wanted again under another rev (a new generation): the same mail does not interrupt again.
    send(&store, set(vec![], None));
    let mut again = card(1, "bb", true);
    again["mail"] = json!("abc1");
    send(&store, set(vec![again], None));
    let n = &shown(&store)[0];
    assert_eq!(n.notice.as_ref().unwrap().attention, Attention::Inbox, "asked for once");
    let mut other = card(2, "cc", true);
    other["mail"] = json!("abc2");
    send(&store, set(vec![other], None));
    assert!(shown(&store).iter().any(|n| n.notice.as_ref().unwrap().attention == Attention::Interrupt), "another mail may");
}

#[test]
fn the_answer_says_which_cards_the_person_swept_away() {
    let store = test_store();
    let answer = send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    assert_eq!(answer["swept"], json!([]));
    let n = shown(&store).into_iter().find(|n| n.notice.as_ref().unwrap().notice_id.contains("-aa")).unwrap();
    assert!(store.dismiss(&n.id));
    let after = send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    assert_eq!(after["swept"], json!([format!("{MAIL_CARD}{}-aa", key(1))]));
    assert_eq!(after["complete"], true, "a swept card is held, and not made again");
}

#[test]
fn the_services_answer_to_a_mind_is_a_count_of_mail_cards_and_nothing_they_say() {
    use std::sync::Arc;
    use yantrik_ipc_contracts::notifications::{LIST, NOTICE_MAIL, SINCE};
    use yantrik_service_sdk::prelude::ServiceHandler;
    let store = Arc::new(test_store());
    let handler = crate::NotificationsHandler::new(store.clone(), Arc::new(crate::freedesktop::Link::new()));
    send(&store, set(vec![card(1, "aa", true)], None));
    let described = handler.handle("app.describe", json!({})).unwrap();
    assert_eq!(described["state"]["count"], 1, "{described}");
    for answer in [handler.handle(LIST, json!({})).unwrap(), handler.handle(SINCE, json!({ "revision": 0 })).unwrap(), described] {
        let text = answer.to_string();
        assert!(text.contains("A mail"), "the card is counted: {text}");
        assert!(!text.contains(&key(1)), "not its thread: {text}");
        assert!(!text.contains("SECRET"), "{text}");
    }
    // A mind cannot post one, whoever it says it is.
    assert!(handler.handle(NOTICE_MAIL, set(vec![card(9, "aa", true)], None)).is_err(), "the desktop's own");
    assert_eq!(shown(&store).len(), 1);
}

fn texts_beside(store: &std::path::Path) -> Vec<(String, String)> {
    let stem = store.file_stem().unwrap().to_string_lossy().to_string();
    let files = std::fs::read_dir(store.parent().unwrap()).unwrap().flatten();
    files.filter(|f| f.file_name().to_string_lossy().starts_with(&stem)).map(|f| (f.file_name().to_string_lossy().to_string(), std::fs::read_to_string(f.path()).unwrap_or_default())).collect()
}

/// Review of round 4: the store is two files, and whatever becomes of one of them, no card comes back as a plain
/// notification that Off does not take away and a mind can read.
#[test]
fn one_file_without_the_other_never_leaves_a_mails_words_behind() {
    let sidecar = |p: &std::path::Path| crate::store::sidecar_path(p);
    let two = || {
        let store = test_store();
        store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
        assert_eq!(send(&store, set(vec![card(1, "aa", false)], Some(summary("cc"))))["complete"], true);
        let path = store.path_for_tests();
        (store, path)
    };
    let nothing_left = |path: std::path::PathBuf, case: &str| {
        let again = Store::open(path);
        assert_eq!(send(&again, set(vec![], None))["complete"], true, "{case}");
        let left: Vec<String> = again.list().into_iter().map(|n| n.title).collect();
        assert!(!format!("{left:?}").contains("SECRET"), "{case}: {left:?}");
        left
    };

    // The words are in one file only.
    let (_store, path) = two();
    let main = std::fs::read_to_string(&path).unwrap();
    assert!(!main.contains("SECRET") && main.contains("A reminder"), "{main}");
    assert!(std::fs::read_to_string(sidecar(&path)).unwrap().contains("SECRET-TITLE"));

    // At Off the sidecar is written and the main file is not: the disk is full, or the power goes.
    let (store, path) = two();
    let old_main = std::fs::read(&path).unwrap();
    send(&store, set(vec![], None));
    drop(store);
    std::fs::write(&path, old_main).unwrap();
    assert_eq!(nothing_left(path, "an old main file"), ["A reminder"]);

    // A card is being added when the power goes: the sidecar has it, the main file was never written.
    let (store, path) = two();
    let old_main = std::fs::read(&path).unwrap();
    send(&store, set(vec![card(2, "bb", false)], None));
    drop(store);
    std::fs::write(&path, old_main).unwrap();
    let again = Store::open(path.clone());
    let one = again.add_os_notice("Yantrik", json!({ "notice_id": "other-2", "family": "discovery", "title": "Another", "why": "w", "attention": "inbox" }));
    assert!(one.get("refused").is_none(), "{one}");
    let mut ids: Vec<String> = again.list().into_iter().map(|n| n.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), again.list().len(), "no id twice");
    drop(again);
    nothing_left(path.clone(), "a new sidecar");

    // The sidecar is damaged, or gone.
    let (store, path) = two();
    drop(store);
    std::fs::write(sidecar(&path), "{ not json").unwrap();
    assert_eq!(nothing_left(path, "a damaged sidecar"), ["A reminder"]);
    let (store, path) = two();
    drop(store);
    std::fs::remove_file(sidecar(&path)).unwrap();
    assert_eq!(nothing_left(path.clone(), "no sidecar"), ["A reminder"]);
    assert!(texts_beside(&path).iter().all(|(_, t)| !t.contains("SECRET")));
}

#[test]
fn the_cards_come_back_after_a_restart_in_their_place() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
    send(&store, set(vec![card(1, "aa", false), card(2, "bb", false)], None));
    let before = serde_json::to_value(store.list()).unwrap();
    let path = store.path_for_tests();
    drop(store);
    assert_eq!(serde_json::to_value(Store::open(path).list()).unwrap(), before);
}

#[test]
fn an_old_card_goes_without_a_line_in_the_archive() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    let archive = std::env::temp_dir().join(format!("mail-notice-archive-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&archive);
    let mut state = store.lock();
    for n in state.notifications.iter_mut() {
        n.dismissed = true;
        n.created_at = "2020-01-01T00:00:00Z".to_string();
    }
    crate::store::prune(&mut state, &archive);
    assert!(state.notifications.is_empty());
    assert!(!archive.exists(), "nothing of it is written anywhere");
}

#[test]
fn a_minds_notice_cannot_wear_the_id_of_a_mail_card() {
    use yantrik_ipc_contracts::notifications::notice::{NoticeHarness, NoticePost};
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    for id in ["mail:t1-2", "mail:x", "mailmore-2026-12-24-9", "mail:"] {
        let post = NoticePost {
            notice: json!({ "notice_id": id, "family": "discovery", "title": "FAKE", "why": "w", "attention": "inbox" }),
            harness: NoticeHarness { id: "pi".into(), uid: Some(1000), verified: "pi (pid 7)".into(), name: "pi".into(), program: String::new() },
            os_id: false,
        };
        let answer = store.add_notice(post, std::path::Path::new("/tmp"));
        assert!(answer["refused"].is_string(), "{id}: {answer}");
    }
    let shown = shown(&store);
    assert_eq!(shown.len(), 1, "the real card is untouched");
    assert_eq!(shown[0].title, SECRET_TITLE);
}

#[test]
fn a_card_that_is_not_ours_is_left_when_the_set_is_empty() {
    let store = test_store();
    send(&store, set(vec![card(1, "aa", false)], None));
    store.add_os_notice("Yantrik", json!({ "notice_id": "other-1", "family": "discovery", "title": "A reminder", "why": "You set it.", "attention": "inbox" }));
    send(&store, set(vec![], None));
    let left = shown(&store);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].title, "A reminder");
}
