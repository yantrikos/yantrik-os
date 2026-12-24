//! What is told of a judged mail, and how much of it in a day (#1828, design 4.4's notice budget).
//!
//! **The rule: a mail that was judged to matter has either been shown, or is counted on something the person
//! can open.** So:
//!
//! - Each piece of news is a row in `mail_news` **before** anything is posted. It is *reserved* before the
//!   outcome is written ([`Day::reserve`]) and made *unposted* after ([`Day::made`]); a crash between the two is
//!   settled when the next turn opens ([`Day::open`]), by what the evidence says. It is *posted* only when the
//!   service answered stored or duplicate ([`delivered`]). `turn` hands out what is unposted again, also after
//!   a restart, a full courier or a service that was down.
//! - Each piece of news is its own card, `mail:<thread>-<n>`, in the place of the one before: a second mail of
//!   a thread shows, the same day and later, also after the first card was pressed or dismissed. It counts
//!   against the day's limit like any card.
//! - The limits are counted in the database, so a restart keeps them: **8 cards a day from people the person
//!   writes to, 3 a day from everyone else.** What is over, what could not be judged (`plain`) and a card the
//!   service refused go into **one** card a day, updated in place, that says "Open Email to see them". At its
//!   foot is how many were let go in silence today, and, once a day, that no model at home may read the mail.
//!
//! The entry in "For you" is made by `judge::apply` whatever is told here: a limit is a limit on cards.
//! Nothing in this file is a word of a mail: the sentences are made by plain code from a closed list, and from
//! counts.

use std::collections::HashMap;

use chrono::{Local, TimeZone};
use rusqlite::{params, Connection};
use yantrik_brain::ingest::Sender;
use yantrik_brain::judge::{let_go, Notice, Waiting};

/// Cards a day from people the person writes to, and from everyone else.
pub const CAP_KNOWN: i64 = 8;
pub const CAP_OTHER: i64 = 3;
/// How long a card that was handed out is left on its way before it is handed out again.
pub const RESEND_SECS: f64 = 30.0;

/// What the shell posts. Titles and sentences are made by plain code from a closed list (`judge::decide`) and
/// from counts: no word of a mail is in them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The `n`th piece of news of a thread. `id` is the card's id (`mail:<thread>-<n>`), so a repeat is the
    /// same card; `supersedes` is the one before it. `thread` is a hash of the entry's key ([`card_key`]).
    /// `entry` is the agenda entry the card's buttons write to.
    Card { id: String, supersedes: Option<String>, thread: String, n: u32, entry: i64, title: String, why: String, interrupt: bool },
    /// The day's one summary card. `id` is new each time its words change, and `supersedes` is the id it takes
    /// the place of.
    More { id: String, supersedes: Option<String>, title: String, body: String },
}

impl Told {
    /// The id the service files it under: what [`delivered`] is told.
    pub fn id(&self) -> &str {
        match self {
            Told::Card { id, .. } | Told::More { id, .. } => id,
        }
    }
}

/// What the service said to a post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Stored, or already held: it is posted.
    Stored,
    /// Refused for good: it will never be taken, so what it said is counted in the day's summary instead.
    Refused,
}

/// The person's day of `now`: its name, and when it began (unix seconds). The local day, as the person has it.
pub fn day_of(now: f64) -> (String, f64) {
    let t = Local.timestamp_opt(now as i64, 0).single().unwrap_or_else(|| Local.timestamp_opt(0, 0).unwrap());
    let start = t.date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(now - 86_400.0, |d| d.timestamp() as f64);
    (t.format("%Y-%m-%d").to_string(), start)
}

