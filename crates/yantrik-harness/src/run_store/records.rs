//! Durable records for accepted work (R2a step 1, #1826): tasks, turns, edges and attempts, the
//! run-id allocator, and the two calls that use them: [`RunStore::accept`] and
//! [`RunStore::claim_first`].
//!
//! Nothing here stores a prompt, a file path or a credential. `goal_ref` and `input_ref` are opaque
//! references the owner of the text resolves; they are kept exactly as given and never put in an
//! event. The host queues committed turns.
//!
//! - A run is *accepted* once its rows are committed: the run (`accepted`), its task, its turn, its
//!   edge to the parent and one `accepted` event, all in one transaction, or none of them.
//! - `accepted → running` happens only in [`RunStore::claim_first`], which also opens attempt 1.
//! - Run ids come from one high-water mark in `meta`, moved in the transaction that uses the id.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::json;

use super::{append_in, now_ms, state_in, RunError, RunInfo, RunState, RunStore, PAGE_MAX, RUN_ROW};

/// The schema version this build writes. An older file is upgraded; a newer one is refused.
pub const SCHEMA_VERSION: i64 = 2;
/// The most an `input_ref` or `goal_ref` may hold, in bytes.
pub const REF_MAX: usize = 1024;
/// The owner of an accepted run: the empty string, which no session can be (`claim_first`
/// refuses an empty session).
pub const UNCLAIMED_OWNER: &str = "";

const RECORDS_DDL: &str = "
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS tasks (
    task_id         INTEGER PRIMARY KEY,
    goal_ref        TEXT NOT NULL,
    started_by_kind TEXT NOT NULL,
    started_by_ref  TEXT NOT NULL,
    root_agent      TEXT NOT NULL,
    state           TEXT NOT NULL,
    labels          TEXT NOT NULL,
    mode            TEXT NOT NULL,
    deadline        INTEGER,
    budget          INTEGER,
    model_pick      TEXT,
    created_at      INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS turns (
    run_id           INTEGER PRIMARY KEY REFERENCES runs(run_id),
    task_id          INTEGER NOT NULL REFERENCES tasks(task_id),
    submission_scope TEXT NOT NULL,
    submission_key   TEXT NOT NULL,
    input_ref        TEXT NOT NULL,
    role             TEXT NOT NULL,
    role_version     TEXT NOT NULL,
    reach            TEXT NOT NULL,
    labels           TEXT NOT NULL,
    retries_left     INTEGER NOT NULL,
    request          TEXT NOT NULL,
    UNIQUE (submission_scope, submission_key)
);
CREATE UNIQUE INDEX IF NOT EXISTS turns_task_run ON turns(task_id, run_id);
CREATE TABLE IF NOT EXISTS edges (
    child_run_id  INTEGER PRIMARY KEY,
    parent_run_id INTEGER NOT NULL,
    task_id       INTEGER NOT NULL,
    kind          TEXT NOT NULL,
    CHECK (child_run_id <> parent_run_id),
    FOREIGN KEY (task_id, child_run_id)  REFERENCES turns(task_id, run_id),
    FOREIGN KEY (task_id, parent_run_id) REFERENCES turns(task_id, run_id)
);
CREATE TABLE IF NOT EXISTS attempts (
    run_id     INTEGER NOT NULL REFERENCES turns(run_id),
    attempt_no INTEGER NOT NULL,
    session    TEXT NOT NULL,
    wire_id    TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER,
    end_reason TEXT,
    PRIMARY KEY (run_id, attempt_no)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS attempts_one_live_per_run ON attempts(run_id) WHERE ended_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS attempts_one_live_wire ON attempts(session, wire_id) WHERE ended_at IS NULL;
";

// A fault for tests: the n-th call to [`fault`] on this thread fails, as a failed write would.
#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_AFTER_ACCEPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static FAIL_NTH: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    pub(crate) static FAULT_POINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn fault(_point: &'static str) -> Result<(), RunError> {
    FAULT_POINTS.with(|p| p.set(p.get() + 1));
    let hit = FAIL_NTH.with(|n| match n.get() {
        Some(1) => {
            n.set(None);
            true
        }
        Some(k) => {
            n.set(Some(k - 1));
            false
        }
        None => false,
    });
    if hit {
        Err(RunError::Storage("injected fault".into()))
    } else {
        Ok(())
    }
}

#[cfg(not(test))]
#[inline(always)]
fn fault(_point: &'static str) -> Result<(), RunError> {
    Ok(())
}

/// Create the new tables and seed the version and the allocator, inside the caller's transaction.
/// Idempotent. A file written by a newer build is refused.
pub(super) fn check_version(tx: &Transaction<'_>) -> Result<(), super::OpenError> {
    let has_meta = tx.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta'")?.exists([])?;
    if has_meta {
        let version: Option<i64> =
            tx.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).optional()?;
        if version.is_some_and(|v| v > SCHEMA_VERSION) {
            let why = format!("runs.db is schema {}, newer than this build", version.unwrap_or(0));
            return Err(super::OpenError::Newer(RunError::Storage(why)));
        }
    }
    Ok(())
}

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<(), super::OpenError> {
    tx.execute_batch(RECORDS_DDL)?;
    fault("migrate-tables").map_err(super::OpenError::Unavailable)?;
    tx.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('run_id_high', (SELECT COALESCE(MAX(run_id), 0) FROM runs))",
        [],
    )?;
    fault("migrate-meta").map_err(super::OpenError::Unavailable)?;
    tx.execute_batch(super::leases::DDL)?;
    fault("migrate-leases").map_err(super::OpenError::Unavailable)?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE meta.value < excluded.value",
        params![SCHEMA_VERSION],
    )?;
    if !tx.prepare("SELECT 1 FROM meta WHERE key='schema_version' AND value=?")?.exists([SCHEMA_VERSION])? {
        return Err(super::OpenError::Migration(RunError::Storage("schema version was not saved".into())));
    }
    Ok(())
}

