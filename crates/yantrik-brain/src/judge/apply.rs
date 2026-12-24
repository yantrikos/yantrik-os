//! Which mails wait to be judged, and an outcome written down. One mail, one judgement: a "Thanks!" that
//! asks nothing neither hides the question before it nor ends the thread for what comes after.

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Deserialize;

use super::decide::{Facts, Outcome, ASKS_NOTHING, A_LIST};
use crate::agenda::{store, State};
use crate::ingest::mail::SOURCE;
use crate::ingest::{Authenticated, Sender};

/// One mail that waits to be judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub namespace: String,
    /// What the adapter fetches it by.
    pub identity: String,
    pub facts: Facts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// It was judged already, or the person has acted on its thread since it came: nothing was written.
    Late,
}

/// What the person has done with a thread, as text to compare: dismissed how often, snoozed until when,
/// closed or not. What the judge closed itself is not the person's doing. `a` is the agenda.
pub(crate) fn stands(a: &str) -> String {
    format!("{a}.dismiss_count || '/' || {a}.snoozed_until || '/' || ({a}.is_open = 0 AND NOT COALESCE({}, 0))", let_go_entry(a))
}

/// A mail the judge may speak about: the person has done nothing with its thread since it came. While
/// they have the thread put away it waits, and so it does while something is being prepared for it.
/// `a` is the agenda, `e` the evidence, `now` the parameter that holds the time.
fn judges(now: &str) -> String {
    format!(
        "a.source = 'mail' AND a.kind = 'mail' AND a.source_hold = 0 AND a.snoozed_until <= {now} \
         AND (a.is_open = 0 OR a.state IN ('waiting_model', 'waiting_person', 'snoozed')) \
         AND e.judged IS NULL AND e.stood = {}",
        stands("a")
    )
}

/// An entry closed in silence by [`apply`] and by nothing else. The person's own closing leaves another
/// reason, or none.
pub(crate) fn let_go_entry(a: &str) -> String {
    format!(
        "{a}.source = 'mail' AND {a}.kind = 'mail' AND {a}.state = 'dropped' AND {a}.closed_by = 'agenda' \
         AND {a}.reason IN ('{A_LIST}', '{ASKS_NOTHING}')"
    )
}

/// The labels as `ingest::take` wrote them. What cannot be read counts as the least trusted.
fn facts(labels: &str, needs_review: bool) -> Facts {
    #[derive(Deserialize)]
    struct Stamped {
        sender: Sender,
        authenticated: Authenticated,
        list: bool,
    }
    let s = serde_json::from_str(labels).unwrap_or(Stamped { sender: Sender::Stranger, authenticated: Authenticated::Unknown, list: false });
    Facts { sender: s.sender, authenticated: s.authenticated, list: s.list, needs_review }
}

/// The mails to be judged now, oldest first, at most `limit`.
pub fn waiting(conn: &Connection, now: f64, limit: usize) -> rusqlite::Result<Vec<Waiting>> {
    crate::ingest::migrate(conn)?;
    let sql = format!(
        "SELECT e.namespace, e.identity, t.labels, e.needs_review FROM agenda_evidence e \
         JOIN agenda a ON a.source = e.source AND a.source_id = e.source_id \
         JOIN signals_taken t ON t.namespace = e.namespace AND t.identity = e.identity \
         WHERE {} ORDER BY t.at, e.namespace, e.identity LIMIT ?1",
        judges("?2")
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params![limit as i64, now], |r| {
        Ok(Waiting { namespace: r.get(0)?, identity: r.get(1)?, facts: facts(&r.get::<_, String>(2)?, r.get(3)?) })
    })?;
    rows.collect()
}

/// Write what became of one mail. In one transaction, and only while it is still the judge's to say.
pub fn apply(conn: &Connection, of: &Waiting, outcome: &Outcome, now: f64) -> rusqlite::Result<Applied> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let found: Option<(i64, String, String, bool)> = tx
        .query_row(
            &format!(
                "SELECT a.id, a.source_id, a.state, a.surface_count = 0 FROM agenda_evidence e \
                 JOIN agenda a ON a.source = e.source AND a.source_id = e.source_id \
                 WHERE e.namespace = ?1 AND e.identity = ?2 AND {}",
                judges("?3")
            ),
            params![of.namespace, of.identity, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, source_id, state, unseen)) = found else { return Ok(Applied::Late) };
    let word = if matches!(outcome, Outcome::Notice(_)) { "notice" } else { "nothing" };
    tx.execute("UPDATE agenda_evidence SET judged = ?3 WHERE namespace = ?1 AND identity = ?2", params![of.namespace, of.identity, word])?;
    match outcome {
        Outcome::Nothing(reason) => {
            let left: i64 = tx.query_row(
                &format!(
                    "SELECT COUNT(*) FROM agenda_evidence e JOIN agenda a ON a.source = e.source AND a.source_id = e.source_id \
                     WHERE a.id = ?1 AND {}",
                    judges("?2")
                ),
                params![id, now],
                |r| r.get(0),
            )?;
            // Only what still waited for this is closed: what the thread told the person stands, and so
            // does what they did with it.
            if state == State::WaitingModel.as_str() && left == 0 {
                store::set_reason(&tx, SOURCE, &source_id, reason)?;
                store::dropped(&tx, id, now)?;
            }
        }
        // "There is mail" does not take the place of "A bill, due Friday" before the person has seen that.
        Outcome::Notice(n) if n.plain && unseen && state == State::WaitingPerson.as_str() => {}
        Outcome::Notice(n) => {
            // Never public: the sentence is about the person's mail. It is news, so it may be shown as often
            // as a first notice, however often the thread was shown before.
            tx.execute(
                "UPDATE agenda SET title = ?2, title_public = 0, next_step = 'person', max_surfaces = surface_count + 3 WHERE id = ?1",
                params![id, n.title],
            )?;
            store::set_reason(&tx, SOURCE, &source_id, n.why)?;
            // It may reopen a thread the person had closed. The mails that came with this one wait on.
            let stood: String = tx.query_row(&format!("SELECT {} FROM agenda a WHERE a.id = ?1", stands("a")), [id], |r| r.get(0))?;
            store::waiting_person(&tx, id, now)?;
            tx.execute(
                &format!(
                    "UPDATE agenda_evidence SET stood = (SELECT {} FROM agenda a WHERE a.id = ?1) \
                     WHERE source = ?2 AND source_id = ?3 AND judged IS NULL AND stood = ?4",
                    stands("a")
                ),
                params![id, SOURCE, source_id, stood],
            )?;
        }
    }
    tx.commit()?;
    Ok(Applied::Done)
}

/// How many mails were let go in silence since `since`: a number for the person, so that silence can
/// be looked into.
pub fn let_go(conn: &Connection, since: f64) -> rusqlite::Result<usize> {
    crate::ingest::migrate(conn)?;
    conn.query_row(
        "SELECT COUNT(*) FROM agenda_evidence e JOIN signals_taken t ON t.namespace = e.namespace AND t.identity = e.identity \
         WHERE e.source = 'mail' AND e.judged = 'nothing' AND t.taken_at >= ?1",
        [since],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n as usize)
}
