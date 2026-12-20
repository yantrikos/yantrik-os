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
            entry_source_id TEXT NOT NULL,   -- the group key of the entry it went under
            taken_at        REAL NOT NULL,
            PRIMARY KEY (namespace, identity)
        );
        CREATE TABLE IF NOT EXISTS agenda_evidence (
            source          TEXT NOT NULL,
            source_id       TEXT NOT NULL,
            namespace       TEXT NOT NULL,
            identity        TEXT NOT NULL,
            PRIMARY KEY (namespace, identity)
        );
        CREATE INDEX IF NOT EXISTS idx_agenda_evidence_entry ON agenda_evidence(source, source_id);",
    )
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
    if switches.private || !switches.enabled || signals.is_empty() {
        return Ok(Vec::new());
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
    migrate(conn)?;
    let tx = conn.unchecked_transaction()?;
    let mut done = Vec::with_capacity(signals.len());
    for s in signals {
        let labels = serde_json::to_string(&s.labels).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let new = tx
            .prepare_cached(
                "INSERT INTO signals_taken (namespace, identity, kind, at, labels, entry_source_id, taken_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(namespace, identity) DO NOTHING",
            )?
            .execute(params![s.namespace, s.identity, s.kind, s.at, labels, s.group_key, now])?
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
        // A kind this ingestion has no entry for is taken (so its adapter can let it go) and goes nowhere.
        if new && s.kind == mail::KIND_NEW {
            if store::find(&tx, mail::SOURCE, &s.group_key)?.is_none() {
                store::upsert(&tx, &mail::entry(s), now)?;
                if s.needs_review {
                    store::set_reason(&tx, mail::SOURCE, &s.group_key, mail::REVIEW_REASON)?;
                }
            }
            tx.prepare_cached("INSERT INTO agenda_evidence (source, source_id, namespace, identity) VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![mail::SOURCE, s.group_key, s.namespace, s.identity])?;
        }
        if !done.contains(&s.identity) {
            done.push(s.identity.clone());
        }
    }
    tx.commit()?;
    tracing::debug!(taken = done.len(), "ingestion took a batch");
    Ok(done)
}
