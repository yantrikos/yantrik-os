//! What is told of a judged mail, and how much of it in a day (#1828, design 4.4's notice budget).
//!
//! The limits are counted in the database, so a restart keeps them: **8 cards a day from people the person
//! writes to, 3 a day from everyone else.** What is over, and every plain notice ("there is mail"), goes into
//! **one** card a day, updated in place: "4 more mails I could not judge", "6 more mails". A stranger cannot
//! fill the panel. At the foot of that card, or alone when there is something to say, is how many were let go
//! in silence today.
//!
//! The entry in "For you" is made by `judge::apply` whatever is told here: a limit is a limit on cards, not on
//! what the person can find.

use chrono::{Local, TimeZone};
use rusqlite::{params, Connection};
use yantrik_brain::ingest::Sender;
use yantrik_brain::judge::{let_go, Notice, Waiting};

/// Cards a day from people the person writes to, and from everyone else.
pub const CAP_KNOWN: i64 = 8;
pub const CAP_OTHER: i64 = 3;

/// What the shell posts. Titles and sentences are made by plain code from a closed list (`judge::decide`) and
/// from counts: no word of a mail is in them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// A card for one thread. `thread` is a hash of the entry's key ([`card_key`]); the card's id is made from it, so a repeat
    /// is the same card. `entry` is the agenda entry the card's buttons write to.
    Card { thread: String, entry: i64, title: String, why: String, interrupt: bool },
    /// The day's one summary card. `id` is new each time its words change, and `supersedes` is the id it takes
    /// the place of.
    More { id: String, supersedes: Option<String>, title: String, body: String },
}

/// The person's day of `now`: its name, and when it began (unix seconds). The local day, as the person has it.
pub fn day_of(now: f64) -> (String, f64) {
    let t = Local.timestamp_opt(now as i64, 0).single().unwrap_or_else(|| Local.timestamp_opt(0, 0).unwrap());
    let start = t.date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(now - 86_400.0, |d| d.timestamp() as f64);
    (t.format("%Y-%m-%d").to_string(), start)
}

const TABLES: &str = "CREATE TABLE IF NOT EXISTS mail_card (day TEXT NOT NULL, entry INTEGER NOT NULL, lane TEXT NOT NULL, PRIMARY KEY (day, entry)); \
     CREATE TABLE IF NOT EXISTS mail_more (day TEXT PRIMARY KEY, plain INTEGER NOT NULL DEFAULT 0, over INTEGER NOT NULL DEFAULT 0, \
     said_more INTEGER NOT NULL DEFAULT 0, said_silent INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0)";

/// One turn's work on a day's counts.
pub(super) struct Day {
    name: String,
    start: f64,
    told: Vec<Told>,
    ok: bool,
}

impl Day {
    pub(super) fn open(conn: &Connection, now: f64) -> Day {
        let (name, start) = day_of(now);
        let ok = conn.execute_batch(TABLES).is_ok();
        Day { name, start, told: Vec::new(), ok }
    }

    /// A notice was written for `w`: a card for it, or a count in the day's summary.
    pub(super) fn notice(&mut self, conn: &Connection, w: &Waiting, n: &Notice) {
        if !self.ok {
            return;
        }
        let Some((entry, thread)) = entry_of(conn, w) else { return };
        let more = |conn: &Connection, column: &str| {
            let _ = conn.execute("INSERT OR IGNORE INTO mail_more (day) VALUES (?1)", [&self.name]);
            let _ = conn.execute(&format!("UPDATE mail_more SET {column} = {column} + 1 WHERE day = ?1"), [&self.name]);
        };
        if n.plain {
            more(conn, "plain");
            return;
        }
        // A thread that has its card today speaks through it: the same card, not a second.
        let carded: bool = conn
            .query_row("SELECT 1 FROM mail_card WHERE day = ?1 AND entry = ?2", params![self.name, entry], |_| Ok(true))
            .unwrap_or(false);
        if carded {
            return;
        }
        let (lane, cap) = if w.facts.sender == Sender::Known { ("known", CAP_KNOWN) } else { ("other", CAP_OTHER) };
        let used: i64 = conn.query_row("SELECT COUNT(*) FROM mail_card WHERE day = ?1 AND lane = ?2", params![self.name, lane], |r| r.get(0)).unwrap_or(cap);
        if used >= cap {
            more(conn, "over");
            return;
        }
        if conn.execute("INSERT INTO mail_card (day, entry, lane) VALUES (?1, ?2, ?3)", params![self.name, entry, lane]).is_err() {
            return;
        }
        self.told.push(Told::Card { thread: card_key(&thread), entry, title: n.title.clone(), why: n.why.to_string(), interrupt: n.may_interrupt });
    }

