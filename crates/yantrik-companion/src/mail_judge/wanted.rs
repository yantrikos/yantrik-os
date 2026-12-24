//! What should show of the person's mail now: a pure read of the agenda (#1828, round 3).
//!
//! **One truth.** The agenda says what matters (`mail_told`, one row per judged mail, written in the same
//! transaction as its judgement, and what the person did to its thread). [`plan`] says, from those rows alone,
//! what should show; [`wanted`] reads them and calls it. Nothing about cards is written anywhere else, so there is
//! no second ledger to split from the first: a crash, a midnight, a clock set back or the switch can change
//! what is asked, never what is true.
//!
//! - One card per thread with news the person has not dealt with. It says the newest by arrival, and "And 1 more"
//!   when an older one was not dealt with either.
//! - The limits: **8 cards a day from people the person writes to, 3 a day from everyone else**, by the day the
//!   mail came, in order of arrival. A thread that had its card that day keeps its place, whatever the person did
//!   with it, so waving a card away does not let the next one in. At most [`MAX_CARDS`] show at once.
//! - Everything else that matters, what could not be judged, the new mails in threads the person put away, and
//!   the mails no model at home may read go into **one** summary, with how many were let go in silence today.
//! - [`Card::rev`] is a hash of what the card says and of the mails it stands for, with the switch's generation:
//!   the same rev is the same card, another rev takes its place.
//!
//! Nothing here is a word of a mail: the sentences were made by plain code from a closed list, and counts.

use std::collections::BTreeMap;

use chrono::{Local, TimeZone};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use yantrik_brain::judge::told::{self, Row};
use yantrik_brain::judge::let_go;

/// Cards a day from people the person writes to, and from everyone else.
pub const CAP_KNOWN: usize = 8;
pub const CAP_OTHER: usize = 3;
/// The most cards showing at once, whatever the days: the rest are counted in the summary.
pub const MAX_CARDS: usize = 24;

/// The start of a card's id, and of the summary's.
pub const MAIL_CARD: &str = "mail:";
pub const MAIL_SUMMARY: &str = "mailmore-";

/// One card that should show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The thread: [`card_key`] of the agenda entry's key. The card's buttons write to that entry.
    pub thread: String,
    /// A hash of what it says and of the mails it stands for.
    pub rev: String,
    pub title: String,
    pub why: String,
    pub interrupt: bool,
}

/// The one summary that should show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct More {
    pub rev: String,
    pub title: String,
    pub body: String,
}

/// What should show now: the whole set, always.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub cards: Vec<Card>,
    pub more: Option<More>,
}

impl Card {
    /// The id the service files it under.
    pub fn id(&self) -> String {
        format!("{MAIL_CARD}{}-{}", self.thread, self.rev)
    }
}

impl More {
    pub fn id(&self) -> String {
        format!("{MAIL_SUMMARY}{}", self.rev)
    }
}

impl Wanted {
    /// The ids of everything that should show, sorted: what the service must hold, and what it answers with.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.cards.iter().map(Card::id).chain(self.more.iter().map(More::id)).collect();
        ids.sort();
        ids
    }
}

/// What the rows cannot say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// New mails in threads the person put away.
    pub put_away: i64,
    /// Let go in silence today.
    pub silent: i64,
    /// Waiting unread because no model at home may read them.
    pub unread: i64,
}

/// The person's day of `now`: its name, and when it began (unix seconds). The local day, as the person has it.
pub fn day_of(now: f64) -> (String, f64) {
    let t = Local.timestamp_opt(now as i64, 0).single().unwrap_or_else(|| Local.timestamp_opt(0, 0).unwrap());
    let start = t.date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(now - 86_400.0, |d| d.timestamp() as f64);
    (t.format("%Y-%m-%d").to_string(), start)
}

/// What should show now, read from the agenda. `generation` is the switch's (the run); `no_model` that no model
/// at home may read mail (what the last pass found). A pure read: nothing is written.
pub fn wanted(conn: &Connection, now: f64, generation: u64, no_model: bool) -> Wanted {
    let rows = told::rows(conn, now);
    let (day, start) = day_of(now);
    let unread = if no_model { yantrik_brain::judge::waiting(conn, now, 100_000).map_or(0, |w| w.len() as i64) } else { 0 };
    let counts = Counts { put_away: told::put_away(conn, now), silent: let_go(conn, start).unwrap_or(0) as i64, unread };
    plan(&rows, counts, generation, &day)
}