/// The highest run id used so far, by the allocator or by any run in the table.
pub(super) fn high_water(db: &Connection) -> Result<i64, RunError> {
    Ok(db.query_row(
        "SELECT MAX((SELECT value FROM meta WHERE key = 'run_id_high'), COALESCE((SELECT MAX(run_id) FROM runs), 0))",
        [],
        |r| r.get(0),
    )?)
}

/// Raise the mark to cover `run_id` (a legacy start with an id of its own).
pub(super) fn note_used(tx: &Transaction<'_>, run_id: u64) -> Result<(), RunError> {
    tx.execute("UPDATE meta SET value = MAX(value, ?1) WHERE key = 'run_id_high'", params![run_id as i64])?;
    Ok(())
}

/// Take the next id, in the caller's transaction: if it rolls back, the id was never used.
fn allocate(tx: &Transaction<'_>) -> Result<u64, RunError> {
    let next = high_water(tx)? + 1;
    tx.execute("UPDATE meta SET value = ?1 WHERE key = 'run_id_high'", params![next])?;
    Ok(next as u64)
}

/// Close the live attempt of `run_id`, if it has one, with `reason`.
pub(super) fn close_attempt(tx: &Transaction<'_>, run_id: u64, reason: &str, at: i64) -> Result<(), RunError> {
    tx.execute(
        "UPDATE attempts SET ended_at = ?2, end_reason = ?3 WHERE run_id = ?1 AND ended_at IS NULL",
        params![run_id as i64, at, reason],
    )?;
    Ok(())
}

/// What a turn may reach: the surfaces it names and the grade ceiling it may act at. What
/// "within" means (surface patterns, the order of grades) is the caller's rule: see [`Authority`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredReach {
    pub surfaces: Vec<String>,
    pub ceiling: String,
}

/// The caller's judgement of reach. This crate does not know the rule and must not copy it.
pub trait Authority {
    /// Whether `child` is within `parent`. Unprovable is `false`.
    fn reach_within(&self, parent: &StoredReach, child: &StoredReach) -> bool;
}

/// What starts a task. Everything is a reference or a label; no prompt text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskSpec {
    pub goal_ref: String,
    pub started_by_kind: String,
    pub started_by_ref: String,
    pub root_agent: String,
    pub labels: Vec<String>,
    pub mode: String,
    /// Unix milliseconds. Continuations and children share it.
    pub deadline: Option<i64>,
    pub budget: Option<i64>,
    pub model_pick: Option<String>,
}

/// A stored task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub task_id: u64,
    /// `queued` until the first claim, then `running`.
    pub state: String,
    pub created_at: i64,
    pub spec: TaskSpec,
}

impl Task {
    pub(crate) fn permits(&self, turn: &Turn) -> bool {
        permits_claim(&self.state, &self.spec.labels, &turn.labels)
    }
}

pub(super) fn permits_claim(state: &str, required: &[String], held: &[String]) -> bool {
    matches!(state, "queued" | "running") && carries_all(held, required)
}

/// Which task a submission belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskLink {
    /// Start a new task with this root.
    Root(TaskSpec),
    /// Join a task that exists. A child must name its parent's task.
    Existing(u64),
}

/// The run that delegates to the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParentLink {
    pub run_id: u64,
}

