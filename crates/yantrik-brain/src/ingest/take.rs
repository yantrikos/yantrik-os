//! `take`: the one door to the agenda. A batch is one transaction.

use rusqlite::{params, Connection};

use crate::agenda::store;
use crate::agenda::tick::Switches;

use super::mail;
use super::signal::Signal;

/// Idempotent. Makes the agenda's table (the ingestion writes into it), the identities taken and
/// the evidence under each entry.
pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    store::migrate(conn)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS signals_taken (
            namespace       TEXT NOT NULL,
            identity        TEXT NOT NULL,
            kind            TEXT NOT NULL,
            at              INTEGER NOT NULL,
            labels          TEXT NOT NULL,   -- JSON of Labels: never outside text
            entry_source_id TEXT NOT NULL,   -- the `source_id` of the entry it went under
            taken_at        REAL NOT NULL,
            needs_review    INTEGER NOT NULL DEFAULT 0,  -- kept here: a kind with no entry has no evidence row
            PRIMARY KEY (namespace, identity)
        );
        CREATE TABLE IF NOT EXISTS agenda_evidence (
            source          TEXT NOT NULL,
            source_id       TEXT NOT NULL,
            namespace       TEXT NOT NULL,
            identity        TEXT NOT NULL,
            needs_review    INTEGER NOT NULL DEFAULT 0,
            judged          TEXT,                        -- 'notice' or 'nothing' once `judge` has said
            stood           TEXT NOT NULL DEFAULT '0/0.0/0', -- what the person had done with the thread when it came (`judge::stands`)
            PRIMARY KEY (namespace, identity)
        );
        CREATE INDEX IF NOT EXISTS idx_agenda_evidence_entry ON agenda_evidence(source, source_id);",
    )?;
    // Tables made before the bit existed.
    for table in ["signals_taken", "agenda_evidence"] {
        let has: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = 'needs_review'",
            [table],
            |r| r.get::<_, i64>(0).map(|n| n > 0),
        )?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN needs_review INTEGER NOT NULL DEFAULT 0;"))?;
        }
    }
    let judged: i64 =
        conn.query_row("SELECT COUNT(*) FROM pragma_table_info('agenda_evidence') WHERE name = 'judged'", [], |r| r.get(0))?;
    if judged == 0 {
        // An older mail waits only if its thread is untouched, which is what the default says.
        conn.execute_batch(
            "ALTER TABLE agenda_evidence ADD COLUMN judged TEXT;
             ALTER TABLE agenda_evidence ADD COLUMN stood TEXT NOT NULL DEFAULT '0/0.0/0';",
        )?;
    }
    Ok(())
}

/// Takes a batch: for each signal, in ONE transaction, insert its identity (ignored if present)
/// and, if it was new, put it under its agenda entry. Returns the identities that are now on disk,
/// new and already-present alike, in the order offered: the caller may acknowledge exactly these.
///
/// On any error nothing is written and nothing is returned. Under Private mode or with the Brain
/// switch off it writes nothing and returns nothing, so the adapter keeps its signals.
///
/// A signal offered twice changes nothing. The first signal of a group makes the entry; a later
/// one in the group is only added as evidence, so it never reopens, moves or recounts an entry
/// and never changes what an earlier one was allowed.
pub fn take(conn: &Connection, now: f64, switches: Switches, signals: &[Signal]) -> rusqlite::Result<Vec<String>> {
    Ok(take_gated(conn, now, switches, signals, &Always)?.unwrap_or_default())
}

/// Who may say "not now" at the moment of the commit. The batch is written in one transaction; the commit is
/// handed to the gate, which runs it (or does not) under whatever lock the caller keeps against its own reset,
/// so a reset and a commit have one order. The ingestion knows nothing of what a reset is.
pub trait CommitGate {
    /// Run `commit` if the caller still wants the batch written: `Ok(true)` it ran and the batch is on disk,
    /// `Ok(false)` it did not and the batch is rolled back, `Err` the commit itself failed.
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool>;
}

/// The gate that always lets the commit run.
pub struct Always;

impl CommitGate for Always {
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool> {
        commit().map(|()| true)
    }
}

