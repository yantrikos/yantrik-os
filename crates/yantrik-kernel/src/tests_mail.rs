//! The mail adapter over a fake service: what it sends, what it turns the answers into, and that
//! none of the mail's text reaches the brain's store.

use std::cell::RefCell;

use serde_json::{json, Value};
use yantrik_ipc_contracts::email::{method, MailAuth, MailSender, MailSignal, TextForJudge};

use crate::fake::*;
use crate::mail::{group_key, identity, to_signal, MailAdapter, Rpc};
use crate::pump::{pump, Budget, Stop};
use crate::{Adapter, Result};

const MARK: &str = "ZZMARKERZZ";

fn mail(account: &str, uid: u32, thread: &str) -> MailSignal {
    MailSignal {
        kind: "mail.new".into(),
        id: format!("mail/{account}/INBOX/7/{uid}"),
        account: account.into(),
        mailbox: "INBOX".into(),
        uidvalidity: 7,
        uid,
        message_id: format!("<{MARK}{uid}@x>"),
        thread_id: thread.into(),
        from: format!("{MARK}.sender@example.com"),
        to: vec![format!("{MARK}.me@example.com")],
        subject: format!("{MARK} a subject"),
        received_at: NOW as i64 - 30,
        sender: MailSender::Stranger,
        authenticated: MailAuth::Unknown,
        list_mail: false,
        has_attachments: false,
        needs_review: false,
    }
}

/// The email service as the shell sees it: a pending list, and a record of what was asked.
struct Service {
    pending: RefCell<Vec<MailSignal>>,
    enabled: bool,
    asked: RefCell<Vec<(String, Value)>>,
}

impl Service {
    fn new(pending: Vec<MailSignal>) -> Self {
        Service { pending: RefCell::new(pending), enabled: true, asked: RefCell::new(Vec::new()) }
    }
}

impl Rpc for &Service {
    fn call(&self, m: &str, params: Value) -> Result<Value> {
        self.asked.borrow_mut().push((m.to_string(), params.clone()));
        Ok(match m {
            method::ADAPTER_DESCRIBE => json!({ "system": "mail", "enabled": self.enabled, "accounts": [] }),
            method::SYNC => json!({ "status": "ok", "more": false, "new_signals": 0 }),
            method::PENDING => {
                let n = params["limit"].as_u64().unwrap() as usize;
                json!({ "signals": self.pending.borrow().iter().take(n).collect::<Vec<_>>() })
            }
            method::ACK => {
                let ids: Vec<String> = serde_json::from_value(params["identities"].clone()).unwrap();
                let before = self.pending.borrow().len();
                self.pending.borrow_mut().retain(|s| !ids.contains(&s.id));
                json!({ "acked": before - self.pending.borrow().len() })
            }
            method::TEXT_FOR_JUDGE if params["key"] == identity("mail/acct/INBOX/7/1") => json!({ "status": "text", "subject": MARK, "body": MARK, "cut": false }),
            method::TEXT_FOR_JUDGE => json!({ "status": "gone", "x": MARK }),
            _ => panic!("not an adapter method"),
        })
    }
}

/// 9. No outside text: the marker is in the mail's every field and in no row of any table.
#[test]
fn no_text_of_a_mail_reaches_any_table() {
    let svc = Service::new(vec![mail(&format!("{MARK}-me-example-com"), 1, MARK), mail(&format!("{MARK}-me-example-com"), 2, MARK)]);
    let a = MailAdapter::new(&svc);
    let c = mem();
    let r = pump(&c, NOW, ON, &a, Budget { batches: 5, sync_due: true, deadline: None, describe: true });
    assert_eq!((r.taken, r.acked, r.stop), (2, 2, Stop::Empty));
    assert!(svc.pending.borrow().is_empty(), "the service's own identities were acknowledged");
    let all = dump_all(&c);
    assert!(all.iter().map(|(_, rows)| rows.len()).sum::<usize>() > 0);
    for (table, rows) in &all {
        for row in rows {
            for cell in row {
                assert!(!cell.contains(MARK), "{table} holds the marker: {cell}");
                assert!(!cell.contains("example.com"), "{table} holds an address: {cell}");
            }
        }
    }
    assert_eq!((count(&c, "agenda"), count(&c, "agenda_evidence")), (1, 2), "one thread, one entry, two pieces of evidence");
}

