//! What an adapter's entries the person never saw and never acted on are, and how they go (#1863).
//!
//! One predicate ([`UNSEEN`]) is used by the count and by the removal, so the number a person is
//! shown is the number removed. It errs on the side of keeping: a row that is ambiguous stays. An
//! expired snooze still counts as acted on; `person_state`, `next_step = 'person'` and a review flag
//! are not actions of the person's and do not protect a row.
//!
//! The removal is one transaction on the caller's connection: for each eligible entry its receipts
//! (`signals_taken`, matched by the evidence's exact `(namespace, identity)` pairs), its evidence,
//! then the entry; and finally the receipts of one adapter's namespace that no evidence points at
//! (a kind the ingestion records and makes no entry for). Nothing here knows what a mail sense is:
//! the caller names the namespace. Nothing is logged.

use rusqlite::{params, Connection, Transaction, TransactionBehavior};

use super::mail;
use super::take::migrate;

/// The entries the person was never shown and never acted on: not judged yet, or judged worth telling
/// and not told. Used verbatim by [`count_unseen`] and [`remove_unseen`].
pub const UNSEEN: &str = "source = 'mail' AND kind = 'mail' AND state IN ('waiting_model', 'waiting_person') AND is_open = 1 AND closed_by IS NULL \
     AND surface_count = 0 AND dismiss_count = 0 AND snoozed_until = 0 AND source_hold = 0";

/// What the judge let go in silence (`judge::apply`): closed by the agenda itself, never shown. Not
/// counted, since it was never a note to the person, and removed with the rest.
const LET_GO: &str = "source = 'mail' AND kind = 'mail' AND state = 'dropped' AND closed_by = 'agenda' \
     AND surface_count = 0 AND dismiss_count = 0 AND snoozed_until = 0 AND source_hold = 0";

/// How many entries (one per group, not per mail) [`UNSEEN`] matches now.
///
/// A read only: it makes no table (Err when the agenda is not there) and writes nothing.
pub fn count_unseen(conn: &Connection) -> rusqlite::Result<usize> {
    conn.query_row(&format!("SELECT COUNT(*) FROM agenda WHERE {UNSEEN}"), [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
}

/// Remove every entry [`UNSEEN`] matches, with its evidence and receipts, and the orphan receipts of
/// the namespaces that start with `namespace_prefix`, in ONE transaction. Eligibility is checked again
/// inside the write transaction (it is taken with `IMMEDIATE`, so no writer is between the read and the
/// delete); the number returned is the number of entries the transaction removed. On any error nothing
/// is removed.
pub fn remove_unseen(conn: &Connection, namespace_prefix: &str) -> rusqlite::Result<usize> {
    migrate(conn)?;
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let mut entries: Vec<(i64, String, &str)> = Vec::new();
    for which in [UNSEEN, LET_GO] {
        let mut st = tx.prepare(&format!("SELECT id, source_id FROM agenda WHERE {which}"))?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, which)))?;
        entries.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    let mut removed = 0;
    for (id, source_id, which) in entries {
        // The predicate again, on the row itself: only an entry this delete took is counted.
        let gone = tx.execute(&format!("DELETE FROM agenda WHERE id = ?1 AND {which}"), params![id])?;
        if gone == 0 {
            continue;
        }
        tx.execute(
            "DELETE FROM signals_taken WHERE (namespace, identity) IN \
             (SELECT namespace, identity FROM agenda_evidence WHERE source = ?1 AND source_id = ?2)",
            params![mail::SOURCE, source_id],
        )?;
        tx.execute("DELETE FROM agenda_evidence WHERE source = ?1 AND source_id = ?2", params![mail::SOURCE, source_id])?;
        removed += usize::from(which == UNSEEN);
    }
    tx.execute(
        "DELETE FROM signals_taken WHERE substr(namespace, 1, length(?1)) = ?1 AND NOT EXISTS \
         (SELECT 1 FROM agenda_evidence e WHERE e.namespace = signals_taken.namespace AND e.identity = signals_taken.identity)",
        params![namespace_prefix],
    )?;
    tx.commit()?;
    Ok(removed)
}
