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
        let key = if table == "signals_taken" { "c".to_string() } else { sid("g3") };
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
        let id = store::find(&c, "mail", &sid("g")).unwrap().unwrap().id;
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
        let e = store::find(&c, "mail", &sid("g")).unwrap().unwrap();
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
    let get = |k| store::find(&c, "mail", &sid(k)).unwrap().unwrap();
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

fn flagged(identity: &str, group: &str) -> super::Signal {
    let mut s = sig(identity, group);
    s.needs_review = true;
    s
}

const REASON: &str = "the mailbox was renumbered; check this one by hand";

/// Review 6: the flag lands whichever mail of the thread carries it.
#[test]
fn a_flagged_mail_marks_its_entry_whichever_order_they_came_in() {
    for order in [[("a", false), ("b", true)], [("b", true), ("a", false)]] {
        let order: [(&str, bool); 2] = order;
        let c = mem();
        for (id, flag) in order {
            let s = if flag { flagged(id, "g") } else { sig(id, "g") };
            take(&c, NOW, ON, &[s]).unwrap();
        }
        let e = store::find(&c, "mail", &sid("g")).unwrap().unwrap();
        assert_eq!((e.next_step, e.state), (NextStep::Person, State::WaitingModel), "{order:?}");
        assert_eq!(store::reason_of(&c, e.id).as_deref(), Some(REASON));
        assert_eq!(e.surface_count + e.dismiss_count, 0);
        let bits: Vec<i64> = c.prepare("SELECT needs_review FROM agenda_evidence ORDER BY identity").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(bits, [0, 1]);
    }
}

/// Review 6: a flagged joiner after a dismissal or a drop changes nothing but records its bit.
#[test]
fn a_flagged_joiner_leaves_a_dismissed_entry_alone_and_records_its_bit() {
    for close in [false, true] {
        let c = mem();
        take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
        let id = store::find(&c, "mail", &sid("g")).unwrap().unwrap().id;
        if close { store::dropped(&c, id, NOW + 1.0).unwrap(); } else { store::dismiss(&c, id, 3600.0, NOW + 1.0).unwrap(); }
        let before = dump(&c, "agenda");
        take(&c, NOW + 9.0, ON, &[flagged("b", "g")]).unwrap();
        assert_eq!(dump(&c, "agenda"), before, "close={close}");
        let bit: i64 = c.query_row("SELECT needs_review FROM agenda_evidence WHERE identity = 'b'", [], |r| r.get(0)).unwrap();
        assert_eq!(bit, 1);
    }
}

