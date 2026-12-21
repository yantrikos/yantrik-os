//! Decisions that span a task rather than a single socket connection.
use super::*;

impl RunStore {
    /// Called once on publication, after freezing. No scan on idle ticks.
    pub(crate) fn unfinished_leases(&self) -> Result<Vec<(String, String, Lease)>, RunError> {
        self.with(|db| {
            let mut stmt = db.prepare(
                "SELECT DISTINCT r.run_id, r.harness, r.conversation FROM runs r JOIN leases USING(run_id)
                 WHERE r.state IN ('running','waiting-on-person')",
            )?;
            let mut rows = stmt.query([])?;
            let mut result = Vec::new();
            while let Some(r) = rows.next()? {
                let id = r.get(0)?;
                let lease = latest(db, id)?.ok_or(RunError::LeaseRefused(id))?;
                result.push((r.get(1)?, r.get(2)?, lease));
            }
            Ok(result)
        })
    }

    /// Stop only tasks selected by an unfinished turn the person actually
    /// saw. Include younger siblings in those tasks, never an unrelated send.
    pub(crate) fn stop_tasks(&self, harness: &str, conversation: &str, upto: u64) -> Result<Vec<u64>, RunError> {
        self.write_lease(|tx| {
            let ids = {
                let mut stmt = tx.prepare(
                    "SELECT r.run_id FROM turns t JOIN runs r USING(run_id)
                     WHERE r.state IN ('accepted','running','waiting-on-person') AND t.task_id IN (
                       SELECT s.task_id FROM runs q JOIN turns s USING(run_id)
                       WHERE q.harness=?1 AND q.conversation=?2 AND q.run_id<=?3
                       AND (q.state='accepted' OR (q.state IN ('running','waiting-on-person')
                         AND EXISTS(SELECT 1 FROM leases l WHERE l.run_id=q.run_id))))",
                )?;
                let rows = stmt.query_map(params![harness, conversation, upto.min(i64::MAX as u64)], |r| {
                    r.get::<_, u64>(0)
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for &run in &ids {
                if let Some(active) = latest(tx, run)?.filter(|l| !l.fenced) {
                    revoke(tx, active.id)?;
                }
                transition_in(tx, run, RunState::Cancelled, now_ms())?;
            }
            Ok(ids)
        })
    }

    /// No automatic replacement for adapters with their own tool loop.
    /// Also resolves a crash after fencing but before publishing the outcome.
    pub(crate) fn close_fenced(&self, id: LeaseId) -> Result<(), RunError> {
        self.write_lease(|tx| {
            if !latest(tx, id.run_id)?.is_some_and(|l| l.id == id && l.fenced && l.replay_blocked) {
                return Err(RunError::LeaseRefused(id.run_id));
            }
            if !state_in(tx, id.run_id)?.is_final() {
                transition_in(tx, id.run_id, RunState::Orphaned, now_ms())?;
            }
            Ok(())
        })
    }
}
