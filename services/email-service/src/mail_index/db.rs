//! `mail-index.db`: the adapter's own SQLite file, beside `email.json`. Headers only.

use std::path::Path;
use std::cell::Cell;

use rusqlite::{params, Connection, OptionalExtension};

pub const NAMESPACE: &str = "mail";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS messages (
  namespace TEXT NOT NULL, account TEXT NOT NULL, mailbox TEXT NOT NULL,
  uidvalidity INTEGER NOT NULL, uid INTEGER NOT NULL,
  message_id TEXT NOT NULL, thread_key TEXT NOT NULL, from_addr TEXT NOT NULL, to_addrs TEXT NOT NULL,
  subject TEXT NOT NULL, internal_date INTEGER NOT NULL, size INTEGER NOT NULL, flags TEXT NOT NULL,
  authenticated TEXT NOT NULL, list_mail INTEGER NOT NULL, has_attachments INTEGER NOT NULL,
  PRIMARY KEY (namespace, account, mailbox, uidvalidity, uid)
);
CREATE TABLE IF NOT EXISTS correspondents (
  account TEXT NOT NULL, address TEXT NOT NULL,
  times_written INTEGER NOT NULL DEFAULT 0, last_written INTEGER, last_received INTEGER,
  PRIMARY KEY (account, address)
);
CREATE TABLE IF NOT EXISTS pending_signals (
  id TEXT PRIMARY KEY, namespace TEXT NOT NULL, account TEXT NOT NULL, mailbox TEXT NOT NULL,
  uidvalidity INTEGER NOT NULL, uid INTEGER NOT NULL, signal TEXT NOT NULL, created_at INTEGER NOT NULL,
  UNIQUE (namespace, account, mailbox, uidvalidity, uid)
);
CREATE TABLE IF NOT EXISTS cursors (
  account TEXT NOT NULL, mailbox TEXT NOT NULL, uidvalidity INTEGER NOT NULL, last_uid INTEGER NOT NULL,
  reconcile_below INTEGER NOT NULL DEFAULT 0, reconciled INTEGER NOT NULL DEFAULT 0,
  horizon INTEGER NOT NULL DEFAULT 0, unreconciled INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (account, mailbox)
);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS status (account TEXT PRIMARY KEY, last_sync INTEGER, last_error TEXT);
";

pub struct MessageRow {
    pub account: String,
    pub mailbox: String,
    pub uidvalidity: u32,
    pub uid: u32,
    pub message_id: String,
    pub thread_key: String,
    pub from: String,
    pub to: Vec<String>,
    pub subject: String,
    pub internal_date: i64,
    pub size: u32,
    pub flags: String,
    pub authenticated: String,
    pub list_mail: bool,
    pub has_attachments: bool,
}

/// An indexed message as a UIDVALIDITY re-read compares it.
pub struct Known {
    pub uidvalidity: u32,
    pub uid: u32,
    pub message_id: String,
    pub internal_date: i64,
    pub size: u32,
}

/// Where on the server an indexed message is, and what it must still be there.
pub struct Located {
    pub account: String,
    pub mailbox: String,
    pub uidvalidity: u32,
    pub uid: u32,
    pub message_id: String,
    pub size: u32,
}

/// Where a mailbox has been read to. After a UIDVALIDITY change the mailbox is *reconciling*
/// while `reconcile_below` is above 1: UIDs below it are not yet re-read, `reconciled` counts the
/// headers read so far, and `horizon` is the internal date below which unmatched mail is not new.
/// `unreconciled` means the cap was reached without finding known ground, and is stated, not hidden.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Cursor {
    pub uidvalidity: u32,
    pub last_uid: u32,
    pub reconcile_below: u32,
    pub reconciled: u32,
    pub horizon: i64,
    pub unreconciled: bool,
}

pub struct Db {
    pub conn: Connection,
    /// Fault injection for the crash test: the writes still allowed before one fails; negative is
    /// off.
    pub fault: Cell<i64>,
}

