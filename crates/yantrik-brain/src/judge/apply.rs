//! An outcome written to the agenda, in one transaction. An entry that changed meanwhile is left alone.

use rusqlite::{params, Connection, Transaction, TransactionBehavior};

use super::decide::Outcome;
use crate::agenda::store;
use crate::ingest::mail::SOURCE;

/// A mail entry that waits to be judged, and the messages it stood on when it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub id: i64,
    /// `(namespace, identity)` of each message, in order. An outcome counts only while these are all.
    pub evidence: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// The person acted on it, or another mail joined it: it is judged again with what it holds now.
    Changed,
}

/// Still the judge's to decide.
const OPEN_FOR_JUDGE: &str =
    "source = 'mail' AND kind = 'mail' AND state = 'waiting_model' AND is_open = 1 AND closed_by IS NULL";

/// The entries waiting for the judge, oldest first, at most `limit`.
pub fn waiting(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<Waiting>> {
    let sql = format!("SELECT id, source_id FROM agenda WHERE {OPEN_FOR_JUDGE} ORDER BY created_at, id LIMIT ?1");
    let mut st = conn.prepare(&sql)?;
    let rows: Vec<(i64, String)> =
        st.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    rows.into_iter().map(|(id, source_id)| Ok(Waiting { id, evidence: evidence(conn, &source_id)? })).collect()
}

fn evidence(conn: &Connection, source_id: &str) -> rusqlite::Result<Vec<(String, String)>> {
    conn.prepare(
        "SELECT namespace, identity FROM agenda_evidence WHERE source = ?1 AND source_id = ?2 ORDER BY namespace, identity",
    )?
    .query_map(params![SOURCE, source_id], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

pub fn apply(conn: &Connection, was: &Waiting, outcome: &Outcome, now: f64) -> rusqlite::Result<Applied> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let found: Option<String> = {
        let mut st = tx.prepare(&format!("SELECT source_id FROM agenda WHERE id = ?1 AND {OPEN_FOR_JUDGE}"))?;
        let mut rows = st.query([was.id])?;
        rows.next()?.map(|r| r.get(0)).transpose()?
    };
    let Some(source_id) = found else { return Ok(Applied::Changed) };
    if evidence(&tx, &source_id)? != was.evidence {
        return Ok(Applied::Changed);
    }
    match outcome {
        Outcome::Nothing(reason) => {
            store::set_reason(&tx, SOURCE, &source_id, reason)?;
            store::dropped(&tx, was.id, now)?;
        }
        Outcome::Notice(n) => {
            // Never public: the sentence is about the person's mail.
            tx.execute(
                "UPDATE agenda SET title = ?2, title_public = 0, next_step = 'person' WHERE id = ?1",
                params![was.id, n.title],
            )?;
            store::set_reason(&tx, SOURCE, &source_id, n.why)?;
            store::waiting_person(&tx, was.id, now)?;
        }
    }
    tx.commit()?;
    Ok(Applied::Done)
}
