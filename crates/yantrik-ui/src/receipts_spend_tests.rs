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

// ── The agent a receipt names is the one the OS verified (#1670) ────────────────────────────────

mod verified_agent {
    use super::*;
    use crate::receipts::{self, Object, Said};
    use crate::wire::lens_deeds::rows;
    use yantrik_ui_kit::deeds::Window;

    const KEY: &str = "ab12ab12ab12ab12ab12ab12ab12ab12";

    fn turn(agent: &str) -> Window {
        let now = crate::mind_mode::unix_now();
        Window { agent: agent.into(), companion: false, started: now.saturating_sub(30), ended: None, next_started: None }
    }

    fn note(id: &str, label: &str) -> Object {
        Object { kind: "note".into(), id: id.into(), label: label.into() }
    }

    fn entry(requester: &str, agent: &str, args_sha: &str) -> crate::mind_mode::AuditEntry {
        crate::mind_mode::AuditEntry {
            at: "12:03".into(),
            unix: crate::mind_mode::unix_now(),
            mode: "auto".into(),
            requester: requester.into(),
            verified: Verified { line: "python -m hermes_cli.main gateway (pid 696) \u{b7} a helper".into(), agent: agent.into(), ..Verified::default() },
            app: "notes".into(),
            action: "new_note".into(),
            args: Vec::new(),
            grade: "sensitive".into(),
            outcome: "ok".into(),
            args_sha: args_sha.into(),
            reported: String::new(),
        }
    }

    fn ids_of(all: &[receipts::Receipt], w: &Window) -> Vec<String> {
        rows(all, w).into_iter().map(|r| r.id).collect()
    }

    fn id_of(object: &str) -> String {
        receipts::since(0).into_iter().find(|r| r.object.as_ref().is_some_and(|o| o.id == object)).unwrap().id
    }

    /// A grant spent for `pi:c-1`, then the app's word that it made the note (the join), run through
    /// the conversation's own matching: the row is `pi:c-1`'s, and a second agent of the same mind
    /// whose turn overlaps does not get it.
    #[test]
    fn a_spent_grant_names_the_verified_agent_and_only_that_agents_turn_gets_the_row() {
        let args = json!({ "title": "verified-agent-grant" });
        let asked = Asked { app: "notes", action: "new_note", grade: "standard", purpose: "a receipt test", published: "", target: "", explained: "" };
        let id = approvals::request("pi", Verified { line: "a test".into(), agent: "pi:c-1".into(), ..Verified::default() }, asked, args.clone()).unwrap().id;
        approvals::grant(&id).unwrap();
        within_five_seconds({
            let (id, args) = (id.clone(), args.clone());
            move || approvals::consume(&id, "notes", "new_note", &args)
        })
        .unwrap();
        let sha = crate::unasked_audit::sha_of(&args);
        let said = Said { companion: false, action: "new_note", claimed: "pi", verified: "an agent", agent: "", args_sha: &sha, grant: &id };
        assert!(receipts::made("notes", note("note-grant-1", "Pump questions"), KEY, &said));
        let all = receipts::since(0);
        let mine = all.iter().find(|r| r.card.as_deref() == Some(id.as_str())).unwrap();
        assert_eq!(mine.agent, "pi:c-1", "the receipt names the agent the approval path verified");
        assert_eq!(mine.object.as_ref().map(|o| o.id.as_str()), Some("note-grant-1"), "the join added the object and kept the agent");
        let rid = id_of("note-grant-1");
        assert_eq!(ids_of(&all, &turn("pi:c-1")), [rid.clone()]);
        assert!(ids_of(&all, &turn("pi:c-2")).is_empty(), "a second agent of the same mind is not this agent");
    }

    /// An act run without asking: the receipt names the verified agent, and the app's later word joins it
    /// without changing that. Two agents of one mind, acting at once, each get their own row.
    #[test]
    fn an_unasked_receipt_names_the_verified_agent_and_two_agents_of_one_mind_stay_apart() {
        let (a1, a2) = (json!({ "title": "unasked-1" }), json!({ "title": "unasked-2" }));
        let (s1, s2) = (crate::unasked_audit::sha_of(&a1), crate::unasked_audit::sha_of(&a2));
        receipts::unasked(&entry("an agent", "pi:u-1", &s1), &a1);
        receipts::unasked(&entry("an agent", "pi:u-2", &s2), &a2);
        for (sha, object) in [(&s1, "note-unasked-1"), (&s2, "note-unasked-2")] {
            let said = Said { companion: false, action: "new_note", claimed: "an agent", verified: "an agent", agent: "", args_sha: sha, grant: "" };
            assert!(receipts::made("notes", note(object, "Same title"), KEY, &said));
        }
        let all = receipts::since(0);
        let (r1, r2) = (id_of("note-unasked-1"), id_of("note-unasked-2"));
        assert_eq!(ids_of(&all, &turn("pi:u-1")), [r1]);
        assert_eq!(ids_of(&all, &turn("pi:u-2")), [r2]);
        assert!(!ids_of(&all, &turn("pi")).contains(&id_of("note-unasked-1")), "the mind's name is not an agent");
    }

    /// A receipt with no verified agent (the person's act is never written; a report whose call carried a token
    /// the app never sees; a name only) is shown in no turn.
    #[test]
    fn a_receipt_with_no_verified_agent_is_in_no_turn() {
        let a = json!({ "title": "unasked-none" });
        let sha = crate::unasked_audit::sha_of(&a);
        receipts::unasked(&entry("pi:c-1", "", &sha), &a);
        let said = Said { companion: false, action: "new_note", claimed: "pi:c-1", verified: "pi:c-1", agent: "", args_sha: &sha, grant: "" };
        assert!(receipts::made("notes", note("note-unasked-none", "Looks like pi:c-1"), KEY, &said));
        let all = receipts::since(0);
        assert_eq!(all.iter().find(|r| r.object.as_ref().is_some_and(|o| o.id == "note-unasked-none")).unwrap().agent, "");
        let rid = id_of("note-unasked-none");
        for who in ["pi:c-1", "pi:c-2", "pi:u-1", "pi:u-2", "pi", "an agent"] {
            assert!(!ids_of(&all, &turn(who)).contains(&rid), "{who}");
        }
    }
}
