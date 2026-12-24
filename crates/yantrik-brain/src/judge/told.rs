//! What a judged mail said, one row per mail (#1828, round 3). **The one place a card is made from.**
//!
//! A row is written in the same transaction as the judgement ([`super::apply`]) and holds only what the plain
//! code of the judge made (a sentence from a closed list, a sum or a day read into a value, whether the sender
//! is one the person writes to, when the mail came). Nothing else is written about cards: not a counter, not a
//! revision, not what was posted. What should show is worked out anew from these rows and the agenda
//! (`yantrik_companion::mail_judge::wanted`), so no crash, midnight or switch can split two ledgers.
//!
//! What the person did stands in the agenda (`done`, `dismiss`) and is read from there, with one flag of ours:
//! `dealt`, set by a press on the card ([`deal`]) and by a thread that was closed when more news came.

use rusqlite::{params, Connection};

const TABLE: &str = "CREATE TABLE IF NOT EXISTS mail_told (\
        namespace TEXT NOT NULL, identity TEXT NOT NULL, source_id TEXT NOT NULL, at INTEGER NOT NULL, \
        known INTEGER NOT NULL, plain INTEGER NOT NULL, title TEXT NOT NULL, why TEXT NOT NULL, interrupt INTEGER NOT NULL, \
        dismissals INTEGER NOT NULL, dealt INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (namespace, identity)); \
     CREATE INDEX IF NOT EXISTS mail_told_thread ON mail_told (source_id)";

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(TABLE)
}

/// One judged mail, as the agenda says it stands now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The agenda entry's key (its thread).
    pub thread: String,
    pub identity: String,
    /// When the mail came (unix seconds).
    pub at: i64,
    /// The sender is one the person writes to.
    pub known: bool,
    /// It could only be said that there is mail.
    pub plain: bool,
    pub title: String,
    pub why: String,
    pub interrupt: bool,
    /// The person dealt with it: pressed a button, closed or waved away its thread, or the thread was closed
    /// when later news came.
    pub dealt: bool,
    /// The person put its thread away for now.
    pub hidden: bool,
}

/// What the judge said of every mail whose thread is still there, oldest first.
pub fn rows(conn: &Connection, now: f64) -> Vec<Row> {
    if migrate(conn).is_err() {
        return Vec::new();
    }
    let Ok(mut st) = conn.prepare(
        "SELECT t.source_id, t.identity, t.at, t.known, t.plain, t.title, t.why, t.interrupt, \
                (t.dealt = 1 OR a.is_open = 0 OR a.dismiss_count > t.dismissals), (a.snoozed_until > ?1 OR a.source_hold != 0) \
         FROM mail_told t JOIN agenda a ON a.source = 'mail' AND a.source_id = t.source_id \
         ORDER BY t.at, t.identity",
    ) else {
        return Vec::new();
    };
    let rows = st.query_map([now], |r| {
        Ok(Row {
            thread: r.get(0)?,
            identity: r.get(1)?,
            at: r.get(2)?,
            known: r.get(3)?,
            plain: r.get(4)?,
            title: r.get(5)?,
            why: r.get(6)?,
            interrupt: r.get(7)?,
            dealt: r.get(8)?,
            hidden: r.get(9)?,
        })
    });
    rows.map(|r| r.flatten().collect()).unwrap_or_default()
}

/// New mails nobody has judged because the person has their thread put away (`Not now`, or put away in For
/// you): counted, so that they are not lost.
pub fn put_away(conn: &Connection, now: f64) -> i64 {
    let _ = crate::ingest::migrate(conn);
    conn.query_row(
        "SELECT COUNT(*) FROM agenda_evidence e JOIN agenda a ON a.source = e.source AND a.source_id = e.source_id \
         WHERE e.source = 'mail' AND a.kind = 'mail' AND e.judged IS NULL AND (a.source_hold != 0 OR a.snoozed_until > ?1)",
        [now],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// The person pressed a button on the card of `source_id`: every mail it stood for is dealt with.
pub fn deal(conn: &Connection, source_id: &str) {
    if migrate(conn).is_ok() {
        let _ = conn.execute("UPDATE mail_told SET dealt = 1 WHERE source_id = ?1", [source_id]);
    }
}

/// The Off switch: nothing of what was told is kept.
pub fn clear(conn: &Connection) {
    if migrate(conn).is_ok() {
        let _ = conn.execute_batch("DELETE FROM mail_told");
    }
}

/// Written by [`super::apply`], inside its transaction. `was_closed`: the thread was closed when this news came,
/// so what it said before is dealt with.
pub(super) fn write(
    conn: &Connection,
    of: &super::Waiting,
    source_id: &str,
    n: &super::Notice,
    dismissals: i64,
    was_closed: bool,
) -> rusqlite::Result<()> {
    migrate(conn)?;
    if was_closed {
        conn.execute("UPDATE mail_told SET dealt = 1 WHERE source_id = ?1", [source_id])?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO mail_told (namespace, identity, source_id, at, known, plain, title, why, interrupt, dismissals, dealt) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
        params![
            of.namespace,
            of.identity,
            source_id,
            of.at,
            of.facts.sender == crate::ingest::Sender::Known,
            n.plain,
            n.title,
            n.why,
            n.may_interrupt,
            dismissals
        ],
    )?;
    Ok(())
}