/// [`take`] with a gate on the commit. `Ok(None)`: the gate refused, nothing was written.
pub fn take_gated(conn: &Connection, now: f64, switches: Switches, signals: &[Signal], gate: &dyn CommitGate) -> rusqlite::Result<Option<Vec<String>>> {
    if switches.private || !switches.enabled || signals.is_empty() {
        return Ok(Some(Vec::new()));
    }
    // A NaN binds as NULL and an ignored write looks like "already taken": refuse it up front.
    if !now.is_finite() {
        return Err(rusqlite::Error::ToSqlConversionFailure("the time of taking is not a finite number".into()));
    }
    // An identity is unique within one adapter, across its accounts: `ack` names it bare.
    debug_assert!(
        signals.iter().all(|a| signals.iter().all(|b| a.identity != b.identity || a.namespace == b.namespace)),
        "one identity under two namespaces in one batch"
    );
    if signals.iter().any(|s| !s.labels.untrusted()) {
        return Err(rusqlite::Error::ToSqlConversionFailure("a signal from an outside system must be labelled untrusted".into()));
    }
    migrate(conn)?;
    let tx = conn.unchecked_transaction()?;
    let mut done = Vec::with_capacity(signals.len());
    for s in signals {
        // The entry is the adapter's own: its key is taken together with its namespace.
        let entry_id = mail::source_id(&s.namespace, &s.group_key);
        let labels = serde_json::to_string(&s.labels).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let new = tx
            .prepare_cached(
                "INSERT INTO signals_taken (namespace, identity, kind, at, labels, entry_source_id, taken_at, needs_review) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(namespace, identity) DO NOTHING",
            )?
            .execute(params![s.namespace, s.identity, s.kind, s.at, labels, entry_id, now, s.needs_review])?
            > 0;
        if !new {
            // Zero rows written is "already taken" only if the row is there for this transaction to see.
            let seen: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM signals_taken WHERE namespace = ?1 AND identity = ?2)",
                params![s.namespace, s.identity],
                |r| r.get(0),
            )?;
            if !seen {
                return Err(rusqlite::Error::StatementChangedRows(0));
            }
        }
        // A kind this ingestion has no entry for is recorded under its true kind (so a later build
        // can still make an entry from it, and its review bit survives), is taken so its adapter
        // can let it go, and goes nowhere in the agenda.
        if new && s.kind == mail::KIND_NEW {
            if store::find(&tx, mail::SOURCE, &entry_id)?.is_none() {
                store::upsert(&tx, &mail::entry(s), now)?;
                // A write that did nothing (a skipped insert) must not pass as made.
                if store::find(&tx, mail::SOURCE, &entry_id)?.is_none() {
                    return Err(rusqlite::Error::StatementChangedRows(0));
                }
            }
            // A flagged mail marks an entry the person has not yet acted on, whichever mail came
            // first; one they dismissed, snoozed or closed is left as it was.
            if s.needs_review {
                store::flag_for_person(&tx, mail::SOURCE, &entry_id, mail::REVIEW_REASON)?;
                // The flag is a write like the others: one that did nothing where it should have
                // must not pass as made. An entry already flagged, or one the person acted on, holds.
                if !store::flag_holds(&tx, mail::SOURCE, &entry_id, mail::REVIEW_REASON)? {
                    return Err(rusqlite::Error::StatementChangedRows(0));
                }
            }
            let wrote = tx
                .prepare_cached(&format!(
                    "INSERT INTO agenda_evidence (source, source_id, namespace, identity, needs_review, stood) \
                     SELECT a.source, a.source_id, ?3, ?4, ?5, {} FROM agenda a WHERE a.source = ?1 AND a.source_id = ?2",
                    crate::judge::stands("a")
                ))?
                .execute(params![mail::SOURCE, entry_id, s.namespace, s.identity, s.needs_review])?;
            if wrote != 1 {
                return Err(rusqlite::Error::StatementChangedRows(wrote));
            }
        }
        if !done.contains(&s.identity) {
            done.push(s.identity.clone());
        }
    }
    let mut tx = Some(tx);
    // Refused: `tx` is dropped with its work, which rolls it back.
    let wrote = gate.commit(&mut || tx.take().map_or(Ok(()), |t| t.commit()))?;
    if !wrote {
        return Ok(None);
    }
    tracing::debug!(taken = done.len(), "ingestion took a batch");
    Ok(Some(done))
}
