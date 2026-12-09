//! Spending a grant writes its receipt, and returns (#1545: the receipt reads the store the spend had locked).

use crate::approvals::{self, Asked, Verified};
use serde_json::json;
use std::sync::mpsc;
use std::time::Duration;

fn granted(app: &str, action: &str, args: serde_json::Value) -> String {
    let asked = Asked { app, action, grade: "standard", purpose: "a receipt test", published: "", target: "", explained: "" };
    let id = approvals::request("receipt-test 1.0", Verified { line: "a test".into(), ..Verified::default() }, asked, args).unwrap().id;
    approvals::grant(&id).unwrap();
    id
}

/// `f` on a thread of its own: a deadlock is a failed test and not a hung one.
fn within_five_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(5)).expect("the spend did not return: the store is locked twice")
}

#[test]
fn spending_a_grant_returns_and_writes_one_receipt_with_the_card() {
    let args = json!({ "text": "receipt-spend-1" });
    let id = granted("notes", "receipt_spend_note", args.clone());
    let spent = within_five_seconds({
        let (id, args) = (id.clone(), args.clone());
        move || approvals::consume(&id, "notes", "receipt_spend_note", &args)
    });
    assert!(spent.is_ok(), "{spent:?}");
    let mine: Vec<_> = crate::receipts::since(0).into_iter().filter(|r| r.card.as_deref() == Some(id.as_str())).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0].source.as_str(), mine[0].app.as_str(), mine[0].action.as_str()), ("grant", "notes", "receipt_spend_note"));
    assert_eq!(mine[0].claimed, "receipt-test 1.0");
    assert_eq!(mine[0].state, crate::receipts::State::Done);
    // A second spend is refused and writes nothing more.
    assert!(approvals::consume(&id, "notes", "receipt_spend_note", &args).is_err());
    assert_eq!(crate::receipts::since(0).iter().filter(|r| r.card.as_deref() == Some(id.as_str())).count(), 1);
}

#[test]
fn a_spent_send_is_a_send_with_its_recipients() {
    let args = json!({ "to": "\"priya@example.com\"", "subject": "\"Hello\"" });
    let id = granted("shell", "send_mail", args.clone());
    within_five_seconds({
        let (id, args) = (id.clone(), args.clone());
        move || approvals::consume(&id, "shell", "send_mail", &args)
    })
    .unwrap();
    let r = crate::receipts::since(0).into_iter().find(|r| r.card.as_deref() == Some(id.as_str())).unwrap();
    assert_eq!(r.state, crate::receipts::State::Sent);
    assert_eq!(r.recipients, ["Priya"]);
}

#[test]
fn a_refused_spend_writes_no_receipt() {
    let id = granted("notes", "receipt_spend_other", json!({ "a": 1 }));
    assert!(approvals::consume(&id, "notes", "receipt_spend_other", &json!({ "a": 2 })).is_err());
    assert!(crate::receipts::since(0).iter().all(|r| r.card.as_deref() != Some(id.as_str())));
}
