//! One account's sync: read headers through a [`MailSource`], decide, then write the index rows,
//! the correspondents, the signals and the cursors in one transaction (design 4.1). Nothing is
//! written until everything has been read, and a failed write rolls all of it back.

use yantrik_ipc_contracts::email::{MailAuth, MailSender, MailSignal};

use super::auth::{self, Auth};
use super::db::{Cursor, Db, Known, MessageRow};
use super::profiles::{self, Profile};
use super::source::{Header, MailSource};

pub const PER_CALL: u32 = 500;
pub const SENT_FIRST: u32 = 2000;
pub const SENT_DAYS: i64 = 365;
/// Newest INBOX headers indexed (without signals) on the first sync, so that a later UIDVALIDITY
/// change has something to match against instead of reading the whole mailbox as new.
pub const INBOX_FIRST: u32 = 200;
pub const REREAD: u32 = 500;
/// Headers read in a reconciliation without reaching known ground, before it is given up.
pub const RECONCILE_CAP: u32 = 5000;

/// What a sync knows about an account.
pub struct AccountView {
    pub id: String,
    /// The provider profile of the host the connection was opened to; none, no voucher.
    pub profile: Option<&'static Profile>,
}

impl AccountView {
    /// From the resolved account that opened the connection.
    pub fn of(a: &crate::accounts::Account) -> AccountView {
        AccountView { id: a.id.clone(), profile: profiles::for_host(&a.imap_server) }
    }
}

#[derive(Default, Debug)]
pub struct Report {
    pub new_signals: usize,
    pub more: bool,
    /// The switch was off when the writes were about to happen; nothing was written.
    pub disabled: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Inbox,
    Sent,
}

#[derive(Default)]
struct Plan {
    messages: Vec<MessageRow>,
    renumber: Vec<(String, Known, u32, u32)>,
    purge: Vec<(String, u32)>,
    wrote: Vec<(String, i64)>,
    received: Vec<(String, i64)>,
    signals: Vec<(String, u32, u32, serde_json::Value)>,
    cursors: Vec<(String, Cursor)>,
    more: bool,
}

fn row(acct: &AccountView, mailbox: &str, uv: u32, h: &Header, auth: Auth) -> MessageRow {
    MessageRow {
        account: acct.id.clone(),
        mailbox: mailbox.to_string(),
        uidvalidity: uv,
        uid: h.uid,
        message_id: h.message_id.clone(),
        thread_key: h.thread_key.clone(),
        from: h.from.clone(),
        to: h.to.clone(),
        subject: h.subject.clone(),
        internal_date: h.internal_date,
        size: h.size,
        flags: h.flags.clone(),
        authenticated: auth.as_str().to_string(),
        list_mail: h.list_mail,
        has_attachments: h.has_attachments,
    }
}

fn agree(old: &Known, h: &Header) -> u8 {
    (old.internal_date == h.internal_date) as u8
        + (old.size == h.size) as u8
        + (!h.message_id.is_empty() && old.message_id == h.message_id) as u8
}

pub fn sync_account(
    db: &Db,
    acct: &AccountView,
    own: &[String],
    src: &mut dyn MailSource,
    now: i64,
    generation: i64,
) -> Result<Report, String> {
    // Sent first, so a mail from someone the person has just written to for the first time is
    // judged with that mail counted.
    let mut mailboxes = Vec::new();
    if let Some(sent) = src.sent_mailbox()? {
        mailboxes.push((sent, Role::Sent));
    }
    mailboxes.push(("INBOX".to_string(), Role::Inbox));
    let mut plan = Plan::default();
    for (name, role) in &mailboxes {
        plan_mailbox(db, acct, own, src, now, name, *role, &mut plan)?;
    }
    let wrote = apply(db, acct, &plan, now, generation).map_err(|e| format!("could not write the index: {e}"))?;
    if !wrote {
        return Ok(Report { new_signals: 0, more: false, disabled: true });
    }
    Ok(Report { new_signals: plan.signals.len(), more: plan.more, disabled: false })
}