/// 5 (from the adapter's side). The group key is a hash of account and thread; the text is not in it.
#[test]
fn two_accounts_with_one_thread_text_are_two_groups_and_one_thread_is_one() {
    let (a1, a2) = (mail("acct-one", 1, "thread-x"), mail("acct-two", 1, "thread-x"));
    assert_ne!(to_signal(&a1).group_key, to_signal(&a2).group_key);
    assert_ne!(to_signal(&a1).namespace, to_signal(&a2).namespace);
    assert_eq!(to_signal(&a1).group_key, to_signal(&mail("acct-one", 9, "thread-x")).group_key);
    assert_ne!(to_signal(&a1).group_key, to_signal(&mail("acct-one", 1, "thread-y")).group_key);
    assert_eq!(to_signal(&a1).group_key, group_key("acct-one", "thread-x", &a1.from));
    for s in [to_signal(&a1), to_signal(&a2)] {
        assert!(!s.group_key.contains("thread") && !s.identity.contains("acct") && !s.namespace.contains("acct"));
        assert!(s.labels.untrusted());
    }
    let c = mem();
    let svc = Service::new(vec![a1, a2]);
    pump(&c, NOW, ON, &MailAdapter::new(&svc), Budget { batches: 2, sync_due: false, deadline: None, describe: true });
    assert_eq!(count(&c, "agenda"), 2);
}

/// The labels carry over as labels.
#[test]
fn the_labels_and_the_review_flag_carry_over() {
    let mut m = mail("a", 1, "t");
    m.sender = MailSender::SelfSent;
    m.authenticated = MailAuth::Pass;
    let own = to_signal(&m);
    assert_eq!(own.labels.sender, yantrik_brain::ingest::Sender::Own);
    m.authenticated = MailAuth::Fail;
    m.list_mail = true;
    m.needs_review = true;
    let s = to_signal(&m);
    let l = &s.labels;
    assert_eq!(format!("{:?} {:?} {} {}", l.sender, l.authenticated, l.list, s.needs_review), "Stranger Fail true true");
    assert_eq!(s.at, m.received_at);
}

/// Only calls that read or settle: the five methods, and an ack names only what was offered.
#[test]
fn the_adapter_makes_only_the_five_calls_and_acks_only_what_it_offered() {
    let svc = Service::new(vec![mail("a", 1, "t")]);
    let a = MailAdapter::new(&svc);
    assert_eq!(a.ack(&["not-offered".to_string()]).unwrap(), 0, "nothing offered yet, nothing to settle");
    assert!(svc.asked.borrow().is_empty(), "and the service was not even asked");
    let got = a.pending(50).unwrap().signals;
    assert_eq!(a.ack(&[got[0].identity.clone(), "someone-else".to_string()]).unwrap(), 1);
    assert_eq!(a.ack(&[got[0].identity.clone()]).unwrap(), 0, "a second ack settles nothing");
    let asked = svc.asked.borrow();
    let ack = asked.iter().find(|(m, _)| m == method::ACK).unwrap();
    assert_eq!(ack.1["identities"], json!(["mail/a/INBOX/7/1"]));
    assert!(asked.iter().all(|(m, _)| [method::ADAPTER_DESCRIBE, method::SYNC, method::PENDING, method::ACK].contains(&m.as_str())));
}

/// 7 (over the mail adapter). Off in the service: no sync, no pending.
#[test]
fn a_service_with_the_adapter_off_is_not_synced_or_asked_for_pending() {
    let mut svc = Service::new(vec![mail("a", 1, "t")]);
    svc.enabled = false;
    let c = mem();
    let r = pump(&c, NOW, ON, &MailAdapter::new(&svc), Budget { batches: 5, sync_due: true, deadline: None, describe: true });
    assert_eq!(r.stop, Stop::Disabled);
    let asked = svc.asked.borrow();
    assert_eq!(asked.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), [method::ADAPTER_DESCRIBE]);
}

#[test]
fn an_answer_that_is_not_a_signal_is_an_error_not_a_guess() {
    struct Odd;
    impl Rpc for Odd {
        fn call(&self, _: &str, _: Value) -> Result<Value> {
            Ok(json!({ "signals": [{ "kind": "mail.new" }] }))
        }
    }
    assert!(MailAdapter::new(Odd).pending(50).unwrap().signals.is_empty());
}