fn tick(fault: &Cell<i64>) -> rusqlite::Result<()> {
    match fault.get() {
        left if left < 0 => Ok(()),
        0 => Err(rusqlite::Error::InvalidQuery),
        left => {
            fault.set(left - 1);
            Ok(())
        }
    }
}

pub fn id_of(account: &str, mailbox: &str, uidvalidity: u32, uid: u32) -> String {
    let esc = |s: &str| s.replace('%', "%25").replace('/', "%2F");
    format!("{NAMESPACE}/{}/{}/{uidvalidity}/{uid}", esc(account), esc(mailbox))
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Db> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Db { conn, fault: Cell::new(-1) })
    }

    pub fn enabled(&self) -> rusqlite::Result<bool> {
        Ok(self.state()?.0)
    }

    /// Whether the adapter is on and which generation it is in, in one read.
    pub fn state(&self) -> rusqlite::Result<(bool, i64)> {
        self.conn.query_row(
            "SELECT COALESCE((SELECT value FROM settings WHERE key='enabled'), '0'),
                    COALESCE((SELECT value FROM settings WHERE key='generation'), '0')",
            [],
            |r| {
                let generation: String = r.get(1)?;
                let generation = generation.parse().map_err(|_| rusqlite::Error::InvalidQuery)?;
                Ok((r.get::<_, String>(0)? == "1", generation))
            },
        )
    }

    /// Every switch-off starts a new generation and so does going from off to on; asking for what
    /// is already so leaves it alone, so a repeated "on" cannot invalidate a sync in flight.
    pub fn set_enabled(&self, on: bool) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let was_on = tx
            .query_row("SELECT value FROM settings WHERE key='enabled'", [], |r| r.get::<_, String>(0))
            .optional()?
            .as_deref()
            == Some("1");
        if !on {
            for t in ["pending_signals", "messages", "correspondents", "cursors", "status"] {
                tx.execute(&format!("DELETE FROM {t}"), [])?;
            }
        }
        tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('enabled', ?1)", [if on { "1" } else { "0" }])?;
        if !on || !was_on {
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('generation', CAST(COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key='generation'), 0) + 1 AS TEXT))",
                [],
            )?;
        }
        tx.commit()
    }

    pub fn cursor(&self, account: &str, mailbox: &str) -> rusqlite::Result<Option<Cursor>> {
        self.conn
            .query_row(
                "SELECT uidvalidity, last_uid, reconcile_below, reconciled, horizon, unreconciled FROM cursors WHERE account=?1 AND mailbox=?2",
                params![account, mailbox],
                |r| Ok(Cursor { uidvalidity: r.get(0)?, last_uid: r.get(1)?, reconcile_below: r.get(2)?, reconciled: r.get(3)?, horizon: r.get(4)?, unreconciled: r.get::<_, i64>(5)? != 0 }),
            )
            .optional()
    }

    /// Mailboxes of an account whose renumbering could not be reconciled.
    pub fn unreconciled(&self, account: &str) -> rusqlite::Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT mailbox FROM cursors WHERE account=?1 AND unreconciled=1")?;
        let rows = st.query_map([account], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    pub fn has_message(&self, account: &str, mailbox: &str, uidvalidity: u32, uid: u32) -> rusqlite::Result<bool> {
        self.conn
            .query_row(
                "SELECT 1 FROM messages WHERE namespace=?1 AND account=?2 AND mailbox=?3 AND uidvalidity=?4 AND uid=?5",
                params![NAMESPACE, account, mailbox, uidvalidity, uid],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
    }

    /// The indexed message whose id `is` the one looked for, the newest first.
    pub fn find(&self, is: impl Fn(&str) -> bool) -> rusqlite::Result<Option<Located>> {
        let mut st = self.conn.prepare(
            "SELECT account, mailbox, uidvalidity, uid, message_id, size FROM messages WHERE namespace=?1 ORDER BY internal_date DESC",
        )?;
        let rows = st.query_map([NAMESPACE], |r| {
            Ok(Located { account: r.get(0)?, mailbox: r.get(1)?, uidvalidity: r.get(2)?, uid: r.get(3)?, message_id: r.get(4)?, size: r.get(5)? })
        })?;
        for row in rows {
            let m = row?;
            if is(&id_of(&m.account, &m.mailbox, m.uidvalidity, m.uid)) {
                return Ok(Some(m));
            }
        }
        Ok(None)
    }

    /// The indexed messages of a mailbox that are not under `uidvalidity`.
    pub fn old_messages(&self, account: &str, mailbox: &str, uidvalidity: u32) -> rusqlite::Result<Vec<Known>> {
        let mut st = self.conn.prepare(
            "SELECT uidvalidity, uid, message_id, internal_date, size FROM messages WHERE account=?1 AND mailbox=?2 AND uidvalidity<>?3",
        )?;
        let rows = st.query_map(params![account, mailbox, uidvalidity], |r| {
            Ok(Known { uidvalidity: r.get(0)?, uid: r.get(1)?, message_id: r.get(2)?, internal_date: r.get(3)?, size: r.get(4)? })
        })?;
        rows.collect()
    }

    /// Whether the person has written to this address at least once.
    pub fn written_to(&self, account: &str, address: &str) -> rusqlite::Result<bool> {
        let n: Option<i64> = self
            .conn
            .query_row("SELECT times_written FROM correspondents WHERE account=?1 AND address=?2", params![account, address], |r| r.get(0))
            .optional()?;
        Ok(n.unwrap_or(0) > 0) // no row is "never written to"; a read error is returned above
    }

    /// The oldest pending signals. A row that cannot be read or parsed is an error for the call.
    pub fn pending(&self, limit: usize) -> rusqlite::Result<Vec<serde_json::Value>> {
        let mut st = self.conn.prepare("SELECT signal FROM pending_signals ORDER BY created_at, rowid LIMIT ?1")?;
        let rows = st.query_map([limit as i64], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let text = row?;
            out.push(serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))?);
        }
        Ok(out)
    }

    pub fn ack(&self, identities: &[String]) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for id in identities {
            n += tx.execute("DELETE FROM pending_signals WHERE id=?1", [id])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// When the account was last read well and the last error, if there is a row for it.
    pub fn status(&self, account: &str) -> rusqlite::Result<(Option<i64>, Option<String>)> {
        let row = self
            .conn
            .query_row("SELECT last_sync, last_error FROM status WHERE account=?1", [account], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.unwrap_or((None, None))) // no row: never synced; a read error is returned above
    }

    /// Record how a sync of this account went, for the generation that started it. One statement
    /// that writes only while the adapter is on and still in that generation, so a sync that
    /// outlived a reset cannot leave its result in the new one. `last_sync` is the last sync that
    /// went well: an error never sets it, on the first row or a later one. Best effort: a status
    /// that cannot be written must not fail or undo a sync.
    pub fn set_status(&self, account: &str, when: i64, error: Option<&str>, generation: i64) {
        let _ = self.conn.execute(
            "INSERT INTO status (account, last_sync, last_error)
             SELECT ?1, CASE WHEN ?3 IS NULL THEN ?2 END, ?3
              WHERE (SELECT value FROM settings WHERE key='enabled') = '1'
                AND COALESCE((SELECT value FROM settings WHERE key='generation'), '0') = ?4
             ON CONFLICT(account) DO UPDATE SET last_error=?3, last_sync=CASE WHEN ?3 IS NULL THEN ?2 ELSE last_sync END",
            params![account, when, error, generation.to_string()],
        );
    }

    #[cfg(test)]
    pub fn count(&self, table: &str) -> i64 {
        self.conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }
}