/// `state`: -1 reserved (the outcome is not yet written), 0 unposted, 1 posted (or nothing to post), 2 replaced
/// by newer news before it was posted. `kind`: `card`, `over` (over the day's limit, or a card the service
/// refused), `plain` (it could not be judged). Nothing here is a word of a mail: the sentences are made by plain
/// code from a closed list.
const TABLES: &str = "CREATE TABLE IF NOT EXISTS mail_news (\
        id INTEGER PRIMARY KEY AUTOINCREMENT, day TEXT NOT NULL, entry INTEGER NOT NULL, thread TEXT NOT NULL, n INTEGER NOT NULL, \
        namespace TEXT NOT NULL, identity TEXT NOT NULL, kind TEXT NOT NULL, lane TEXT NOT NULL, \
        title TEXT NOT NULL, why TEXT NOT NULL, interrupt INTEGER NOT NULL, state INTEGER NOT NULL); \
     CREATE UNIQUE INDEX IF NOT EXISTS mail_news_card ON mail_news (thread, n) WHERE kind = 'card'; \
     CREATE TABLE IF NOT EXISTS mail_more (day TEXT PRIMARY KEY, said_more INTEGER NOT NULL DEFAULT 0, said_silent INTEGER NOT NULL DEFAULT 0, \
        said_nomodel INTEGER NOT NULL DEFAULT 0, nomodel INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0, \
        posted_rev INTEGER NOT NULL DEFAULT 0, title TEXT NOT NULL DEFAULT '', body TEXT NOT NULL DEFAULT '')";

/// The Off switch took what the person never saw: the judge's own rows go with it.
pub fn clear(conn: &Connection) {
    if conn.execute_batch(TABLES).is_ok() {
        let _ = conn.execute_batch("DELETE FROM mail_news; DELETE FROM mail_more");
    }
}

/// One turn's work on a day's counts.
pub(super) struct Day {
    name: String,
    start: f64,
    ok: bool,
}

impl Day {
    pub(super) fn open(conn: &Connection, now: f64) -> Day {
        let (name, start) = day_of(now);
        let ok = conn.execute_batch(TABLES).is_ok();
        let day = Day { name, start, ok };
        if ok {
            day.settle_reserved(conn);
        }
        day
    }