/// Review 2 (over the mail adapter): one unreadable item among three.
#[test]
fn one_unreadable_item_among_three_is_counted_and_left_pending() {
    let svc = Service::new(vec![mail("a", 1, "t"), mail("a", 2, "t"), mail("a", 3, "t")]);
    let mut items: Vec<Value> = svc.pending.borrow().iter().map(|m| serde_json::to_value(m).unwrap()).collect();
    items[1] = json!({ "kind": "mail.new", "id": "broken" });
    struct Raw<'a>(&'a Service, Vec<Value>);
    impl Rpc for Raw<'_> {
        fn call(&self, m: &str, p: Value) -> Result<Value> {
            if m == method::PENDING {
                let left: Vec<Value> = self.1.iter().filter(|v| self.0.pending.borrow().iter().any(|s| v["id"] == s.id.as_str()) || v["id"] == "broken").cloned().collect();
                return Ok(json!({ "signals": left }));
            }
            (&*self.0).call(m, p)
        }
    }
    let c = mem();
    let r = pump(&c, NOW, ON, &MailAdapter::new(Raw(&svc, items)), Budget { batches: 5, sync_due: false, deadline: None, describe: true });
    assert_eq!((r.taken, r.acked, r.unreadable), (2, 2, 1));
    assert_eq!(svc.pending.borrow().len(), 1, "the one that could not be read is still pending");
}

/// Review 8: a sender the service calls known or own, whose check did not pass, is a stranger here.
#[test]
fn a_known_or_own_sender_without_a_pass_is_a_stranger() {
    use yantrik_brain::ingest::Sender;
    for (who, auth, want) in [
        (MailSender::Known, MailAuth::Pass, Sender::Known),
        (MailSender::Known, MailAuth::Unknown, Sender::Stranger),
        (MailSender::Known, MailAuth::Fail, Sender::Stranger),
        (MailSender::SelfSent, MailAuth::Unknown, Sender::Stranger),
        (MailSender::SelfSent, MailAuth::Pass, Sender::Own),
        (MailSender::Stranger, MailAuth::Pass, Sender::Stranger),
    ] {
        let mut m = mail("a", 1, "t");
        (m.sender, m.authenticated) = (who, auth);
        assert_eq!(to_signal(&m).labels.sender, want, "{who:?} {auth:?}");
    }
}

/// Review 7: mails with no thread are not one thread, and a kind is passed on as the service sent it.
#[test]
fn mails_with_no_thread_are_their_own_groups_and_a_kind_is_kept() {
    let svc = Service::new(vec![mail("a", 1, ""), mail("a", 2, "")]);
    let c = mem();
    pump(&c, NOW, ON, &MailAdapter::new(&svc), Budget { batches: 2, sync_due: false, deadline: None, describe: true });
    assert_eq!((count(&c, "agenda"), count(&c, "agenda_evidence")), (2, 2));
    assert_ne!(to_signal(&mail("a", 1, "")).group_key, group_key("a", "", &mail("a", 1, "").from));

    let mut other = mail("a", 3, "t");
    other.kind = "mail.other".into();
    assert_eq!(to_signal(&other).kind, "mail.other");
    let svc = Service::new(vec![other]);
    let c = mem();
    let r = pump(&c, NOW, ON, &MailAdapter::new(&svc), Budget { batches: 2, sync_due: false, deadline: None, describe: true });
    assert_eq!((r.taken, r.acked), (1, 1));
    assert!(svc.pending.borrow().is_empty());
    let kind: String = c.query_row("SELECT kind FROM signals_taken", [], |r| r.get(0)).unwrap();
    assert_eq!((kind.as_str(), count(&c, "agenda")), ("mail.other", 0));
}