/// What should show, from the rows and the counts alone. `today` names the person's day.
pub fn plan(rows: &[Row], counts: Counts, generation: u64, today: &str) -> Wanted {
    // The places of the day: in order of arrival, a thread takes the next place of its day and lane the first
    // time it has a card-worthy mail there, dealt with or not.
    let mut places: BTreeMap<(String, bool), Vec<&str>> = BTreeMap::new();
    let mut ordered: Vec<&Row> = rows.iter().collect();
    ordered.sort_by(|a, b| (a.at, &a.identity).cmp(&(b.at, &b.identity)));
    for r in ordered.iter().filter(|r| !r.plain) {
        let day = places.entry((day_of(r.at as f64).0, r.known)).or_default();
        if !day.contains(&r.thread.as_str()) {
            day.push(&r.thread);
        }
    }
    let within = |r: &Row| {
        let cap = if r.known { CAP_KNOWN } else { CAP_OTHER };
        places.get(&(day_of(r.at as f64).0, r.known)).and_then(|d| d.iter().position(|t| *t == r.thread)).is_some_and(|p| p < cap)
    };
    // Per thread: what the person has not dealt with.
    let mut by_thread: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for r in ordered.iter().filter(|r| !r.dealt && !r.hidden) {
        by_thread.entry(r.thread.as_str()).or_default().push(r);
    }
    let (mut over, mut plain) = (0i64, 0i64);
    let mut shown: Vec<(&Row, Vec<&Row>, &str)> = Vec::new();
    for (thread, news) in &by_thread {
        plain += news.iter().filter(|r| r.plain).count() as i64;
        let asks: Vec<&Row> = news.iter().copied().filter(|r| !r.plain).collect();
        let Some(newest) = asks.last().copied() else { continue };
        if within(newest) {
            shown.push((newest, asks, thread));
        } else {
            over += asks.len() as i64;
        }
    }
    // The newest first; what does not fit is counted.
    shown.sort_by(|a, b| (b.0.at, &b.0.identity).cmp(&(a.0.at, &a.0.identity)));
    for (_, asks, _) in shown.drain(MAX_CARDS.min(shown.len())..) {
        over += asks.len() as i64;
    }
    let cards = shown
        .iter()
        .map(|(newest, asks, thread)| {
            let more = asks.len() - 1;
            let why = match more {
                0 => newest.why.clone(),
                1 => format!("{} And 1 more mail in this thread.", newest.why),
                n => format!("{} And {n} more mails in this thread.", newest.why),
            };
            let mut ids: Vec<&str> = asks.iter().map(|r| r.identity.as_str()).collect();
            ids.sort_unstable();
            let rev = hash(&[&generation.to_string(), "card", thread, &newest.title, &why, &newest.interrupt.to_string(), &ids.join(",")]);
            Card { thread: card_key(thread), rev, title: newest.title.clone(), why, interrupt: newest.interrupt }
        })
        .collect();
    Wanted { cards, more: summary(plain, over, counts, generation, today) }
}

fn summary(plain: i64, over: i64, c: Counts, generation: u64, today: &str) -> Option<More> {
    if plain + over + c.put_away + c.unread + c.silent == 0 {
        return None;
    }
    let (title, body) = words(plain, over, c);
    // The foot (how many were let go today) is not part of what the card stands for: a card the person waved
    // away does not come back for each mail let go. Alone, it is the day's.
    let alone = if plain + over + c.put_away + c.unread == 0 { today } else { "" };
    let rev = hash(&[&generation.to_string(), "more", &plain.to_string(), &over.to_string(), &c.put_away.to_string(), &c.unread.to_string(), alone]);
    Some(More { rev, title, body })
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize()[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// What the card's id is made from: the entry's key, hashed. The key holds a namespace, which has characters a
/// notice id may not; the hash is the same for the same thread.
pub fn card_key(source_id: &str) -> String {
    Sha256::digest(source_id.as_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// The thread a card's id is about: what follows `mail:` is `<thread>-<rev>`, a thread being the 32 hex digits of
/// [`card_key`] and a rev up to 16 hex digits. `None` for anything else, so a press on a notice that is not ours
/// writes nothing.
pub fn thread_of(rest: &str) -> Option<String> {
    let (thread, rev) = rest.rsplit_once('-')?;
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (thread.len() == 32 && hex(thread) && !rev.is_empty() && rev.len() <= 16 && hex(rev)).then(|| thread.to_string())
}

fn mails(n: i64) -> String {
    if n == 1 { "1 mail".to_string() } else { format!("{n} mails") }
}

fn new_mails(n: i64) -> String {
    if n == 1 { "1 new mail".to_string() } else { format!("{n} new mails") }
}

/// The summary's words: counts and fixed sentences, nothing of any mail. It says where to go: the card's own
/// button, "Open Email".
fn words(plain: i64, over: i64, c: Counts) -> (String, String) {
    let more = plain + over;
    if more + c.put_away + c.unread == 0 {
        return (format!("{} let go in silence today", mails(c.silent)), "Mailing lists, and mail that asks nothing of you.".to_string());
    }
    let title = if more > 0 {
        // "4 more mails I could not judge" when that is all of them; "6 more mails" when some were only over the day's limit.
        let n = if more == 1 { "1 more mail".to_string() } else { format!("{more} more mails") };
        if over == 0 && c.put_away == 0 && c.unread == 0 { format!("{n} I could not judge") } else { n }
    } else if c.put_away > 0 {
        format!("{} in threads you put away", new_mails(c.put_away))
    } else {
        format!("{} not read", new_mails(c.unread))
    };
    let mut body: Vec<String> = Vec::new();
    if c.unread > 0 {
        body.push(format!("{}. No model at home may read them.", new_mails(c.unread)));
    }
    if c.put_away > 0 && more > 0 {
        body.push(format!("{} in threads you put away.", new_mails(c.put_away)));
    }
    body.push("Open Email to see them.".to_string());
    if c.silent > 0 {
        body.push(format!("{} let go in silence today.", mails(c.silent)));
    }
    (title, body.join(" "))
}

