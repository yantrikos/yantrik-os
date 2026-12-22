use rusqlite::Connection;

use super::test_support::*;
use super::{count_unseen, remove_unseen, take};

const NS: &str = "mail/";

fn exists(c: &Connection, group: &str) -> bool {
    c.query_row("SELECT COUNT(*) FROM agenda WHERE source_id = ?1", [sid(group)], |r| r.get::<_, i64>(0)).unwrap() > 0
}

/// 1. One row for each column that protects stays; the plain inert row goes; a row protected only by a
/// review flag goes. The count and the removal agree.
#[test]
fn the_predicate_keeps_what_the_person_saw_or_did_and_removes_the_rest() {
    let c = mem();
    let protections = [
        ("surfaced", "surface_count = 1"),
        ("dismissed", "dismiss_count = 1"),
        ("snoozed", "snoozed_until = 1900000000"),
        ("expired snooze", "snoozed_until = 1"),
        ("closed", "is_open = 0, closed_by = 'agenda'"),
        ("held", "source_hold = 5"),
        ("another state", "state = 'ready'"),
        ("another source", "source = 'calendar'"),
    ];
    let mut batch = vec![sig("plain", "plain")];
    let mut flagged = sig("flagged", "flagged");
    flagged.needs_review = true;
    batch.push(flagged);
    for (i, (name, _)) in protections.iter().enumerate() {
        batch.push(sig(&format!("i{i}"), name));
    }
    take(&c, NOW, ON, &batch).unwrap();
    for (name, set) in protections {
        c.execute(&format!("UPDATE agenda SET {set} WHERE source_id = ?1"), [sid(name)]).unwrap();
    }
    // The review flag is not an action of the person's.
    assert!(c.query_row("SELECT COUNT(*) FROM agenda WHERE source_id = ?1 AND next_step = 'person'", [sid("flagged")], |r| r.get::<_, i64>(0)).unwrap() > 0);
    assert_eq!(count_unseen(&c).unwrap(), 2);
    assert_eq!(remove_unseen(&c, NS).unwrap(), 2);
    assert!(!exists(&c, "plain") && !exists(&c, "flagged"));
    for (name, _) in protections {
        assert!(exists(&c, name), "{name} must stay");
        let n: i64 = c.query_row("SELECT COUNT(*) FROM agenda_evidence WHERE source_id = ?1", [sid(name)], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "{name}: its evidence stays");
    }
    assert_eq!(count(&c, "signals_taken"), protections.len() as i64);
    assert_eq!(count_unseen(&c).unwrap(), 0);
}

/// 2. Three eligible entries of two mails each and one kept entry: the kept entry, its evidence and its
/// receipts are whole; the others are gone from all three tables; the count is 3 (per entry, not per mail).
#[test]
fn one_transaction_removes_the_unseen_entries_and_leaves_the_kept_one_whole() {
    let c = mem();
    let mut batch = Vec::new();
    for g in ["a", "b", "c", "keep"] {
        batch.push(sig(&format!("{g}1"), g));
        batch.push(sig(&format!("{g}2"), g));
    }
    take(&c, NOW, ON, &batch).unwrap();
    c.execute("UPDATE agenda SET surface_count = 1 WHERE source_id = ?1", [sid("keep")]).unwrap();
    assert_eq!(count_unseen(&c).unwrap(), 3);
    let kept = snapshot(&c);
    let kept_rows: Vec<Vec<Vec<String>>> = kept
        .iter()
        .map(|t| t.iter().filter(|r| r.iter().any(|v| v.contains("keep") || v.contains(&sid("keep")))).cloned().collect())
        .collect();
    assert_eq!(remove_unseen(&c, NS).unwrap(), 3);
    assert_eq!((count(&c, "agenda"), count(&c, "agenda_evidence"), count(&c, "signals_taken")), (1, 2, 2));
    let after: Vec<Vec<Vec<String>>> = snapshot(&c);
    assert_eq!(after, kept_rows, "what is left is exactly the kept entry's rows, unchanged");
    // Idempotent: nothing more to remove.
    assert_eq!(remove_unseen(&c, NS).unwrap(), 0);
}

