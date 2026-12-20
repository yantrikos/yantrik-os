use crate::agenda::store;
use crate::agenda::tick::Switches;
use crate::agenda::{Kind, NextStep, State};

use super::test_support::*;
use super::{take, Sender};

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// 1. A failure at any one write leaves all three tables as they were and returns nothing.
#[test]
fn a_batch_commits_as_one_and_a_failure_at_each_write_leaves_nothing() {
    for table in TABLES {
        let c = mem();
        take(&c, NOW, ON, &[sig("old", "g0")]).unwrap();
        let before = snapshot(&c);
        // The third signal's write to this table fails; the two before it have already been made.
        let on = if table == "signals_taken" { "identity" } else { "source_id" };
        let key = if table == "signals_taken" { "c" } else { "g3" };
        c.execute_batch(&format!(
            "CREATE TRIGGER boom BEFORE INSERT ON {table} WHEN NEW.{on} = '{key}' \
             BEGIN SELECT RAISE(ABORT, 'injected'); END;"
        ))
        .unwrap();
        let r = take(&c, NOW + 1.0, ON, &[sig("a", "g1"), sig("b", "g2"), sig("c", "g3")]);
        assert!(r.is_err(), "{table}");
        assert_eq!(snapshot(&c), before, "{table}");
        // With the fault gone the same batch lands whole.
        c.execute_batch("DROP TRIGGER boom").unwrap();
        let ok = take(&c, NOW + 2.0, ON, &[sig("a", "g1"), sig("b", "g2"), sig("c", "g3")]).unwrap();
        assert_eq!(ok, ids(&["a", "b", "c"]));
        assert_eq!(count(&c, "signals_taken"), 4);
    }
}

/// 3. Offered again: returned (so it is acknowledged) and nothing changes.
#[test]
fn a_signal_offered_twice_is_returned_and_changes_nothing() {
    let c = mem();
    let batch = [sig("a", "g1"), sig("b", "g1"), sig("c", "g2")];
    assert_eq!(take(&c, NOW, ON, &batch).unwrap(), ids(&["a", "b", "c"]));
    let before = snapshot(&c);
    assert_eq!(take(&c, NOW + 500.0, ON, &batch).unwrap(), ids(&["a", "b", "c"]));
    assert_eq!(snapshot(&c), before);
}

/// 4. What the person dismissed stays dismissed, for a repeat and for a new mail in its group.
#[test]
fn a_dismissed_entry_stays_dismissed() {
    for close in [false, true] {
        let c = mem();
        take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
        let id = store::find(&c, "mail", "g").unwrap().unwrap().id;
        if close {
            store::dropped(&c, id, NOW + 1.0).unwrap();
        } else {
            store::dismiss(&c, id, 86_400.0, NOW + 1.0).unwrap();
        }
        let entry = || dump(&c, "agenda");
        let before = entry();
        take(&c, NOW + 100.0, ON, &[sig("a", "g")]).unwrap();
        assert_eq!(entry(), before, "a repeat, close={close}");
        take(&c, NOW + 200.0, ON, &[sig("b", "g")]).unwrap();
        assert_eq!(entry(), before, "a new mail in the group, close={close}");
        assert_eq!(count(&c, "agenda_evidence"), 2);
        let e = store::find(&c, "mail", "g").unwrap().unwrap();
        assert_eq!(e.dismiss_count, u32::from(!close));
        assert_eq!(e.state == State::Dropped, close);
    }
}

/// 5. One group key, one entry with two evidence rows; two accounts never share one.
#[test]
fn a_group_is_one_entry_with_each_mail_as_evidence() {
    let c = mem();
    take(&c, NOW, ON, &[sig("a", "g"), sig("b", "g")]).unwrap();
    assert_eq!(count(&c, "agenda"), 1);
    assert_eq!(count(&c, "agenda_evidence"), 2);
    // The same thread text under two accounts is two group keys, so two entries.
    let mut other = sig("c", "g-other-account");
    other.namespace = "mail/acct2".into();
    take(&c, NOW, ON, &[other]).unwrap();
    assert_eq!(count(&c, "agenda"), 2);
    // The same identity in two namespaces is two different signals.
    let mut twin = sig("a", "g");
    twin.namespace = "mail/acct2".into();
    assert_eq!(take(&c, NOW, ON, &[twin]).unwrap(), ids(&["a"]));
    assert_eq!(count(&c, "signals_taken"), 4);
}

/// 6. Private mode or the Brain switch off: nothing written, nothing returned.
#[test]
fn private_mode_and_the_brain_switch_write_and_return_nothing() {
    for sw in [Switches { private: true, enabled: true }, Switches { private: false, enabled: false }] {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        assert!(take(&c, NOW, sw, &[sig("a", "g")]).unwrap().is_empty());
        let tables: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0)).unwrap();
        assert_eq!(tables, 0, "not even a table was made");
        let c = mem();
        assert!(take(&c, NOW, sw, &[sig("a", "g")]).unwrap().is_empty());
        assert_eq!(snapshot(&c), snapshot(&mem()));
    }
}

/// 2 (the brain's half). A first entry is waiting for a model; a mailbox renumbering sends the
/// first of its group to the person, with the reason in words (10).
#[test]
fn the_entry_waits_for_a_model_and_a_review_waits_for_the_person() {
    let c = mem();
    let mut review = sig("r", "g-review");
    review.needs_review = true;
    review.labels = labels(Sender::Known);
    let mut own = sig("o", "g-own");
    own.labels = labels(Sender::Own);
    take(&c, NOW, ON, &[sig("a", "g-plain"), review, own]).unwrap();
    let get = |k| store::find(&c, "mail", k).unwrap().unwrap();
    let plain = get("g-plain");
    assert_eq!((plain.kind, plain.state, plain.next_step), (Kind::Mail, State::WaitingModel, NextStep::Model));
    assert!(!plain.title_public);
    assert_eq!(plain.title, "Mail from a new sender");
    assert_eq!(store::reason_of(&c, plain.id), None);
    let r = get("g-review");
    assert_eq!((r.state, r.next_step), (State::WaitingModel, NextStep::Person));
    assert_eq!(r.title, "Mail from someone you write to");
    assert_eq!(store::reason_of(&c, r.id).as_deref(), Some("the mailbox was renumbered; check this one by hand"));
    assert_eq!(get("g-own").title, "Mail from your own address");
}

/// Nothing is stored that the labels do not say: the row's labels are the labels.
#[test]
fn the_stored_labels_are_the_signals_labels() {
    let c = mem();
    take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
    let (labels, kind): (String, String) = c.query_row("SELECT labels, kind FROM signals_taken", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    let v: serde_json::Value = serde_json::from_str(&labels).unwrap();
    assert_eq!(v["untrusted"], true);
    assert_eq!(v["source"], "mail");
    assert_eq!(v["sender"], "stranger");
    assert_eq!(kind, "mail.new");
}

/// A kind with no entry here is taken and goes nowhere, so its adapter is not stuck with it.
#[test]
fn a_kind_with_no_entry_is_taken_and_makes_none() {
    let c = mem();
    let mut s = sig("a", "g");
    s.kind = "calendar.new".into();
    assert_eq!(take(&c, NOW, ON, &[s]).unwrap(), ids(&["a"]));
    assert_eq!((count(&c, "signals_taken"), count(&c, "agenda"), count(&c, "agenda_evidence")), (1, 0, 0));
}