    /// News reserved by a turn that did not finish: if the outcome was written it is real, else it never was.
    fn settle_reserved(&self, conn: &Connection) {
        let Ok(mut st) = conn.prepare("SELECT id, namespace, identity FROM mail_news WHERE state = -1") else { return };
        let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) else { return };
        let stale: Vec<(i64, String, String)> = rows.flatten().collect();
        drop(st);
        for (row, namespace, identity) in stale {
            let judged: Option<String> = conn
                .query_row("SELECT judged FROM agenda_evidence WHERE namespace = ?1 AND identity = ?2", params![namespace, identity], |r| r.get(0))
                .ok()
                .flatten();
            if judged.as_deref() == Some("notice") {
                self.made(conn, row);
            } else {
                let _ = conn.execute("DELETE FROM mail_news WHERE id = ?1", [row]);
            }
        }
    }

    /// A notice is about to be written for `w`: write down what will be told of it, so that it cannot be lost
    /// between the outcome and the person. `None` when it cannot be written down (then the outcome is not
    /// written either: it is judged again at the next turn).
    pub(super) fn reserve(&self, conn: &Connection, w: &Waiting, n: &Notice) -> Option<i64> {
        if !self.ok {
            return None;
        }
        let (entry, thread) = entry_of(conn, w).map(|(e, s)| (e, card_key(&s)))?;
        let (lane, cap) = if w.facts.sender == Sender::Known { ("known", CAP_KNOWN) } else { ("other", CAP_OTHER) };
        let (kind, nth) = if n.plain {
            ("plain", 0)
        } else {
            let used: i64 = conn
                .query_row("SELECT COUNT(*) FROM mail_news WHERE day = ?1 AND lane = ?2 AND kind = 'card'", params![self.name, lane], |r| r.get(0))
                .unwrap_or(cap);
            if used >= cap {
                ("over", 0)
            } else {
                let last: i64 = conn.query_row("SELECT COALESCE(MAX(n), 0) FROM mail_news WHERE thread = ?1 AND kind = 'card'", [&thread], |r| r.get(0)).ok()?;
                ("card", last + 1)
            }
        };
        conn.execute(
            "INSERT INTO mail_news (day, entry, thread, n, namespace, identity, kind, lane, title, why, interrupt, state) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, -1)",
            params![self.name, entry, thread, nth, w.namespace, w.identity, kind, lane, n.title, n.why, n.may_interrupt],
        )
        .ok()?;
        Some(conn.last_insert_rowid())
    }

    /// The outcome was written: the news is real. A card is unposted; it takes the place of the one before it,
    /// which, if it was never posted, never will be.
    pub(super) fn made(&self, conn: &Connection, row: i64) {
        let info: Option<(String, String, i64)> =
            conn.query_row("SELECT kind, thread, n FROM mail_news WHERE id = ?1", [row], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok();
        let Some((kind, thread, n)) = info else { return };
        if kind == "card" {
            let _ = conn.execute("UPDATE mail_news SET state = 0 WHERE id = ?1", [row]);
            let _ = conn.execute("UPDATE mail_news SET state = 2 WHERE thread = ?1 AND kind = 'card' AND n < ?2 AND state = 0", params![thread, n]);
        } else {
            let _ = conn.execute("UPDATE mail_news SET state = 1 WHERE id = ?1", [row]);
        }
    }

    /// The outcome was not written (judged already, or the person has the thread put away): there is no news.
    pub(super) fn unmade(&self, conn: &Connection, row: i64) {
        let _ = conn.execute("DELETE FROM mail_news WHERE id = ?1 AND state = -1", [row]);
    }

    /// What to post now: the day's summary if its words changed, and everything that is unposted and not on its
    /// way. `nomodel`: how many mails wait unread because no model at home may read them, when that is so.
    pub(super) fn finish(self, conn: &Connection, handed: &mut HashMap<String, f64>, now: f64, nomodel: Option<i64>) -> Vec<Told> {
        if !self.ok {
            return Vec::new();
        }
        let _ = conn.execute("INSERT OR IGNORE INTO mail_more (day) VALUES (?1)", [&self.name]);
        // Said once a day, whatever grows after.
        if let Some(n) = nomodel.filter(|n| *n > 0) {
            let _ = conn.execute("UPDATE mail_more SET nomodel = ?2 WHERE day = ?1 AND nomodel = 0", params![self.name, n]);
        }
        let count = |kind: &str| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM mail_news WHERE day = ?1 AND kind = ?2 AND state >= 0", params![self.name, kind], |r| r.get(0)).unwrap_or(0)
        };
        let (plain, over) = (count("plain"), count("over"));
        let silent = let_go(conn, self.start).unwrap_or(0) as i64;
        let (said_more, said_silent, said_nomodel, nomodel, rev) = conn
            .query_row("SELECT said_more, said_silent, said_nomodel, nomodel, rev FROM mail_more WHERE day = ?1", [&self.name], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))
            })
            .unwrap_or((0, 0, 0, 0, 0));
        let more = plain + over;
        if more + silent + nomodel > 0 && (more, silent, nomodel) != (said_more, said_silent, said_nomodel) {
            let (title, body) = words(plain, over, silent, nomodel);
            let _ = conn.execute(
                "UPDATE mail_more SET said_more = ?2, said_silent = ?3, said_nomodel = ?4, rev = ?5, title = ?6, body = ?7 WHERE day = ?1",
                params![self.name, more, silent, nomodel, rev + 1, title, body],
            );
        }
        let mut told = Vec::new();
        let due = |handed: &mut HashMap<String, f64>, id: &str| -> bool {
            if handed.get(id).is_some_and(|at| (now - at).abs() < RESEND_SECS) {
                return false;
            }
            handed.insert(id.to_string(), now);
            true
        };
        if let Ok(mut st) = conn.prepare("SELECT entry, thread, n, title, why, interrupt FROM mail_news WHERE kind = 'card' AND state = 0 ORDER BY id") {
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, bool>(5)?)));
            for (entry, thread, n, title, why, interrupt) in rows.into_iter().flatten().flatten() {
                let id = card_id(&thread, n);
                if due(handed, &id) {
                    let supersedes = (n > 1).then(|| card_id(&thread, n - 1));
                    told.push(Told::Card { id, supersedes, thread, n: n as u32, entry, title, why, interrupt });
                }
            }
        }
        // Every day's last version that was not posted, the oldest day first: the person has the latest words.
        if let Ok(mut st) = conn.prepare("SELECT day, rev, title, body FROM mail_more WHERE rev > posted_rev ORDER BY day") {
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)));
            for (day, rev, title, body) in rows.into_iter().flatten().flatten() {
                let id = summary_id(&day, rev);
                if due(handed, &id) {
                    told.push(Told::More { id, supersedes: (rev > 1).then(|| summary_id(&day, rev - 1)), title, body });
                }
            }
        }
        told
    }
}

