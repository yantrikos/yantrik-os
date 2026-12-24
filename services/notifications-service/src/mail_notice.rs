//! The cards of a mail that matters (#1828, slice I2, round 3): **one call, the whole set.**
//!
//! Plain code in the desktop's own service, built as [`crate::prepare_notice`] is. The shell's worker says what
//! should show (`NOTICE_MAIL { kind: "set", cards, more }`: sentences made from a closed list, and counts) and
//! this makes what is showing equal to it, idempotently:
//!
//! - a card or summary whose id (`mail:<thread>-<rev>`, `mailmore-<rev>`) is already here is **left alone**, also
//!   when the person swept it away: the same rev is the same news;
//! - one that is not here is made, and its attention is granted through the same path as every other card, so
//!   quiet initiative, quiet hours and the day's two interrupts apply: **an interrupt is asked for once per rev**,
//!   because a new rev is a new id;
//! - every mail card of the OS that is not in the set is taken away, swept or not. **None is kept, and none goes
//!   to the archive.**
//!
//! It answers with the ids it now holds (`held`) and whether it could make all of them (`complete`), so the shell
//! sees whether the service has what it asked for. Nothing here is a word of a mail. What a mind may read of a
//! card is that there is one ([`crate::store`]'s redaction).

use chrono::{DateTime, Local, SecondsFormat, Utc};
use yantrik_ipc_contracts::notifications::notice::MAX_WHY;

use crate::store::Store;

const NAME: &str = "Yantrik";
pub const MAIL_CARD: &str = "mail:";
pub const MAIL_SUMMARY: &str = "mailmore-";
/// The most cards one set may hold.
pub const MAX_CARDS: usize = 24;
const MAX_TITLE: usize = 160;
const MAX_BODY: usize = 400;
/// How long a card is useful: a mail that was not looked at in this time is no longer news.
const USEFUL_DAYS: i64 = 3;

/// One card of the set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub thread: String,
    pub rev: String,
    pub title: String,
    pub why: String,
    pub interrupt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct More {
    pub rev: String,
    pub title: String,
    pub body: String,
}

/// What the shell says should show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub cards: Vec<Card>,
    pub more: Option<More>,
}

fn hex(s: &str, shortest: usize, longest: usize) -> bool {
    (shortest..=longest).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Card {
    pub fn id(&self) -> String {
        format!("{MAIL_CARD}{}-{}", self.thread, self.rev)
    }
}

impl More {
    pub fn id(&self) -> String {
        format!("{MAIL_SUMMARY}{}", self.rev)
    }
}

impl Ready {
    /// Read the shell's request. A fault here is the shell's, so it is refused, not retried.
    pub fn parse(params: &serde_json::Value) -> Result<Ready, String> {
        if params["kind"].as_str() != Some("set") {
            return Err("`kind` is `set`".into());
        }
        let text = |v: &serde_json::Value, k: &str, longest: usize| -> Result<String, String> {
            let t = v[k].as_str().unwrap_or_default().trim().to_string();
            if t.is_empty() || t.chars().count() > longest {
                return Err(format!("`{k}` is needed, and at most {longest} characters"));
            }
            Ok(t)
        };
        let list = params["cards"].as_array().ok_or("`cards` is a list")?;
        if list.len() > MAX_CARDS {
            return Err(format!("at most {MAX_CARDS} cards"));
        }
        let mut cards: Vec<Card> = Vec::new();
        for c in list {
            let (thread, rev) = (text(c, "thread", 32)?, text(c, "rev", 16)?);
            if !hex(&thread, 32, 32) || !hex(&rev, 1, 16) {
                return Err("`thread` and `rev` are keys the shell makes".into());
            }
            if cards.iter().any(|o| o.thread == thread) {
                return Err("one card to a thread".into());
            }
            cards.push(Card { thread, rev, title: text(c, "title", MAX_TITLE)?, why: text(c, "why", MAX_WHY.max(MAX_BODY))?, interrupt: c["interrupt"].as_bool().unwrap_or(false) });
        }
        let more = match &params["more"] {
            serde_json::Value::Null => None,
            m => {
                let rev = text(m, "rev", 16)?;
                if !hex(&rev, 1, 16) {
                    return Err("`rev` is a key the shell makes".into());
                }
                Some(More { rev, title: text(m, "title", MAX_TITLE)?, body: text(m, "body", MAX_BODY)? })
            }
        };
        Ok(Ready { cards, more })
    }

    /// The ids that should be showing.
    pub fn ids(&self) -> Vec<String> {
        self.cards.iter().map(Card::id).chain(self.more.iter().map(More::id)).collect()
    }
}

/// Whether a notice id is one this file makes: a mail card or the day's summary.
pub fn is_mail_card(notice_id: &str) -> bool {
    notice_id.starts_with(MAIL_CARD) || notice_id.starts_with(MAIL_SUMMARY)
}

/// Make what is showing equal to `ready` at `now`, and answer `{ held, complete }`.
pub fn announce(store: &Store, ready: &Ready, now: DateTime<Local>) -> serde_json::Value {
    let wanted = ready.ids();
    // What is not wanted goes first, so that the day's two interrupts are not spent beside cards that go.
    store.take_away_mail_except(&wanted);
    let held = store.mail_ids();
    let useful_until = (now.with_timezone(&Utc) + chrono::Duration::days(USEFUL_DAYS)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let action = serde_json::json!({ "kind": "open_email", "ref": "email", "label": "Open Email" });
    for c in &ready.cards {
        let id = c.id();
        if held.contains(&id) {
            continue;
        }
        let card = serde_json::json!({
            "notice_id": id,
            "family": "discovery",
            "title": c.title,
            "why": c.why.chars().take(MAX_WHY).collect::<String>(),
            "attention": if c.interrupt { "interrupt" } else { "inbox" },
            "action": action,
            "useful_until": useful_until,
        });
        store.add_os_notice_at(NAME, card, now.with_timezone(&Utc));
    }
    if let Some(m) = &ready.more {
        if !held.contains(&m.id()) {
            let card = serde_json::json!({
                "notice_id": m.id(),
                "family": "discovery",
                "title": m.title,
                "body": m.body,
                "why": "The mail beyond what could be shown one by one. Open Email to see it.",
                "attention": "inbox",
                "action": action,
                "useful_until": useful_until,
            });
            store.add_os_notice_at(NAME, card, now.with_timezone(&Utc));
        }
    }
    let mut held = store.mail_ids();
    held.sort();
    let mut want = wanted;
    want.sort();
    serde_json::json!({ "held": held, "complete": held == want })
}