/// The door's own words: `describe` keeps counts, a time, one bool and an allow-listed profile word,
/// and nothing of an account's id or error text; `sync` tells its three answers apart.
#[test]
fn describe_keeps_only_what_is_safe_and_sync_tells_three_answers_apart() {
    use crate::{SyncState, Vouch};
    struct Canned(Value);
    impl Rpc for Canned {
        fn call(&self, m: &str, _: Value) -> Result<Value> {
            Ok(if m == method::ADAPTER_DESCRIBE { self.0.clone() } else { json!({ "status": self.0["status"], "more": true, "new_signals": 4 }) })
        }
    }
    let d = json!({ "system": "mail", "enabled": true, "accounts": [
        { "account": format!("{MARK}-a"), "last_sync": 100, "last_error": null, "vouching": { "profile": "hostinger", "version": 1, "evidence": MARK } },
        { "account": format!("{MARK}-b"), "last_sync": 250, "last_error": format!("{MARK} refused"), "vouching": { "profile": format!("{MARK}-unknown"), "version": 1 } },
        { "account": format!("{MARK}-c"), "last_sync": null, "last_error": null, "vouching": { "profile": null, "evidence": MARK } },
    ]});
    let got = MailAdapter::new(Canned(d)).describe().unwrap();
    assert_eq!((got.accounts, got.last_sync, got.trouble), (3, Some(250), true));
    assert_eq!(got.vouching, vec![Vouch::Hostinger, Vouch::Other, Vouch::None]);
    assert!(!format!("{got:?}").contains(MARK), "no account id, error text or profile name is kept");
    for (status, want) in [("ok", SyncState::Read), ("disabled", SyncState::Off), ("restarted", SyncState::Restarted)] {
        let a = MailAdapter::new(Canned(json!({ "status": status })));
        let s = a.sync().unwrap();
        assert_eq!((s.state, s.more, s.new_signals), (want, true, 4), "{status}");
    }
    assert!(MailAdapter::new(Canned(json!({ "status": "strange" }))).sync().is_err());
}

#[test]
fn the_switch_is_a_call_that_answers_what_the_service_holds() {
    let svc = Service::new(vec![]);
    struct Set<'a>(&'a Service);
    impl Rpc for Set<'_> {
        fn call(&self, m: &str, p: Value) -> Result<Value> {
            assert_eq!(m, method::ADAPTER_SET_ENABLED);
            self.0.asked.borrow_mut().push((m.to_string(), p.clone()));
            Ok(json!({ "enabled": p["on"] }))
        }
    }
    let a = MailAdapter::new(Set(&svc));
    assert!(a.set_enabled(true).unwrap());
    assert!(!a.set_enabled(false).unwrap());
    assert_eq!(svc.asked.borrow()[0].1, json!({ "on": true }));
}

/// The brain keeps this name for a mail it took long ago: it may never change.
#[test]
fn a_mail_is_asked_for_by_the_name_the_brain_keeps() {
    assert_eq!(identity("mail/acct/INBOX/7/1"), "0bd6ac1772c21ce81b4219241e39ff61");
    let svc = Service::new(vec![]);
    let a = MailAdapter::new(&svc);
    assert!(matches!(a.text_for_judge(&identity("mail/acct/INBOX/7/1")).unwrap(), TextForJudge::Text { cut: false, .. }));
    assert!(matches!(a.text_for_judge("other").unwrap(), TextForJudge::Gone));
    let asked = serde_json::to_string(&*svc.asked.borrow()).unwrap();
    assert!(!asked.contains("acct"), "only the hash is sent: {asked}");
}

/// #1828: a stranger who knows a thread's id (it is in every reply's headers) must not join the thread, or
/// the entry's notice, which says who wrote, would be replaced by theirs.
#[test]
fn a_thread_is_the_thread_of_one_sender_and_a_stranger_who_knows_its_id_is_not_in_it() {
    let (ravi, stranger) = (mail("a", 1, "thread-x"), { let mut m = mail("a", 2, "thread-x"); m.from = "mallory@evil.example".into(); m });
    assert_ne!(to_signal(&ravi).group_key, to_signal(&stranger).group_key, "same account, same thread, another sender");
    // The same sender, however the address is written.
    let mut again = mail("a", 3, "thread-x");
    again.from = format!("  {}  ", ravi.from.to_uppercase());
    assert_eq!(to_signal(&ravi).group_key, to_signal(&again).group_key);
    assert_ne!(group_key("a", "t", "x@y"), group_key("a", "t", ""), "no sender is not any sender");
    // None of the three is in the key, and the pieces cannot be moved across each other.
    for s in [to_signal(&ravi), to_signal(&stranger)] {
        assert!(!s.group_key.contains("mallory") && !s.group_key.contains("sender") && !s.group_key.contains("thread"));
    }
    assert_ne!(group_key("ab", "c", "d"), group_key("a", "bc", "d"));
    assert_ne!(group_key("a", "bc", "d"), group_key("a", "b", "cd"));
    // In the agenda: a mail from the stranger is its own entry, and the first one keeps its title.
    let c = mem();
    let svc = Service::new(vec![ravi, stranger]);
    pump(&c, NOW, ON, &MailAdapter::new(&svc), Budget { batches: 2, sync_due: false, deadline: None, describe: true });
    assert_eq!(count(&c, "agenda"), 2);
}