#[allow(clippy::too_many_arguments)]
fn plan_mailbox(
    db: &Db,
    acct: &AccountView,
    own: &[String],
    src: &mut dyn MailSource,
    now: i64,
    mailbox: &str,
    role: Role,
    plan: &mut Plan,
) -> Result<(), String> {
    let sel = src.select(mailbox)?;
    let uv = sel.uidvalidity;
    let server_last = sel.uid_next.saturating_sub(1);
    let cursor = db.cursor(&acct.id, mailbox).map_err(|e| e.to_string())?;
    let auth_of = |h: &Header| auth::authenticated(h, acct.profile);

    // What is read this call, and where the cursor goes. A rollover reads the newest REREAD; if
    // that does not reach known ground the mailbox is *reconciling*: the old rows stay and later
    // calls read below the lowest UID read, until nothing lies lower or the cap is reached.
    let (headers, signal_ok, reconcile, mut cur) = match cursor {
        None => {
            // First sync: the cursor goes to the end, and nothing is announced.
            let mut headers = match role {
                Role::Inbox => src.newest(INBOX_FIRST)?,
                Role::Sent => src.newest(SENT_FIRST)?,
            };
            if role == Role::Sent {
                headers.retain(|h| h.internal_date >= now - SENT_DAYS * 86_400);
            }
            // No headers read: the cursor is the server's own end.
            let last = headers.iter().map(|h| h.uid).max().unwrap_or(0).max(server_last);
            (headers, false, false, Cursor { uidvalidity: uv, last_uid: last, ..Cursor::default() })
        }
        Some(c) if c.uidvalidity == uv && server_last > c.last_uid => {
            // New mail above the cursor takes the ordinary path, reconciling or not: it never
            // overlaps what a reconciliation reads, which is all below the old end.
            let first = c.last_uid + 1;
            let end = server_last.min(first.saturating_add(PER_CALL - 1));
            let mut headers = src.uid_range(first, end)?;
            headers.retain(|h| h.uid >= first && h.uid <= end);
            headers.truncate(PER_CALL as usize);
            plan.more |= end < server_last || (c.reconcile_below > 1 && !c.unreconciled);
            (headers, true, false, Cursor { last_uid: end, ..c })
        }
        Some(c) if c.uidvalidity == uv && c.reconcile_below > 1 && !c.unreconciled => {
            let mut headers = src.before(c.reconcile_below, REREAD)?;
            headers.retain(|h| h.uid < c.reconcile_below);
            headers.truncate(REREAD as usize);
            (headers, true, true, c)
        }
        Some(c) if c.uidvalidity == uv => return Ok(()),
        Some(c) => {
            let headers = src.newest(REREAD)?;
            let last = headers.iter().map(|h| h.uid).max().unwrap_or(0).max(server_last);
            // A mail that matches nothing is new only if it is not older than what the index has
            // ever held: its oldest row, else the last good sync (kept from an earlier rollover
            // that is still reconciling).
            let held = db.old_messages(&acct.id, mailbox, uv).map_err(|e| e.to_string())?;
            let last_good = db.status(&acct.id).map_err(|e| e.to_string())?.0;
            // `now` only when the index holds nothing and the account was never synced: then there
            // is no older mail to be mistaken for new.
            let mut horizon = held.iter().map(|o| o.internal_date).min().or(last_good).unwrap_or(now);
            if c.reconcile_below > 0 {
                horizon = horizon.min(c.horizon);
            }
            // The whole mailbox fits in this read when it is short: nothing lies below it.
            let whole = headers.len() < REREAD as usize;
            // Nothing read means nothing to mark below: zero ends the scan.
            let below = if whole { 0 } else { headers.iter().map(|h| h.uid).min().unwrap_or(0) };
            (headers, true, true, Cursor { uidvalidity: uv, last_uid: last, reconcile_below: below, reconciled: 0, horizon, unreconciled: false })
        }
    };
    let horizon = cur.horizon;
    let mut old = if reconcile { db.old_messages(&acct.id, mailbox, uv).map_err(|e| e.to_string())? } else { Vec::new() };
    // A re-read header is first matched on all three of date, size and message id; only what is
    // left is judged new or unclear.
    let mut verdicts: Vec<Option<bool>> = vec![None; headers.len()]; // Some(false) = settled, Some(true) = review
    if reconcile {
        for (i, h) in headers.iter().enumerate() {
            if let Some(p) = old.iter().position(|o| agree(o, h) == 3) {
                let o = old.remove(p);
                plan.renumber.push((mailbox.to_string(), o, uv, h.uid));
                verdicts[i] = Some(false);
            }
        }
        for (i, h) in headers.iter().enumerate() {
            if verdicts[i].is_none() && old.iter().any(|o| (1..3).contains(&agree(o, h))) {
                verdicts[i] = Some(true);
            }
        }
    }

    let mut taken = Vec::new();
    for (i, h) in headers.iter().enumerate() {
        if verdicts[i] == Some(false) || db.has_message(&acct.id, mailbox, uv, h.uid).map_err(|e| e.to_string())? {
            continue;
        }
        if taken.contains(&h.uid) {
            continue;
        }
        taken.push(h.uid);
        let auth = auth_of(h);
        plan.messages.push(row(acct, mailbox, uv, h, auth));
        match role {
            Role::Sent => {
                for a in h.to.iter().chain(h.cc.iter()) {
                    plan.wrote.push((a.clone(), h.internal_date));
                }
            }
            Role::Inbox => {
                if !h.from.is_empty() {
                    plan.received.push((h.from.clone(), h.internal_date));
                }
                // Older than the horizon: indexed, not announced. At the horizon itself the date
                // cannot say old from late, so the person is asked.
                let at_horizon = reconcile && verdicts[i].is_none() && h.internal_date == horizon;
                let announce = !reconcile || verdicts[i] == Some(true) || h.internal_date >= horizon;
                if signal_ok && announce {
                    let written = db.written_to(&acct.id, &h.from).map_err(|e| e.to_string())? || plan.wrote.iter().any(|(a, _)| *a == h.from);
                    // `self` and `known` both need the server's pass: a From line proves nothing.
                    let sender = if auth != Auth::Pass {
                        MailSender::Stranger
                    } else if own.contains(&h.from) {
                        MailSender::SelfSent
                    } else if written {
                        MailSender::Known
                    } else {
                        MailSender::Stranger
                    };
                    let s = MailSignal {
                        kind: "mail.new".into(),
                        id: super::db::id_of(&acct.id, mailbox, uv, h.uid),
                        account: acct.id.clone(),
                        mailbox: mailbox.to_string(),
                        uidvalidity: uv,
                        uid: h.uid,
                        message_id: h.message_id.clone(),
                        thread_id: h.thread_key.clone(),
                        from: h.from.clone(),
                        to: h.to.clone(),
                        subject: h.subject.clone(),
                        received_at: h.internal_date,
                        sender,
                        authenticated: match auth {
                            Auth::Pass => MailAuth::Pass,
                            Auth::Fail => MailAuth::Fail,
                            Auth::Unknown => MailAuth::Unknown,
                        },
                        list_mail: h.list_mail,
                        has_attachments: h.has_attachments,
                        needs_review: verdicts[i] == Some(true) || at_horizon,
                    };
                    plan.signals.push((mailbox.to_string(), uv, h.uid, serde_json::to_value(&s).expect("MailSignal is plain data and always serialises")));
                }
            }
        }
    }
    // A match and the horizon classify single rows; they never end the scan. The scan goes on
    // downward, keeping the old rows, until the source has nothing lower (an empty read, or UID 1
    // read) or RECONCILE_CAP headers have been read, when the rest is declared unreconciled.
    if reconcile && (cur.reconcile_below > 0 || headers.is_empty()) {
        let lowest = headers.iter().map(|h| h.uid).min();
        cur.reconciled = cur.reconciled.saturating_add(headers.len() as u32);
        match lowest {
            Some(l) if l > 1 => {
                cur.reconcile_below = l;
                if cur.reconciled >= RECONCILE_CAP {
                    cur.unreconciled = true;
                } else {
                    plan.more = true;
                }
            }
            _ => {
                cur.reconcile_below = 0;
                plan.purge.push((mailbox.to_string(), uv));
            }
        }
    } else if reconcile {
        // The whole mailbox was read.
        plan.purge.push((mailbox.to_string(), uv));
    }
    cur.uidvalidity = uv;
    plan.cursors.push((mailbox.to_string(), cur));
    Ok(())
}

/// `false` when the adapter was switched off, or reset, before the writes: then nothing is written.
fn apply(db: &Db, acct: &AccountView, plan: &Plan, now: i64, generation: i64) -> rusqlite::Result<bool> {
    let w = db.begin()?;
    // The switch off, or off and on again, since this sync began: its plan is stale.
    let (on, now_generation) = w.state()?;
    if !on || now_generation != generation {
        return Ok(false);
    }
    for (mailbox, old, uv, uid) in &plan.renumber {
        w.renumber(&acct.id, mailbox, old, *uv, *uid)?;
    }
    for m in &plan.messages {
        w.message(m)?;
    }
    for (mailbox, uv) in &plan.purge {
        w.purge_old(&acct.id, mailbox, *uv)?;
    }
    for (a, t) in &plan.wrote {
        w.wrote_to(&acct.id, a, *t)?;
    }
    for (a, t) in &plan.received {
        w.received_from(&acct.id, a, *t)?;
    }
    for (mailbox, uv, uid, s) in &plan.signals {
        w.signal(&acct.id, mailbox, *uv, *uid, s, now)?;
    }
    for (mailbox, c) in &plan.cursors {
        w.cursor(&acct.id, mailbox, c)?;
    }
    w.commit()?;
    Ok(true)
}
