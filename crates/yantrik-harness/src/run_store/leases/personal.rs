//! A press on one fenced generation. The journal records the decision, but
//! only a live host has the short-lived offer. Startup never replays a press.
use super::*;

fn evidence(tx: &Transaction<'_>, id: LeaseId, pressed: bool) -> Result<bool, RunError> {
    let run = id.run_id;
    // Only known, non-acting observations are safe. An unknown event, a
    // question, a child, a lost input or an unarmed adapter disqualifies it.
    Ok(tx.prepare_cached(
        "SELECT 1 FROM runs r JOIN turns t USING(run_id)
         WHERE r.run_id=?1 AND r.harness='pi' AND r.state='running'
           AND t.input_ref<>'' AND t.retries_left=1
           AND EXISTS(SELECT 1 FROM events WHERE run_id=?1 AND kind='guard_ready')
           AND (SELECT COUNT(*) FROM events WHERE run_id=?1 AND kind='retry_pressed')=?2
           AND NOT EXISTS(SELECT 1 FROM events WHERE run_id=?1 AND NOT (
             kind IN ('accepted','state','text','guard_ready','lease_transferred','reply_restarted','fenced','retry_pressed')
             OR (kind='event' AND COALESCE(json_extract(payload,'$.kind'),'') IN ('status','thinking','usage'))))
           AND NOT EXISTS(SELECT 1 FROM edges WHERE parent_run_id=?1)"
    )?.exists(params![run,pressed])?)
}

pub(super) fn verify_press(tx: &Transaction<'_>, id: LeaseId, clock: LeaseClock, until: i64) -> Result<(), RunError> {
    if clock.elapsed_ms < 0
        || clock.elapsed_ms >= until
        || !evidence(tx, id, true)?
        || !tx
            .prepare_cached(
                "SELECT 1 FROM events WHERE run_id=? AND kind='retry_pressed'
           AND json_extract(payload,'$.generation')=? AND json_extract(payload,'$.until')=?",
            )?
            .exists(params![id.run_id, id.generation, until])?
    {
        return Err(RunError::LeaseRefused(id.run_id));
    }
    Ok(())
}

impl RunStore {
    pub(crate) fn retry_window(&self, id: LeaseId, clock: LeaseClock) -> Result<Option<i64>, RunError> {
        self.write_lease(|tx| {
            let Some(l) = latest(tx, id.run_id)?
                .filter(|l| l.id == id && l.boot == clock.boot && l.fenced && l.replay_blocked && l.attempt_no == 1)
            else {
                return Ok(None);
            };
            if !evidence(tx, l.id, false)? {
                return Ok(None);
            }
            let deadline: Option<i64> = tx.query_row(
                "SELECT deadline FROM tasks JOIN turns USING(task_id) WHERE run_id=?",
                [id.run_id],
                |r| r.get(0),
            )?;
            let remaining = deadline.map_or(300_000, |d| d.saturating_sub(now_ms()).min(300_000));
            Ok((remaining > 0).then(|| clock.elapsed_ms.saturating_add(remaining)))
        })
    }

    pub(crate) fn press_retry(
        &self,
        id: LeaseId,
        clock: LeaseClock,
        until: i64,
        control: &str,
    ) -> Result<(), RunError> {
        self.write_lease(|tx| {
            let run = id.run_id;
            if clock.elapsed_ms < 0
                || clock.elapsed_ms >= until
                || !latest(tx, run)?.is_some_and(|l| {
                    l.id == id && l.boot == clock.boot && l.fenced && l.replay_blocked && l.attempt_no == 1
                })
                || !evidence(tx, id, false)?
            {
                return Err(RunError::LeaseRefused(run));
            }
            expiry(tx, run, clock)?;
            append_in(
                tx,
                run,
                "retry_pressed",
                &json!({"who":"person","control":control,"generation":id.generation,"until":until}),
                now_ms(),
            )?;
            Ok(())
        })
    }

    pub(crate) fn claim_pressed(
        &self,
        id: LeaseId,
        owner: &LeaseBinding,
        clock: LeaseClock,
        until: i64,
    ) -> Result<Lease, RunError> {
        self.replace_fenced(id, owner, &id.run_id.to_string(), clock, Some(until))
    }

    // A desktop door may be reached independently of Pi's progress
    // events. Record the first possible use of the conversation credential
    // before granting standing, including when it precedes guard readiness.
    pub(crate) fn desktop_action(&self, id: LeaseId, owner: &LeaseBinding, clock: LeaseClock) -> Result<(), RunError> {
        self.write_lease(|tx| {
            verify(tx, id, owner, clock, false)?;
            if !tx
                .prepare_cached("SELECT 1 FROM events WHERE run_id=? AND kind IN ('desktop_action','tool_guard')")?
                .exists([id.run_id])?
            {
                append_in(
                    tx,
                    id.run_id,
                    "desktop_action",
                    &json!({"generation":id.generation}),
                    now_ms(),
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn saw_action(&self, run: u64) -> bool {
        self.with(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT 1 FROM events WHERE run_id=? AND (kind IN ('tool_guard','request','desktop_action')
           OR (kind='event' AND json_extract(payload,'$.kind') IN ('tool_start','tool_end','tool_output')))",
                )?
                .exists([run])?)
        })
        .unwrap_or(false)
    }
}
