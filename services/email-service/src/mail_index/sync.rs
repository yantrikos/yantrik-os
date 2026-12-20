//! One account's sync: read headers through a [`MailSource`], decide, then write the index rows,
//! the correspondents, the signals and the cursors in one transaction (design 4.1). Nothing is
//! written until everything has been read, and a failed write rolls all of it back.

use yantrik_ipc_contracts::email::{MailAuth, MailSender, MailSignal};

use super::auth::{self, Auth};
use super::db::{Db, Known, MessageRow};
use super::source::{Header, MailSource};

pub const PER_CALL: u32 = 500;
pub const SENT_FIRST: u32 = 2000;
pub const SENT_DAYS: i64 = 365;
/// Newest INBOX headers indexed (without signals) on the first sync, so that a later UIDVALIDITY
/// change has something to match against instead of reading the whole mailbox as new.
pub const INBOX_FIRST: u32 = 200;
pub const REREAD: u32 = 500;

/// What a sync knows about an account.
pub struct AccountView {
    pub id: String,
    pub email: String,
    pub imap_host: String,
    pub trusted: Vec<String>,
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
    cursors: Vec<(String, u32, u32)>,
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
    let wrote = apply(db, acct, &plan, now).map_err(|e| format!("could not write the index: {e}"))?;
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
    let auth_of = |h: &Header| auth::authenticated(&h.auth_results, &acct.trusted, &acct.imap_host, &acct.email);

    let (headers, signal_ok, new_last, rollover) = match cursor {
        None => {
            // First sync: the cursor goes to the end, and nothing is announced.
            let mut headers = match role {
                Role::Inbox => src.newest(INBOX_FIRST)?,
                Role::Sent => src.newest(SENT_FIRST)?,
            };
            if role == Role::Sent {
                headers.retain(|h| h.internal_date >= now - SENT_DAYS * 86_400);
            }
            let last = headers.iter().map(|h| h.uid).max().unwrap_or(0).max(server_last);
            (headers, false, last, false)
        }
        Some((old_uv, last)) if old_uv == uv => {
            if server_last <= last {
                return Ok(());
            }
            let first = last + 1;
            let end = server_last.min(first.saturating_add(PER_CALL - 1));
            let mut headers = src.uid_range(first, end)?;
            headers.retain(|h| h.uid >= first && h.uid <= end);
            headers.truncate(PER_CALL as usize);
            plan.more |= end < server_last;
            (headers, true, end, false)
        }
        Some(_) => {
            let headers = src.newest(REREAD)?;
            let last = headers.iter().map(|h| h.uid).max().unwrap_or(0).max(server_last);
            (headers, true, last, true)
        }
    };

    // On a rollover, a mail that matches nothing is new only if it is not older than what the
    // index has ever held: the oldest old row, or else the last good sync.
    let horizon = if rollover {
        db.old_messages(&acct.id, mailbox, uv)
            .map_err(|e| e.to_string())?
            .iter()
            .map(|o| o.internal_date)
            .min()
            .or_else(|| db.status(&acct.id).0)
            .unwrap_or(now)
    } else {
        i64::MIN
    };
    let mut old = if rollover { db.old_messages(&acct.id, mailbox, uv).map_err(|e| e.to_string())? } else { Vec::new() };
    // On a rollover a header is first matched on all three of date, size and message id; only what
    // is left is judged new or unclear.
    let mut verdicts: Vec<Option<bool>> = vec![None; headers.len()]; // Some(false) = settled, Some(true) = review
    if rollover {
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
                let announce = verdicts[i] == Some(true) || h.internal_date >= horizon;
                if signal_ok && announce {
                    let written = db.written_to(&acct.id, &h.from) || plan.wrote.iter().any(|(a, _)| *a == h.from);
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
                        needs_review: verdicts[i] == Some(true),
                    };
                    plan.signals.push((mailbox.to_string(), uv, h.uid, serde_json::to_value(&s).unwrap_or_default()));
                }
            }
        }
    }
    if rollover {
        plan.purge.push((mailbox.to_string(), uv));
    }
    plan.cursors.push((mailbox.to_string(), uv, new_last));
    Ok(())
}

/// `false` when the adapter was switched off before the writes: then nothing is written.
fn apply(db: &Db, acct: &AccountView, plan: &Plan, now: i64) -> rusqlite::Result<bool> {
    let w = db.begin()?;
    if !w.enabled() {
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
    for (mailbox, uv, last) in &plan.cursors {
        w.cursor(&acct.id, mailbox, *uv, *last)?;
    }
    w.commit()?;
    Ok(true)
}