/// A trusted caller's request to accept one turn. Immutable: sending it again is a duplicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    pub scope: String,
    pub key: String,
    pub task: TaskLink,
    pub parent: Option<ParentLink>,
    /// An opaque owner/object/version reference, at most [`REF_MAX`] bytes, stored as given.
    pub input_ref: String,
    pub role: String,
    pub role_version: String,
    /// Judged against the parent's by the [`Authority`] passed to `accept`.
    pub reach: StoredReach,
    pub labels: Vec<String>,
    pub retries_left: u32,
}

/// The result of an accepted submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    New { task_id: u64, run_id: u64 },
    /// The same submission was accepted before, even if it has finished since.
    Existing { task_id: u64, run_id: u64 },
}

/// Admission errors. A storage error may require a read to confirm the commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptError {
    /// The key was used for a different submission.
    Conflict,
    /// The submission is malformed (`why` names the rule, never the content).
    Invalid(&'static str),
    NoSuchTask(u64),
    /// The task has ended.
    TaskClosed(u64),
    NoSuchParent(u64),
    /// The parent has ended.
    ParentFinished { run_id: u64, state: RunState },
    /// The parent has not started, or is a legacy run with no recorded authority.
    ParentNotLive(u64),
    /// The submission names a task other than its parent's.
    CrossedTask { parent_task: u64, named: u64 },
    /// The judge does not find the child's reach within the parent's, or the parent has none stored.
    ReachNotWithin,
    /// The submission drops a label its task or parent turn carries.
    MissingLabels,
    Storage(String),
}

impl std::fmt::Display for AcceptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AcceptError::Conflict => write!(f, "that submission key was used for different work"),
            AcceptError::Invalid(why) => write!(f, "invalid submission: {why}"),
            AcceptError::NoSuchTask(id) => write!(f, "task {id} does not exist"),
            AcceptError::TaskClosed(id) => write!(f, "task {id} has ended"),
            AcceptError::NoSuchParent(id) => write!(f, "parent run {id} does not exist"),
            AcceptError::ParentFinished { run_id, state } => write!(f, "parent run {run_id} has ended ({})", state.as_str()),
            AcceptError::ParentNotLive(id) => write!(f, "parent run {id} is not a started, recorded run"),
            AcceptError::CrossedTask { parent_task, named } => {
                write!(f, "the parent is in task {parent_task}, not task {named}")
            }
            AcceptError::ReachNotWithin => write!(f, "the child's reach is not within its parent's"),
            AcceptError::MissingLabels => write!(f, "the submission drops a label its task or parent carries"),
            AcceptError::Storage(e) => write!(f, "run store: {e}"),
        }
    }
}

impl std::error::Error for AcceptError {}

impl From<rusqlite::Error> for AcceptError {
    fn from(e: rusqlite::Error) -> Self {
        AcceptError::Storage(e.to_string())
    }
}

impl From<RunError> for AcceptError {
    fn from(e: RunError) -> Self {
        AcceptError::Storage(e.to_string())
    }
}

/// Why `claim_first` did not hand out an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimError {
    /// The run is not an accepted one, another caller won it, or its turn no longer carries every
    /// label of its task. Nothing changed.
    NotClaimable,
    /// The session is empty.
    NoSession,
    /// A stored turn or task failed to decode during the claim.
    UnreadableRecord,
    Storage(String),
}

impl std::fmt::Display for ClaimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClaimError::NotClaimable => write!(f, "that run cannot be claimed"),
            ClaimError::NoSession => write!(f, "a claim needs a session"),
            ClaimError::UnreadableRecord => write!(f, "unreadable turn or task"),
            ClaimError::Storage(e) => write!(f, "run store: {e}"),
        }
    }
}

impl std::error::Error for ClaimError {}

impl From<rusqlite::Error> for ClaimError {
    fn from(e: rusqlite::Error) -> Self {
        record_error(e).into()
    }
}

impl From<RunError> for ClaimError {
    fn from(e: RunError) -> Self {
        match e {
            RunError::UnreadableRecord => ClaimError::UnreadableRecord,
            other => ClaimError::Storage(other.to_string()),
        }
    }
}

/// A stored turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub run_id: u64,
    pub task_id: u64,
    pub scope: String,
    pub key: String,
    /// Empty once Erase has retired the input of a live lease.
    pub input_ref: String,
    pub role: String,
    pub role_version: String,
    pub reach: StoredReach,
    pub labels: Vec<String>,
    pub retries_left: u32,
}

/// The delegation from a parent run to a child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub child_run_id: u64,
    pub parent_run_id: u64,
    pub task_id: u64,
    pub kind: String,
}

/// One attempt at a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub run_id: u64,
    pub attempt_no: u32,
    pub session: String,
    pub wire_id: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub end_reason: Option<String>,
}