/// Review 6 and 7: a kind with no entry keeps its kind and its review bit, across a reopen.
#[test]
fn an_unknown_kind_keeps_its_kind_and_its_review_bit_across_a_reopen() {
    let path = std::env::temp_dir().join(format!("ingest-reopen-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        let mut s = flagged("a", "g");
        s.kind = "mail.other".into();
        assert_eq!(take(&c, NOW, ON, &[s]).unwrap(), ids(&["a"]));
    }
    let c = rusqlite::Connection::open(&path).unwrap();
    let (kind, bit): (String, i64) = c.query_row("SELECT kind, needs_review FROM signals_taken", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((kind.as_str(), bit), ("mail.other", 1));
    assert_eq!((count(&c, "agenda"), count(&c, "agenda_evidence")), (0, 0));
    drop(c);
    let _ = std::fs::remove_file(&path);
}

/// Review 8: equal group keys under two namespaces are two entries.
#[test]
fn equal_group_keys_in_two_namespaces_are_two_entries() {
    let c = mem();
    let mut other = sig("b", "g");
    other.namespace = "mail/other".into();
    take(&c, NOW, ON, &[sig("a", "g"), other]).unwrap();
    assert_eq!((count(&c, "agenda"), count(&c, "agenda_evidence")), (2, 2));
}

/// Round 3: the flag marks an entry in any working state; a snoozed, done or dropped one is left alone.
#[test]
fn a_flagged_joiner_marks_every_working_state_and_leaves_the_person_s_states_alone() {
    type Move = fn(&rusqlite::Connection, i64) -> rusqlite::Result<bool>;
    let moves: [(&str, Move, bool); 7] = [
        ("waiting_model", |_, _| Ok(true), true),
        ("open", |c, i| store::open(c, i, NOW + 1.0), true),
        ("prepared", |c, i| store::prepared(c, i, NOW + 1.0), true),
        ("waiting_person", |c, i| store::waiting_person(c, i, NOW + 1.0), true),
        ("snoozed", |c, i| store::snooze(c, i, NOW + 99_999.0, NOW + 1.0), false),
        ("done", |c, i| store::done(c, i, NOW + 1.0), false),
        ("dropped", |c, i| store::dropped(c, i, NOW + 1.0), false),
    ];
    for (name, mv, marked) in moves {
        let c = mem();
        take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
        let id = store::find(&c, "mail", &sid("g")).unwrap().unwrap().id;
        mv(&c, id).unwrap();
        let before = store::find(&c, "mail", &sid("g")).unwrap().unwrap();
        let rows = dump(&c, "agenda");
        take(&c, NOW + 9.0, ON, &[flagged("b", "g")]).unwrap();
        let after = store::find(&c, "mail", &sid("g")).unwrap().unwrap();
        assert_eq!((after.state, after.surface_count, after.dismiss_count, after.last_moved_at, after.updated_at),
                   (before.state, before.surface_count, before.dismiss_count, before.last_moved_at, before.updated_at), "{name}");
        if marked {
            assert_eq!(after.next_step, NextStep::Person, "{name}");
            assert_eq!(store::reason_of(&c, id).as_deref(), Some(REASON), "{name}");
        } else {
            assert_eq!(dump(&c, "agenda"), rows, "{name} is left exactly as it was");
        }
        let bit: i64 = c.query_row("SELECT needs_review FROM agenda_evidence WHERE identity = 'b'", [], |r| r.get(0)).unwrap();
        assert_eq!(bit, 1, "{name}");
    }
}

/// Round 3, Codex: a review flag that could not be written fails the whole batch, and the same
/// signals are taken once the fault is gone. A flagged first mail, and a flagged joiner on an
/// open plain mail.
#[test]
fn a_review_flag_that_is_not_written_fails_the_whole_batch() {
    for joiner in [false, true] {
        let c = mem();
        if joiner {
            take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
            let id = store::find(&c, "mail", &sid("g")).unwrap().unwrap().id;
            store::open(&c, id, NOW + 1.0).unwrap();
        }
        c.execute_batch("CREATE TRIGGER skip BEFORE UPDATE OF next_step, reason ON agenda BEGIN SELECT RAISE(IGNORE); END;")
            .unwrap();
        let before = snapshot(&c);
        let batch = [flagged("b", "g"), sig("c", "h")];
        assert!(take(&c, NOW + 9.0, ON, &batch).is_err(), "joiner={joiner}");
        assert_eq!(snapshot(&c), before, "joiner={joiner}: nothing is written, so nothing may be acknowledged");
        c.execute_batch("DROP TRIGGER skip;").unwrap();
        assert_eq!(take(&c, NOW + 9.0, ON, &batch).unwrap(), ids(&["b", "c"]), "joiner={joiner}");
        let e = store::find(&c, "mail", &sid("g")).unwrap().unwrap();
        assert_eq!(e.next_step, NextStep::Person, "joiner={joiner}");
        assert_eq!(store::reason_of(&c, e.id).as_deref(), Some(REASON), "joiner={joiner}");
    }
}

/// Round 3, Codex: a flag with nothing to change is not a failure. The entry is already flagged,
/// or it is one the person has acted on.
#[test]
fn a_review_flag_with_nothing_to_change_is_taken() {
    let c = mem();
    take(&c, NOW, ON, &[flagged("a", "g")]).unwrap();
    let rows = dump(&c, "agenda");
    assert_eq!(take(&c, NOW + 9.0, ON, &[flagged("b", "g")]).unwrap(), ids(&["b"]));
    assert_eq!(dump(&c, "agenda"), rows, "already flagged: the entry is not touched");

    let c = mem();
    take(&c, NOW, ON, &[sig("a", "g")]).unwrap();
    let id = store::find(&c, "mail", &sid("g")).unwrap().unwrap().id;
    store::dismiss(&c, id, 3600.0, NOW + 1.0).unwrap();
    let rows = dump(&c, "agenda");
    assert_eq!(take(&c, NOW + 9.0, ON, &[flagged("b", "g")]).unwrap(), ids(&["b"]));
    assert_eq!(dump(&c, "agenda"), rows, "dismissed: the entry is not touched");
}
