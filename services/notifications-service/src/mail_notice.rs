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

use chrono::{DateTime, Local, Utc};
use yantrik_ipc_contracts::notifications::notice::MAX_WHY;

use crate::store::Store;

const NAME: &str = "Yantrik";
pub const MAIL_CARD: &str = "mail:";
pub const MAIL_SUMMARY: &str = "mailmore-";
/// The most cards one set may hold: 24 that show, and the ones the person swept away, which take no place under
/// that cap (the shell counts them out) but are held, so that they are not made again.
pub const MAX_CARDS: usize = 48;
/// The mails that asked to interrupt which the service remembers.
const MAX_INTERRUPTED: usize = 2000;
const MAX_TITLE: usize = 160;
const MAX_BODY: usize = 400;

/// One card of the set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub thread: String,
    pub rev: String,
    pub title: String,
    pub why: String,
    pub interrupt: bool,
    /// A hash of the newest mail's identity: an interrupt is asked for once per mail, ever.
    pub mail: String,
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
    /// (generation, count): only grows. A set older than the newest the service took is refused.
    pub order: (u64, u64),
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
        let number = |v: &serde_json::Value, k: &str| v[k].as_u64().ok_or_else(|| format!("`order.{k}` is a number"));
        let order = (number(&params["order"], "generation")?, number(&params["order"], "count")?);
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
            let mail = text(c, "mail", 16)?;
            if !hex(&mail, 1, 16) {
                return Err("`mail` is a key the shell makes".into());
            }
            cards.push(Card { thread, rev, title: text(c, "title", MAX_TITLE)?, why: text(c, "why", MAX_WHY.max(MAX_BODY))?, interrupt: c["interrupt"].as_bool().unwrap_or(false), mail });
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
        Ok(Ready { order, cards, more })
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

/// Make what is showing equal to `ready` at `now`, and answer `{ held, swept, complete }`.
///
/// `complete` means the cards are what was asked **and the file is saved**: "done" means on disk. A set whose
/// order is older than the newest taken is refused (`refused: "older"`, with the `last` order), and nothing
/// changes. An interrupt is asked for once per mail, ever: a card whose newest mail has asked before is an
/// inbox card.
pub fn announce(store: &Store, ready: &Ready, now: DateTime<Local>) -> serde_json::Value {
    if let Some(why) = store.blocked() {
        let _ = why;
        return serde_json::json!({ "held": store.mail_ids(), "swept": store.mail_swept(), "complete": false });
    }
    {
        let mut state = store.lock();
        if ready.order < state.mail.order {
            let last = state.mail.order;
            drop(state);
            return serde_json::json!({ "held": store.mail_ids(), "swept": store.mail_swept(), "complete": false, "refused": "older", "last": [last.0, last.1] });
        }
        state.mail.order = ready.order;
    }
    let wanted = ready.ids();
    // What is not wanted goes first, so that the day's two interrupts are not spent beside cards that go.
    store.take_away_mail_except(&wanted);
    let held = store.mail_ids();
    let action = serde_json::json!({ "kind": "open_email", "ref": "email", "label": "Open Email" });
    for c in &ready.cards {
        let id = c.id();
        if held.contains(&id) {
            continue;
        }
        let first = c.interrupt && remember_interrupt(store, &c.mail);
        // No `useful_until`: a card leaves when the mails it stands for are three days old, by `wanted`, not on the
        // service's own clock.
        let card = serde_json::json!({
            "notice_id": id,
            "family": "discovery",
            "title": c.title,
            "why": c.why.chars().take(MAX_WHY).collect::<String>(),
            "attention": if first { "interrupt" } else { "inbox" },
            "action": action,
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
            });
            store.add_os_notice_at(NAME, card, now.with_timezone(&Utc));
        }
    }
    let mut held = store.mail_ids();
    held.sort();
    let mut want = wanted;
    want.sort();
    let saved = store.save().is_ok();
    serde_json::json!({ "held": held, "swept": store.mail_swept(), "complete": saved && held == want })
}

/// Note that the mail `key` asked to interrupt. False if it had asked before.
fn remember_interrupt(store: &Store, key: &str) -> bool {
    let mut state = store.lock();
    if state.mail.interrupted.iter().any(|k| k == key) {
        return false;
    }
    state.mail.interrupted.push(key.to_string());
    let over = state.mail.interrupted.len().saturating_sub(MAX_INTERRUPTED);
    state.mail.interrupted.drain(..over);
    true
}