/// The service answered a post of `id`. Stored: it is posted, and is not handed out again. Refused: it will
/// never be taken, so a card is counted in the day's summary instead and a summary is not tried again as it is.
pub(super) fn delivered(conn: &Connection, id: &str, how: Delivery) {
    if let Some(rest) = id.strip_prefix(MAIL_SUMMARY) {
        // `mailmore-<day>-<rev>`, the day being `YYYY-MM-DD`.
        let Some((day, rev)) = rest.rsplit_once('-') else { return };
        let Ok(rev) = rev.parse::<i64>() else { return };
        let _ = conn.execute("UPDATE mail_more SET posted_rev = MAX(posted_rev, ?2) WHERE day = ?1", params![day, rev]);
        return;
    }
    let Some(thread) = thread_of(id.strip_prefix(MAIL_CARD).unwrap_or("")) else { return };
    let n: i64 = id.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let _ = match how {
        Delivery::Stored => conn.execute("UPDATE mail_news SET state = 1 WHERE thread = ?1 AND n = ?2 AND kind = 'card' AND state = 0", params![thread, n]),
        Delivery::Refused => conn.execute("UPDATE mail_news SET kind = 'over', n = 0, state = 1 WHERE thread = ?1 AND n = ?2 AND kind = 'card' AND state = 0", params![thread, n]),
    };
}

/// The start of a card's id, and of the summary's.
pub const MAIL_CARD: &str = "mail:";
pub const MAIL_SUMMARY: &str = "mailmore-";

/// The card's id: `mail:<thread>-<n>`.
pub fn card_id(thread: &str, n: i64) -> String {
    format!("{MAIL_CARD}{thread}-{n}")
}

/// The thread a card's id is about: what follows `mail:` is `<thread>-<n>`, a thread being the 32 hex digits of
/// [`card_key`] and `n` a number. `None` for anything else, so a press on a notice that is not ours writes nothing.
pub fn thread_of(rest: &str) -> Option<String> {
    let (thread, n) = rest.rsplit_once('-')?;
    let plain_thread = thread.len() == 32 && thread.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (plain_thread && !n.is_empty() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit())).then(|| thread.to_string())
}

/// What the card's id is made from: the entry's key, hashed. The key holds a namespace, which has characters a
/// notice id may not; the hash is the same for the same thread, so a repeat is the same card.
pub fn card_key(source_id: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(source_id.as_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect()
}

fn summary_id(day: &str, rev: i64) -> String {
    format!("{MAIL_SUMMARY}{day}-{rev}")
}

fn mails(n: i64) -> String {
    if n == 1 { "1 mail".to_string() } else { format!("{n} mails") }
}

/// The summary card's words: counts and fixed sentences, nothing of any mail. It says where to go: the card's
/// own button, "Open Email".
fn words(plain: i64, over: i64, silent: i64, nomodel: i64) -> (String, String) {
    let more = plain + over;
    if more == 0 && nomodel == 0 {
        return (format!("{} let go in silence today", mails(silent)), "Mailing lists, and mail that asks nothing of you.".to_string());
    }
    let title = if more > 0 {
        // "4 more mails I could not judge" when that is all of them; "6 more mails" when some were only over the day's limit.
        let n = if more == 1 { "1 more mail".to_string() } else { format!("{more} more mails") };
        if over == 0 && nomodel == 0 { format!("{n} I could not judge") } else { n }
    } else {
        let new = if nomodel == 1 { "1 new mail".to_string() } else { format!("{nomodel} new mails") };
        format!("{new} not read")
    };
    let mut body = String::new();
    if nomodel > 0 {
        let new = if nomodel == 1 { "1 new mail".to_string() } else { format!("{nomodel} new mails") };
        body.push_str(&format!("{new}. No model at home may read them."));
    }
    if !body.is_empty() {
        body.push(' ');
    }
    body.push_str("Open Email to see them.");
    if silent > 0 {
        body.push_str(&format!(" {} let go in silence today.", mails(silent)));
    }
    (title, body)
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