/// Sorted and without repeats, so equal sets compare and store equal.
fn norm(items: &[String]) -> Vec<String> {
    let mut v = items.to_vec();
    v.sort();
    v.dedup();
    v
}

fn to_json(items: &[String]) -> String {
    // A Vec<String> always encodes; if it somehow did not, the write must fail, not store "[]".
    serde_json::to_string(items).expect("a list of strings encodes")
}

// Only row conversions identify a permanently unreadable record. A busy
// database, I/O error or failed write must leave the queue intact.
fn record_error(e: rusqlite::Error) -> RunError {
    use rusqlite::Error::{FromSqlConversionFailure, IntegralValueOutOfRange, InvalidColumnType};
    match e {
        FromSqlConversionFailure(..) | InvalidColumnType(..) | IntegralValueOutOfRange(..) => RunError::UnreadableRecord,
        other => other.into(),
    }
}

fn decode_failed(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

/// Stored labels. Unreadable ones are an error, never an empty set: that would drop restrictions.
pub(super) fn from_json(s: &str) -> rusqlite::Result<Vec<String>> {
    serde_json::from_str(s).map_err(decode_failed)
}

fn carries_all(have: &[String], must: &[String]) -> bool {
    must.iter().all(|m| have.contains(m))
}

fn norm_reach(r: &StoredReach) -> StoredReach {
    StoredReach { surfaces: norm(&r.surfaces), ceiling: r.ceiling.clone() }
}

fn reach_json(r: &StoredReach) -> String {
    serde_json::to_string(&norm_reach(r)).expect("a reach of strings encodes")
}

/// A stored reach; unreadable is an error.
fn reach_from(s: &str) -> rusqlite::Result<StoredReach> {
    serde_json::from_str(s).map_err(decode_failed)
}

pub(super) fn read_turn(db: &Connection, run_id: u64) -> rusqlite::Result<Option<Turn>> {
    db.query_row(
        "SELECT run_id, task_id, submission_scope, submission_key, input_ref, role, role_version, reach, labels, retries_left
         FROM turns WHERE run_id = ?1",
        params![run_id as i64],
        turn_row,
    )
    .optional()
}

fn turn_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Turn> {
    Ok(Turn {
        run_id: r.get::<_, i64>(0)? as u64,
        task_id: r.get::<_, i64>(1)? as u64,
        scope: r.get(2)?,
        key: r.get(3)?,
        input_ref: r.get(4)?,
        role: r.get(5)?,
        role_version: r.get(6)?,
        reach: reach_from(&r.get::<_, String>(7)?)?,
        labels: from_json(&r.get::<_, String>(8)?)?,
        retries_left: r.get::<_, i64>(9)? as u32,
    })
}

const TASK_ROW: &str = "SELECT task_id, goal_ref, started_by_kind, started_by_ref, root_agent, state, labels, mode,
    deadline, budget, model_pick, created_at FROM tasks";

fn task_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        task_id: r.get::<_, i64>(0)? as u64,
        state: r.get(5)?,
        created_at: r.get(11)?,
        spec: TaskSpec {
            goal_ref: r.get(1)?,
            started_by_kind: r.get(2)?,
            started_by_ref: r.get(3)?,
            root_agent: r.get(4)?,
            labels: from_json(&r.get::<_, String>(6)?)?,
            mode: r.get(7)?,
            deadline: r.get(8)?,
            budget: r.get(9)?,
            model_pick: r.get(10)?,
        },
    })
}

fn attempt_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Attempt> {
    Ok(Attempt {
        run_id: r.get::<_, i64>(0)? as u64,
        attempt_no: r.get::<_, i64>(1)? as u32,
        session: r.get(2)?,
        wire_id: r.get(3)?,
        started_at: r.get(4)?,
        ended_at: r.get(5)?,
        end_reason: r.get(6)?,
    })
}

fn check_shape(sub: &Submission) -> Result<(), AcceptError> {
    if sub.scope.is_empty() || sub.key.is_empty() {
        return Err(AcceptError::Invalid("scope and key are required"));
    }
    if sub.input_ref.is_empty() {
        return Err(AcceptError::Invalid("input_ref is required"));
    }
    if sub.input_ref.len() > REF_MAX {
        return Err(AcceptError::Invalid("input_ref is over the limit"));
    }
    match (&sub.task, &sub.parent) {
        (TaskLink::Root(spec), None) if spec.goal_ref.len() > REF_MAX => Err(AcceptError::Invalid("goal_ref is over the limit")),
        (TaskLink::Root(_), Some(_)) => Err(AcceptError::Invalid("a child belongs to its parent's task")),
        _ => Ok(()),
    }
}