/// Writes of one sync, applied together. Every write goes through [`tick`] so a test can fail the
/// transaction between any two of them.
pub struct Writes<'a> {
    tx: rusqlite::Transaction<'a>,
    fault: &'a Cell<i64>,
}

impl Db {
    pub fn begin(&self) -> rusqlite::Result<Writes<'_>> {
        Ok(Writes { tx: rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?, fault: &self.fault })
    }
}

impl Writes<'_> {
    /// On, and in which generation, read inside the write transaction so a switch-off cannot
    /// interleave with the writes. A read error is an error, never a default.
    pub fn state(&self) -> rusqlite::Result<(bool, i64)> {
        self.tx.query_row(
            "SELECT COALESCE((SELECT value FROM settings WHERE key='enabled'), '0'),
                    COALESCE((SELECT value FROM settings WHERE key='generation'), '0')",
            [],
            |r| {
                let generation: String = r.get(1)?;
                let generation = generation.parse().map_err(|_| rusqlite::Error::InvalidQuery)?;
                Ok((r.get::<_, String>(0)? == "1", generation))
            },
        )
    }

    pub fn commit(self) -> rusqlite::Result<()> {
        self.tx.commit()
    }

    pub fn message(&self, m: &MessageRow) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "INSERT OR IGNORE INTO messages VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                NAMESPACE, m.account, m.mailbox, m.uidvalidity, m.uid, m.message_id, m.thread_key, m.from,
                m.to.join("\n"), m.subject, m.internal_date, m.size, m.flags, m.authenticated, m.list_mail, m.has_attachments
            ],
        )?;
        Ok(())
    }

    /// An old message under a new number.
    pub fn renumber(&self, account: &str, mailbox: &str, old: &Known, uidvalidity: u32, uid: u32) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "UPDATE messages SET uidvalidity=?1, uid=?2 WHERE namespace=?3 AND account=?4 AND mailbox=?5 AND uidvalidity=?6 AND uid=?7",
            params![uidvalidity, uid, NAMESPACE, account, mailbox, old.uidvalidity, old.uid],
        )?;
        Ok(())
    }

    pub fn purge_old(&self, account: &str, mailbox: &str, uidvalidity: u32) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute("DELETE FROM messages WHERE account=?1 AND mailbox=?2 AND uidvalidity<>?3", params![account, mailbox, uidvalidity])?;
        Ok(())
    }

    pub fn wrote_to(&self, account: &str, address: &str, when: i64) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "INSERT INTO correspondents (account, address, times_written, last_written) VALUES (?1,?2,1,?3)
             ON CONFLICT(account, address) DO UPDATE SET times_written=times_written+1, last_written=MAX(COALESCE(last_written,0), ?3)",
            params![account, address, when],
        )?;
        Ok(())
    }

    pub fn received_from(&self, account: &str, address: &str, when: i64) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "INSERT INTO correspondents (account, address, times_written, last_received) VALUES (?1,?2,0,?3)
             ON CONFLICT(account, address) DO UPDATE SET last_received=MAX(COALESCE(last_received,0), ?3)",
            params![account, address, when],
        )?;
        Ok(())
    }

    pub fn signal(&self, account: &str, mailbox: &str, uidvalidity: u32, uid: u32, signal: &serde_json::Value, now: i64) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "INSERT OR IGNORE INTO pending_signals VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![id_of(account, mailbox, uidvalidity, uid), NAMESPACE, account, mailbox, uidvalidity, uid, signal.to_string(), now],
        )?;
        Ok(())
    }

    pub fn cursor(&self, account: &str, mailbox: &str, c: &Cursor) -> rusqlite::Result<()> {
        tick(self.fault)?;
        self.tx.execute(
            "INSERT OR REPLACE INTO cursors VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![account, mailbox, c.uidvalidity, c.last_uid, c.reconcile_below, c.reconciled, c.horizon, c.unreconciled as i64],
        )?;
        Ok(())
    }
}

#[cfg(test)]
impl Db {
    /// Rows across the four tables the switch clears.
    pub fn state_rows(&self) -> i64 {
        ["messages", "correspondents", "pending_signals", "cursors"].iter().map(|t| self.count(t)).sum()
    }
}