/// 3. A receipt with no entry (a kind the ingestion records and makes no entry for) in the mail namespace
/// goes; a receipt of another namespace stays, and so do its entries.
#[test]
fn an_orphan_receipt_of_the_mail_namespace_goes_and_another_namespace_stays() {
    let c = mem();
    let mut other_kind = sig("o1", "g");
    other_kind.kind = "mail.read".into();
    let mut other_ns = sig("x1", "gx");
    other_ns.namespace = "calendar/acct".into();
    other_ns.kind = "calendar.thing".into();
    let mut other_ns2 = sig("x2", "gy");
    other_ns2.namespace = "calendar/acct".into();
    other_ns2.kind = "calendar.other".into();
    take(&c, NOW, ON, &[other_kind, other_ns, other_ns2]).unwrap();
    assert_eq!((count(&c, "signals_taken"), count(&c, "agenda")), (3, 0));
    remove_unseen(&c, NS).unwrap();
    let left: Vec<String> = c.prepare("SELECT identity FROM signals_taken ORDER BY 1").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(left, ["x1", "x2"].map(String::from), "the mail orphan is gone; the other namespace's receipts stay");
}

/// A failure in the middle leaves everything as it was (one transaction).
#[test]
fn a_failed_removal_removes_nothing() {
    let c = mem();
    take(&c, NOW, ON, &[sig("a", "a"), sig("b", "b")]).unwrap();
    c.execute_batch("CREATE TRIGGER boom BEFORE DELETE ON agenda_evidence WHEN OLD.identity = 'b' BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    let before = snapshot(&c);
    assert!(remove_unseen(&c, NS).is_err());
    assert_eq!(snapshot(&c), before);
    c.execute_batch("DROP TRIGGER boom").unwrap();
    assert_eq!(remove_unseen(&c, NS).unwrap(), 2);
}

/// 10. After a removal, a new mail in a thread whose entry was kept adds evidence and does not reopen it;
/// a new mail in a thread whose entry was removed makes a new entry; a kept mail is not taken twice.
#[test]
fn after_a_removal_a_kept_thread_gets_evidence_and_a_removed_one_a_new_entry() {
    let c = mem();
    take(&c, NOW, ON, &[sig("k1", "kept"), sig("r1", "gone")]).unwrap();
    c.execute("UPDATE agenda SET surface_count = 1 WHERE source_id = ?1", [sid("kept")]).unwrap();
    assert_eq!(remove_unseen(&c, NS).unwrap(), 1);
    let kept_before: Vec<Vec<String>> = dump(&c, "agenda").into_iter().filter(|r| r.iter().any(|v| v.contains(&sid("kept")))).collect();
    // The service's old pending ones, offered once more, and two new mails.
    let again = take(&c, NOW + 10.0, ON, &[sig("k1", "kept"), sig("k2", "kept"), sig("r2", "gone")]).unwrap();
    assert_eq!(again, ["k1", "k2", "r2"].map(String::from));
    let kept_after: Vec<Vec<String>> = dump(&c, "agenda").into_iter().filter(|r| r.iter().any(|v| v.contains(&sid("kept")))).collect();
    assert_eq!(kept_after, kept_before, "the kept entry is not reopened or moved");
    assert_eq!(count(&c, "agenda_evidence"), 3, "k1, k2 under the kept entry and r2 under the new one");
    assert!(exists(&c, "gone"), "a new entry for the removed thread");
    let k_evidence: i64 = c.query_row("SELECT COUNT(*) FROM agenda_evidence WHERE source_id = ?1", [sid("kept")], |r| r.get(0)).unwrap();
    assert_eq!(k_evidence, 2);
    assert_eq!(count(&c, "signals_taken"), 3, "k1 was not taken a second time");
}
