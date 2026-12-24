//! The card of a mail that matters (#1828, slice I2).
//!
//! Plain code in the desktop's own service, built as [`crate::prepare_notice`] is: the shell's worker says what
//! it found (a sentence made from a closed list, and counts) and this makes the card and has the store grant its
//! attention through the same path as every other card, so quiet initiative, quiet hours and the day's two
//! interrupts apply. **Nothing here is a word of a mail:** the title and the reason were made by the judge's own
//! code from what a model picked out of a closed list.
//!
//! Two kinds, one method:
//!
//! - `card`: one piece of news, one card (`mail:<thread>-<n>`), so a repeat is the same card, and a second mail of
//!   a thread is the next one, in the place of the one before: it shows, whatever became of the first. It
//!   interrupts only when the judge said it may, and then only within the day's two.
//! - `withdraw`: the switch went off, so every card of mail still showing is taken away, the summary with them.
//! - `more`: the day's one summary ("4 more mails I could not judge"). It never interrupts. Each version takes
//!   the place of the one before (`supersedes`), so there is one card, not one each.
//!
//! What a mind may read of either is how many there are ([`crate::store`]'s redaction), never the words.

use chrono::{DateTime, Local, SecondsFormat, Utc};
use yantrik_ipc_contracts::notifications::notice::{MAX_NOTICE_ID, MAX_WHY};

use crate::store::Store;

/// What the cards are filed as, and the start of their ids.
const NAME: &str = "Yantrik";
pub const MAIL_CARD: &str = "mail:";
pub const MAIL_SUMMARY: &str = "mailmore-";
const MAX_THREAD: usize = 64;
/// The most news one thread may have: a bound on the number in a card's id.
pub const MAX_NEWS: u64 = 9_999;
/// How long a card is useful: a mail that was not looked at in this time is no longer news.
const USEFUL_DAYS: i64 = 3;

/// What the shell says it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ready {
    /// The `n`th piece of news of a thread: its own card, which takes the place of the one before (`n - 1`).
    Card { thread: String, n: u32, title: String, why: String, interrupt: bool },
    More { id: String, supersedes: Option<String>, title: String, body: String },
    /// The switch went off: every card of mail showing is taken away.
    Withdraw,
}

fn plain_id(s: &str, longest: usize) -> bool {
    !s.is_empty() && s.len() <= longest && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Ready {
    /// Read the shell's request. A fault here is the shell's, so it is refused, not retried.
    pub fn parse(params: &serde_json::Value) -> Result<Ready, String> {
        let text = |k: &str| params[k].as_str().unwrap_or_default().trim().to_string();
        if params["kind"].as_str() == Some("withdraw") {
            return Ok(Ready::Withdraw);
        }
        let (title, why) = (text("title"), text("why"));
        if title.is_empty() {
            return Err("`title` is needed".into());
        }
        match params["kind"].as_str() {
            Some("card") => {
                let thread = text("thread");
                if !plain_id(&thread, MAX_THREAD) {
                    return Err("`thread` is not a key the shell makes".into());
                }
                if why.is_empty() {
                    return Err("`why` is needed".into());
                }
                let n = params["n"].as_u64().filter(|n| (1..=MAX_NEWS).contains(n)).ok_or("`n` is the number of this news in its thread")? as u32;
                // Only the card before this one of the same thread is taken away.
                let before = (n > 1).then(|| card_id(&thread, n - 1));
                let said = Some(text("supersedes")).filter(|s| !s.is_empty());
                if said != before {
                    return Err("`supersedes` is the card before this one of the same thread, and nothing else".into());
                }
                Ok(Ready::Card { thread, n, title, why, interrupt: params["interrupt"].as_bool().unwrap_or(false) })
            }
            Some("more") => {
                let id = text("id");
                let supersedes = Some(text("supersedes")).filter(|s| !s.is_empty());
                if !id.starts_with(MAIL_SUMMARY) || !plain_id(&id, MAX_NOTICE_ID) {
                    return Err("`id` is not an id the shell makes".into());
                }
                if supersedes.as_deref().is_some_and(|s| !s.starts_with(MAIL_SUMMARY) || !plain_id(s, MAX_NOTICE_ID)) {
                    return Err("`supersedes` is not an id the shell makes".into());
                }
                Ok(Ready::More { id, supersedes, title, body: text("body") })
            }
            _ => Err("`kind` is `card` or `more`".into()),
        }
    }
}

/// Whether a notice id is one this file makes: a mail card or the day's summary.
pub fn is_mail_card(notice_id: &str) -> bool {
    notice_id.starts_with(MAIL_CARD) || notice_id.starts_with(MAIL_SUMMARY)
}

/// The card's id: one per piece of news, `mail:<thread>-<n>`.
pub fn card_id(thread: &str, n: u32) -> String {
    format!("{MAIL_CARD}{thread}-{n}")
}

/// Make the card for `ready` at `now`, and answer as the store does.
pub fn announce(store: &Store, ready: &Ready, now: DateTime<Local>) -> serde_json::Value {
    if matches!(ready, Ready::Withdraw) {
        return serde_json::json!({ "withdrawn": store.withdraw_mail() });
    }
    let useful_until = (now.with_timezone(&Utc) + chrono::Duration::days(USEFUL_DAYS)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let notice = match ready {
        Ready::Card { thread, n, title, why, interrupt } => {
            let mut card = serde_json::json!({
            "notice_id": card_id(thread, *n),
            "family": "discovery",
            "title": title,
            "why": why.chars().take(MAX_WHY).collect::<String>(),
            "attention": if *interrupt { "interrupt" } else { "inbox" },
            "action": { "kind": "open_email", "ref": "email", "label": "Open Email" },
            "useful_until": useful_until,
            });
            if *n > 1 {
                card["supersedes"] = card_id(thread, n - 1).into();
            }
            card
        }
        Ready::Withdraw => unreachable!("answered above"),
        Ready::More { id, supersedes, title, body } => {
            let mut n = serde_json::json!({
                "notice_id": id,
                "family": "discovery",
                "title": title,
                "body": body,
                "why": "The day's mail beyond what could be shown one by one. Open Email to see them.",
                "attention": "inbox",
                "action": { "kind": "open_email", "ref": "email", "label": "Open Email" },
                "useful_until": useful_until,
            });
            if let Some(s) = supersedes {
                n["supersedes"] = s.clone().into();
            }
            n
        }
    };
    store.add_os_notice_at(NAME, notice, now.with_timezone(&Utc))
}