/// The submission as it was made, canonical and free of anything that changes later (a task's
/// labels, a turn's remaining retries): this is what a replay is compared with. Only opaque
/// references and names; no prompt text.
fn canonical(harness: &str, conversation: &str, sub: &Submission) -> String {
    let link = match &sub.task {
        TaskLink::Root(spec) => json!({
            "kind": "root",
            "goal_ref": spec.goal_ref,
            "started_by_kind": spec.started_by_kind,
            "started_by_ref": spec.started_by_ref,
            "root_agent": spec.root_agent,
            "labels": norm(&spec.labels),
            "mode": spec.mode,
            "deadline": spec.deadline,
            "budget": spec.budget,
            "model_pick": spec.model_pick,
        }),
        TaskLink::Existing(id) => json!({"kind": "existing", "task_id": id}),
    };
    json!({
        "harness": harness,
        "conversation": conversation,
        "task": link,
        "parent": sub.parent.map(|p| p.run_id),
        "input_ref": sub.input_ref,
        "role": sub.role,
        "role_version": sub.role_version,
        "reach": norm_reach(&sub.reach),
        "labels": norm(&sub.labels),
        "retries_left": sub.retries_left,
    })
    .to_string()
}

// A key alone is insufficient after an uncertain commit. Confirm the target
// and the entire immutable request with the same comparison as a replay.
fn existing_submission(
    db: &Connection, harness: &str, conversation: &str, sub: &Submission,
) -> Result<Option<Admission>, AcceptError> {
    let stored = db
        .query_row(
            "SELECT run_id, task_id, request FROM turns WHERE submission_scope = ?1 AND submission_key = ?2",
            params![sub.scope, sub.key],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?;
    if let Some((run_id, task_id, request)) = stored {
        // Compared as parsed values, so key order (or spacing) written by another build does not
        // matter; an unreadable stored request is a storage error, never a conflict.
        let stored_request: serde_json::Value = serde_json::from_str(&request).map_err(decode_failed)?;
        let this_request: serde_json::Value = serde_json::from_str(&canonical(harness, conversation, sub)).map_err(decode_failed)?;
        return if stored_request == this_request {
            Ok(Some(Admission::Existing { task_id: task_id as u64, run_id: run_id as u64 }))
        } else {
            Err(AcceptError::Conflict)
        };
    }
    Ok(None)
}

fn accept_in(
    db: &mut Connection,
    harness: &str,
    conversation: &str,
    sub: &Submission,
    authority: &dyn Authority,
    holder: Option<super::leases::Holder<'_>>,
) -> Result<Admission, AcceptError> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // A duplicate is answered before anything else is checked: it must hold after the parent
    // or the run has finished.
    if let Some(existing) = existing_submission(&tx, harness, conversation, sub)? {
        return Ok(existing);
    }

    let reach = norm_reach(&sub.reach);
    let labels = norm(&sub.labels);
    if let Some(parent) = sub.parent {
        let state = match state_in(&tx, parent.run_id) {
            Ok(s) => s,
            Err(RunError::NoSuchRun(_)) => return Err(AcceptError::NoSuchParent(parent.run_id)),
            Err(e) => return Err(e.into()),
        };
        if state.is_final() {
            return Err(AcceptError::ParentFinished { run_id: parent.run_id, state });
        }
        // Check under the same write lock that creates the child. A legacy
        // submission cannot prove a leased parent's current generation.
        match super::leases::authorize(&tx, parent.run_id, holder) {
            Ok(()) => {}
            Err(RunError::LeaseRefused(_)) => return Err(AcceptError::ParentNotLive(parent.run_id)),
            Err(e) => return Err(e.into()),
        }
        let pt = match (state, read_turn(&tx, parent.run_id)?) {
            (RunState::Running | RunState::WaitingOnPerson, Some(t)) => t,
            _ => return Err(AcceptError::ParentNotLive(parent.run_id)),
        };
        match &sub.task {
            TaskLink::Existing(named) if *named == pt.task_id => {}
            TaskLink::Existing(named) => return Err(AcceptError::CrossedTask { parent_task: pt.task_id, named: *named }),
            TaskLink::Root(_) => return Err(AcceptError::Invalid("a child belongs to its parent's task")),
        }
        // The parent's reach must be stored and parse; the caller's rule judges the rest.
        let stored_reach: Option<String> =
            tx.query_row("SELECT reach FROM turns WHERE run_id = ?1", params![parent.run_id as i64], |r| r.get(0)).optional()?;
        let parent_reach = stored_reach.as_deref().map(reach_from).transpose()?;
        if !parent_reach.is_some_and(|p| authority.reach_within(&p, &reach)) {
            return Err(AcceptError::ReachNotWithin);
        }
        // Restrictions are carried, never shed.
        if !carries_all(&labels, &pt.labels) {
            return Err(AcceptError::MissingLabels);
        }
    }
    // The task's labels too (a root's continuation or child, or the new root's own).
    let task_labels = match &sub.task {
        TaskLink::Root(spec) => norm(&spec.labels),
        TaskLink::Existing(id) => {
            let stored: Option<String> =
                tx.query_row("SELECT labels FROM tasks WHERE task_id = ?1", params![*id as i64], |r| r.get(0)).optional()?;
            match stored {
                Some(l) => from_json(&l)?,
                None => return Err(AcceptError::NoSuchTask(*id)),
            }
        }
    };
    if !carries_all(&labels, &task_labels) {
        return Err(AcceptError::MissingLabels);
    }

    let at = now_ms();
    fault("task")?;
    let task_id = match &sub.task {
        TaskLink::Root(spec) => {
            let id: i64 = tx.query_row("SELECT COALESCE(MAX(task_id), 0) + 1 FROM tasks", [], |r| r.get(0))?;
            tx.execute(
                "INSERT INTO tasks (task_id, goal_ref, started_by_kind, started_by_ref, root_agent, state, labels, mode,
                                    deadline, budget, model_pick, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    spec.goal_ref,
                    spec.started_by_kind,
                    spec.started_by_ref,
                    spec.root_agent,
                    to_json(&norm(&spec.labels)),
                    spec.mode,
                    spec.deadline,
                    spec.budget,
                    spec.model_pick,
                    at
                ],
            )?;
            id as u64
        }
        TaskLink::Existing(id) => {
            let state: Option<String> = tx
                .query_row("SELECT state FROM tasks WHERE task_id = ?1", params![*id as i64], |r| r.get(0))
                .optional()?;
            match state.as_deref() {
                None => return Err(AcceptError::NoSuchTask(*id)),
                Some("queued" | "running") => *id,
                Some(_) => return Err(AcceptError::TaskClosed(*id)),
            }
        }
    };

    fault("run")?;
    let run_id = allocate(&tx)?;
    tx.execute(
        "INSERT INTO runs (run_id, harness, conversation, owner, state, started_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![run_id as i64, harness, conversation, UNCLAIMED_OWNER, RunState::Accepted.as_str(), at],
    )?;
    fault("turn")?;
    tx.execute(
        "INSERT INTO turns (run_id, task_id, submission_scope, submission_key, input_ref, role, role_version, reach, labels, retries_left, request)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            run_id as i64,
            task_id as i64,
            sub.scope,
            sub.key,
            sub.input_ref,
            sub.role,
            sub.role_version,
            reach_json(&reach),
            to_json(&labels),
            sub.retries_left as i64,
            canonical(harness, conversation, sub)
        ],
    )?;
    if let Some(parent) = sub.parent {
        fault("edge")?;
        tx.execute(
            "INSERT INTO edges (child_run_id, parent_run_id, task_id, kind) VALUES (?1, ?2, ?3, 'delegation')",
            params![run_id as i64, parent.run_id as i64, task_id as i64],
        )?;
    }
    fault("event")?;
    append_in(&tx, run_id, "accepted", &json!({"task_id": task_id}), at)?;
    fault("commit")?;
    tx.commit()?;
    #[cfg(test)]
    if FAIL_AFTER_ACCEPT.replace(false) {
        return Err(AcceptError::Storage("lost commit acknowledgement".into()));
    }
    Ok(Admission::New { task_id, run_id })
}