    /// The day's summary, if its words changed, and everything this turn has to post.
    pub(super) fn finish(mut self, conn: &Connection) -> Vec<Told> {
        if !self.ok {
            return self.told;
        }
        let silent = let_go(conn, self.start).unwrap_or(0) as i64;
        let (plain, over, said_more, said_silent, rev) = conn
            .query_row("SELECT plain, over, said_more, said_silent, rev FROM mail_more WHERE day = ?1", [&self.name], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))
            })
            .unwrap_or((0, 0, 0, 0, 0));
        let more = plain + over;
        if more + silent > 0 && (more, silent) != (said_more, said_silent) {
            let next = rev + 1;
            let supersedes = (rev > 0).then(|| summary_id(&self.name, rev));
            let (title, body) = words(plain, over, silent);
            let _ = conn.execute("INSERT OR IGNORE INTO mail_more (day) VALUES (?1)", [&self.name]);
            let _ = conn.execute(
                "UPDATE mail_more SET said_more = ?2, said_silent = ?3, rev = ?4 WHERE day = ?1",
                params![self.name, more, silent, next],
            );
            self.told.push(Told::More { id: summary_id(&self.name, next), supersedes, title, body });
        }
        self.told
    }
}

/// What the card's id is made from: the entry's key, hashed. The key holds a namespace, which has characters a
/// notice id may not; the hash is the same for the same thread, so a repeat is the same card.
pub fn card_key(source_id: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(source_id.as_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect()
}

fn summary_id(day: &str, rev: i64) -> String {
    format!("mailmore-{day}-{rev}")
}

fn mails(n: i64) -> String {
    if n == 1 { "1 mail".to_string() } else { format!("{n} mails") }
}

/// The summary card's words: counts and fixed sentences, nothing of any mail.
fn words(plain: i64, over: i64, silent: i64) -> (String, String) {
    let more = plain + over;
    if more == 0 {
        return (format!("{} let go in silence today", mails(silent)), "Mailing lists, and mail that asks nothing of you.".to_string());
    }
    // "4 more mails I could not judge" when that is all of them; "6 more mails" when some were only over the day's limit.
    let n = if more == 1 { "1 more mail".to_string() } else { format!("{more} more mails") };
    let title = if over == 0 { format!("{n} I could not judge") } else { n };
    let foot = if silent > 0 { format!(" {} let go in silence today.", mails(silent)) } else { String::new() };
    (title, format!("They are in For you.{foot}"))
}

/// The agenda entry a waiting mail belongs to, and its key.
fn entry_of(conn: &Connection, w: &Waiting) -> Option<(i64, String)> {
    conn.query_row(
        "SELECT a.id, a.source_id FROM agenda_evidence e JOIN agenda a ON a.source = e.source AND a.source_id = e.source_id \
         WHERE e.namespace = ?1 AND e.identity = ?2",
        params![w.namespace, w.identity],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .ok()
}

/// What the person did with a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// "Open Email": the person has it in hand now.
    Opened,
    /// "Not now".
    NotNow,
}

/// How long "Not now" keeps an entry out of the ranking: three days.
pub const DISMISS_HOLD_SECS: f64 = 3.0 * 86_400.0;

/// Write a press to the entry its card is for: `Opened` closes it as done, `NotNow` counts as waved away and
/// puts it out of the ranking for a while (`store::done`, `store::dismiss`, as `prepare_moment` does for its
/// own). `thread` is the card's key ([`card_key`]). True if an entry of a mail took it. Only a mail's entry is
/// ever touched, and an entry that is closed already takes nothing.
pub fn pressed(conn: &Connection, thread: &str, how: Pressed, now: f64) -> bool {
    use yantrik_brain::agenda::store;
    let Ok(mut st) = conn.prepare("SELECT id, source_id FROM agenda WHERE source = 'mail' AND is_open = 1") else { return false };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else { return false };
    let Some(id) = rows.flatten().find(|(_, s)| card_key(s) == thread).map(|(id, _)| id) else { return false };
    let wrote = match how {
        Pressed::Opened => store::done(conn, id, now),
        Pressed::NotNow => store::dismiss(conn, id, DISMISS_HOLD_SECS, now),
    };
    wrote.unwrap_or(false)
}