fn claim_in(db: &mut Connection, run_id: u64, session: &str, wire_id: &str) -> Result<Attempt, ClaimError> {
    if session.is_empty() {
        return Err(ClaimError::NoSession);
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let attempt = claim_first_in(&tx, run_id, session, wire_id)?;
    tx.commit()?;
    Ok(attempt)
}

pub(super) fn claim_first_in(tx: &Transaction<'_>, run_id: u64, session: &str, wire_id: &str) -> Result<Attempt, ClaimError> {
    let at = now_ms();
    // The task may have gained a label while the turn waited: the turn must still carry them all.
    let stored: Option<(String, String, String, String)> = tx
        .query_row(
            "SELECT t.labels, k.labels, k.state, t.reach FROM turns t JOIN tasks k ON k.task_id = t.task_id
             JOIN runs r ON r.run_id = t.run_id WHERE t.run_id = ?1 AND r.state = 'accepted'",
            params![run_id as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if let Some((_, _, _, turn_reach)) = &stored {
        // The turn's reach must decode before anything changes.
        reach_from(turn_reach)?;
    }
    match stored {
        // The task must still be open, as at acceptance; unreadable labels are an error.
        Some((turn_labels, task_labels, task_state, _))
            if permits_claim(&task_state, &from_json(&task_labels)?, &from_json(&turn_labels)?) => {}
        _ => return Err(ClaimError::NotClaimable),
    }
    let won = tx.execute(
        "UPDATE runs SET state = 'running', owner = ?2, updated_at = ?3
         WHERE run_id = ?1 AND state = 'accepted' AND EXISTS (SELECT 1 FROM turns WHERE turns.run_id = runs.run_id)",
        params![run_id as i64, session, at],
    )?;
    if won == 0 {
        return Err(ClaimError::NotClaimable);
    }
    // A live wire id already held in this session refuses the claim, and nothing changes.
    match tx.execute(
        "INSERT INTO attempts (run_id, attempt_no, session, wire_id, started_at) VALUES (?1, 1, ?2, ?3, ?4)",
        params![run_id as i64, session, wire_id, at],
    ) {
        Ok(1) => {}
        Ok(_) => return Err(ClaimError::Storage("the attempt was not saved".into())),
        Err(rusqlite::Error::SqliteFailure(e, _))
            if matches!(e.extended_code, rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY) =>
        {
            return Err(ClaimError::NotClaimable)
        }
        Err(e) => return Err(e.into()),
    }
    // The task was checked open above, in this transaction: touching no row is an error.
    let moved = tx.execute(
        "UPDATE tasks SET state = 'running' WHERE state IN ('queued', 'running')
         AND task_id = (SELECT task_id FROM turns WHERE run_id = ?1)",
        params![run_id as i64],
    )?;
    if moved != 1 {
        return Err(ClaimError::Storage("the task row was not updated".into()));
    }
    append_in(tx, run_id, "state", &json!({"from": "accepted", "to": "running", "attempt": 1}), at)?;
    Ok(Attempt {
        run_id,
        attempt_no: 1,
        session: session.to_string(),
        wire_id: wire_id.to_string(),
        started_at: at,
        ended_at: None,
        end_reason: None,
    })
}

impl RunStore {
    /// Accept one turn durably: see the module docs. Nothing is queued, woken or delivered here.
    pub fn accept(
        &self,
        harness: &str,
        conversation: &str,
        sub: &Submission,
        authority: &dyn Authority,
    ) -> Result<Admission, AcceptError> {
        self.accept_bound(harness, conversation, sub, authority, None)
    }

    pub(crate) fn accept_bound(
        &self,
        harness: &str,
        conversation: &str,
        sub: &Submission,
        authority: &dyn Authority,
        holder: Option<super::leases::Holder<'_>>,
    ) -> Result<Admission, AcceptError> {
        check_shape(sub)?;
        self.with(|db| Ok(accept_in(db, harness, conversation, sub, authority, holder)))?
    }

    /// The first poll of an accepted run: it becomes `running`, bound to `session`, with attempt 1.
    /// One caller wins; the rest get [`ClaimError::NotClaimable`]. It spends no retry.
    pub fn claim_first(&self, run_id: u64, session: &str, wire_id: &str) -> Result<Attempt, ClaimError> {
        self.with(|db| Ok(claim_in(db, run_id, session, wire_id)))?
    }

    /// Accepted runs after `after_run_id`, by run id, at most `limit` (capped at [`PAGE_MAX`]).
    pub fn accepted(&self, limit: usize, after_run_id: u64) -> Result<Vec<RunInfo>, RunError> {
        self.with(|db| {
            let mut stmt =
                db.prepare(&format!("{RUN_ROW} WHERE r.state = 'accepted' AND r.run_id > ?1 ORDER BY r.run_id LIMIT ?2"))?;
            let rows = stmt
                .query_map(params![after_run_id as i64, limit.clamp(1, PAGE_MAX) as i64], super::run_info)?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
    }

    /// The last durable turn in a host-issued conversation, for a verified
    /// continuation. Main is shared across tasks and is not a continuation.
    pub fn last_turn(&self, harness: &str, conversation: &str) -> Result<Option<Turn>, RunError> {
        self.with(|db| {
            let id: Option<u64> = db.query_row(
                "SELECT MAX(run_id) FROM runs JOIN turns USING(run_id) WHERE harness=?1 AND conversation=?2",
                params![harness, conversation], |row| row.get(0),
            )?;
            match id {
                None => Ok(None),
                Some(id) => read_turn(db, id).map_err(record_error),
            }
        })
    }

    /// Count delivered turns, including ones no longer in the shell's
    /// bounded history. An unclaimed or cancelled submission costs no turn.
    pub fn delivered_before(&self, harness: &str, conversation: &str, before: u64) -> Result<u64, RunError> {
        self.with(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM runs WHERE harness=?1 AND conversation=?2 AND run_id < ?3
                 AND EXISTS (SELECT 1 FROM attempts WHERE attempts.run_id=runs.run_id)",
                params![harness, conversation, before], |row| row.get(0),
            ).map_err(Into::into)
        })
    }

    /// Inputs for first delivery or lease recovery. Do not decode role
    /// data here. One malformed turn must not prevent cleanup or startup.
    pub fn queued_inputs(&self) -> Result<Vec<(u64, String)>, RunError> {
        self.with(|db| {
            let mut stmt = db.prepare(
                "SELECT run_id, input_ref FROM turns JOIN runs USING(run_id) WHERE runs.state='accepted'
                 OR (runs.state IN ('running', 'waiting-on-person') AND input_ref <> ''
                     AND EXISTS (SELECT 1 FROM leases l WHERE l.run_id=turns.run_id))",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// The turn record of `run_id`; none for a run the legacy `start` made.
    pub fn turn(&self, run_id: u64) -> Result<Option<Turn>, RunError> {
        self.with(|db| read_turn(db, run_id).map_err(record_error))
    }

    pub fn task(&self, task_id: u64) -> Result<Option<Task>, RunError> {
        self.with(|db| {
            db.query_row(&format!("{TASK_ROW} WHERE task_id = ?1"), params![task_id as i64], task_row)
                .optional()
                .map_err(record_error)
        })
    }

    /// The delegations out of `run_id`, by child run id.
    pub fn children(&self, run_id: u64) -> Result<Vec<Edge>, RunError> {
        self.with(|db| {
            let mut stmt = db.prepare(
                "SELECT child_run_id, parent_run_id, task_id, kind FROM edges WHERE parent_run_id = ?1 ORDER BY child_run_id",
            )?;
            let rows = stmt
                .query_map(params![run_id as i64], |r| {
                    Ok(Edge {
                        child_run_id: r.get::<_, i64>(0)? as u64,
                        parent_run_id: r.get::<_, i64>(1)? as u64,
                        task_id: r.get::<_, i64>(2)? as u64,
                        kind: r.get(3)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
    }

    pub fn attempts(&self, run_id: u64) -> Result<Vec<Attempt>, RunError> {
        self.with(|db| {
            let mut stmt = db.prepare(
                "SELECT run_id, attempt_no, session, wire_id, started_at, ended_at, end_reason FROM attempts
                 WHERE run_id = ?1 ORDER BY attempt_no",
            )?;
            let rows = stmt.query_map(params![run_id as i64], attempt_row)?.collect::<Result<_, _>>()?;
            Ok(rows)
        })
    }
}

impl RunStore {
    /// A read-only check after a failed acceptance. Never allocate again on an uncertain commit.
    pub(crate) fn confirm_submission(
        &self, harness: &str, conversation: &str, sub: &Submission,
    ) -> Result<Option<Admission>, AcceptError> {
        self.with(|db| Ok(existing_submission(db, harness, conversation, sub)))?
    }

    /// Only fail a still-queued run. A separate claimant may already have won.
    pub(crate) fn fail_accepted(&self, id: u64, reason: &'static str) -> Result<bool, RunError> {
        self.with(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            match state_in(&tx, id) {
                Ok(RunState::Accepted) => {}
                Ok(_) | Err(RunError::NoSuchRun(_)) => return Ok(false),
                Err(e) => return Err(e),
            }
            super::transition_with_reason(&tx, id, RunState::Failed, now_ms(), Some(reason))?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// A cancelled submission that no adapter ever held needs no acknowledgement.
    /// The scoped key survives a restart and cannot alias a reused run number.
    pub fn cancelled_before_delivery(&self, scope: &str, key: &str) -> Result<bool, RunError> {
        self.with(|db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM turns t JOIN runs r USING(run_id)
                 WHERE t.submission_scope = ?1 AND t.submission_key = ?2 AND r.state = 'cancelled'
                 AND NOT EXISTS(SELECT 1 FROM attempts a WHERE a.run_id = t.run_id))",
                params![scope, key],
                |row| row.get(0),
            ).map_err(Into::into)
        })
    }

    /// Stop through a queue position atomically. A concurrent claim must never
    /// be mistaken for cancellation of work that was still waiting.
    pub(crate) fn cancel_accepted(&self, ids: &[u64]) -> Result<(), RunError> {
        self.with(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let at = now_ms();
            for &id in ids {
                if state_in(&tx, id)? != RunState::Accepted {
                    return Err(RunError::Storage("turn is no longer queued".into()));
                }
                super::transition_in(&tx, id, RunState::Cancelled, at)?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
