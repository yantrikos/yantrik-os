//! The mail adapter (design `work-and-initiative-architecture-2026-12-19.md`, 4.1): a small index
//! of headers, the people the person has written to, and the `mail.new` signals the shell takes.
//! It reads and never acts. Off until the shell turns it on. Headers only: a body is read for one
//! question of the shell's ([`text`]) and never stored, and nothing here logs an address, a subject or a header value.
//!
//! The six methods answer the shell alone; a mind's token is refused on each.

mod auth;
mod db;
mod paging;
mod profiles;
mod source;
mod sync;
mod text;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use yantrik_ipc_contracts::email::method;
use yantrik_service_sdk::prelude::tracing;
use yantrik_service_sdk::ServiceError;

use crate::accounts::Account;
pub use source::{Connector, ImapConnector};
use sync::AccountView;

pub fn is_adapter_method(m: &str) -> bool {
    matches!(m, method::ADAPTER_DESCRIBE | method::ADAPTER_SET_ENABLED | method::SYNC | method::PENDING | method::ACK | method::TEXT_FOR_JUDGE)
}

/// The accounts `m` works on. The switch, the pending list and its settling ask for none, so they work
/// whatever state the accounts are in: a damaged accounts file once left "Turning off has not finished" for
/// good, with the index still there (walk of #1934).
pub fn accounts_for(m: &str, all: impl FnOnce() -> Result<Vec<Account>, ServiceError>) -> Result<Vec<Account>, ServiceError> {
    match m {
        method::ADAPTER_SET_ENABLED | method::PENDING | method::ACK => Ok(Vec::new()),
        _ => all(),
    }
}

/// The refusal for anyone but the shell: a mind's token, another program, or no peer at all.
pub fn shell_only(peer: Option<yantrik_service_sdk::PeerCred>, m: &str) -> Result<(), ServiceError> {
    let refuse = |why: String| ServiceError { code: -32001, message: format!("{m} answers the shell only: {why}") };
    match peer {
        Some(p) if p.the_mind => Err(refuse("a mind's token is not the shell.".into())),
        peer => yantrik_ipc_transport::owner::must_be_the_shell(peer).map_err(refuse),
    }
}

pub struct MailAdapter {
    path: PathBuf,
    connector: Box<dyn Connector>,
    one_sync_at_a_time: Mutex<()>,
}

/// Whether the index file is there: `Ok(false)` only when it is truly absent, an error when that
/// cannot be determined (a loop of links, no permission), which is never taken as "off".
fn index_present(path: &Path) -> Result<bool, ServiceError> {
    path.try_exists().map_err(|e| err(format!("mail index: its presence could not be determined: {e}")))
}

fn err(message: impl Into<String>) -> ServiceError {
    ServiceError { code: -32000, message: message.into() }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// What was checked for this account's mail server, said plainly. Never "written by".
fn vouching(imap_host: &str) -> Value {
    match profiles::for_host(imap_host) {
        Some(p) => json!({
            "profile": p.name, "version": p.version,
            "evidence": "The configured provider, first receiving server, sender domain and arrival times matched. Copied or imported mail can also match these checks.",
        }),
        None => json!({
            "profile": null,
            "evidence": "No profile for this mail server: every sender is treated as new.",
        }),
    }
}

impl MailAdapter {
    pub fn new(config: &Path, connector: Box<dyn Connector>) -> Self {
        MailAdapter {
            path: config.with_file_name("mail-index.db"),
            connector,
            one_sync_at_a_time: Mutex::new(()),
        }
    }

    /// The index when the adapter is on; nothing, and no file created, when it is off.
    fn open_if_on(&self) -> Result<Option<db::Db>, ServiceError> {
        if !index_present(&self.path)? {
            return Ok(None);
        }
        let db = db::Db::open(&self.path).map_err(|e| err(format!("mail index: {e}")))?;
        Ok(db.enabled().map_err(|e| err(format!("mail index: {e}")))?.then_some(db))
    }

    pub fn call(
        &self,
        m: &str,
        params: &Value,
        accounts: &[Account],
        resolve: &dyn Fn(&str) -> Result<Account, ServiceError>,
    ) -> Result<Value, ServiceError> {
        match m {
            method::ADAPTER_DESCRIBE => self.describe(accounts),
            method::ADAPTER_SET_ENABLED => {
                let on = params["on"].as_bool().ok_or(ServiceError { code: -32602, message: "`on` must be true or false".into() })?;
                if !on && !index_present(&self.path)? {
                    return Ok(json!({ "enabled": false }));
                }
                let db = db::Db::open(&self.path).map_err(|e| err(format!("mail index: {e}")))?;
                db.set_enabled(on).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "enabled": on }))
            }
            method::SYNC => self.sync(accounts, resolve),
            method::PENDING => {
                // No `limit` means the most there is: 50.
                let limit = params["limit"].as_u64().unwrap_or(50).min(50) as usize;
                let Some(db) = self.open_if_on()? else { return Ok(json!({ "signals": [] })) };
                let signals = db.pending(limit).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "signals": signals }))
            }
            method::ACK => {
                // Naming nothing acks nothing; naming something that is not text is a bad request.
                let bad = || ServiceError { code: -32602, message: "`identities` must be a list of text".into() };
                let ids: Vec<String> = match params.get("identities") {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(str::to_string).ok_or_else(bad)).collect::<Result<_, _>>()?,
                    Some(_) => return Err(bad()),
                };
                let Some(db) = self.open_if_on()? else { return Ok(json!({ "acked": 0 })) };
                let n = db.ack(&ids).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "acked": n }))
            }
            method::TEXT_FOR_JUDGE => {
                let key = params["key"].as_str().ok_or(ServiceError { code: -32602, message: "`key` must be text".into() })?;
                let answer = self.text(key, accounts, resolve)?;
                serde_json::to_value(answer).map_err(|_| err("the mail's text could not be written as an answer"))
            }
            _ => Err(err("not an adapter method")),
        }
    }

    fn describe(&self, accounts: &[Account]) -> Result<Value, ServiceError> {
        // A missing index is a clean, disabled adapter; one that cannot be opened or read is an
        // error, not the same thing.
        let db = if index_present(&self.path)? {
            Some(db::Db::open(&self.path).map_err(|e| err(format!("mail index could not be opened: {e}")))?)
        } else {
            None
        };
        let enabled = match &db {
            Some(d) => d.enabled().map_err(|e| err(format!("mail index state could not be read: {e}")))?,
            None => false,
        };
        let mut list = Vec::new();
        for a in accounts {
            let unreadable = |e: rusqlite::Error| err(format!("mail index state could not be read: {e}"));
            let (last_sync, last_error, unreconciled) = match db.as_ref() {
                Some(d) => {
                    let (s, e) = d.status(&a.id).map_err(unreadable)?;
                    (s, e, d.unreconciled(&a.id).map_err(unreadable)?)
                }
                None => (None, None, Vec::new()),
            };
            list.push(json!({
                "account": a.id, "last_sync": last_sync, "last_error": last_error,
                "rollover_unreconciled": unreconciled,
                "vouching": vouching(&a.imap_server),
            }));
        }
        Ok(json!({
            "system": "mail",
            "signal_kinds": ["mail.new"],
            "identity_fields": ["account", "mailbox", "uidvalidity", "uid"],
            "enabled": enabled,
            "accounts": list,
        }))
    }

    fn sync(&self, accounts: &[Account], resolve: &dyn Fn(&str) -> Result<Account, ServiceError>) -> Result<Value, ServiceError> {
        // The lock only keeps two syncs apart; a panic in an earlier one leaves nothing to protect.
        let _one = self.one_sync_at_a_time.lock().unwrap_or_else(|p| p.into_inner());
        if !index_present(&self.path)? {
            return Ok(json!({ "status": "disabled" }));
        }
        let db = db::Db::open(&self.path).map_err(|e| err(format!("mail index: {e}")))?;
        // Whether it is on and which generation, in one read.
        let (on, generation) = db.state().map_err(|e| err(format!("mail index: {e}")))?;
        if !on {
            return Ok(json!({ "status": "disabled" }));
        }
        // Each account is resolved once. One that no longer matches its snapshot (id, address,
        // IMAP host, port), or that cannot be resolved, is stale for this sync: it gives nothing
        // to `own`, and its secret is dropped at once.
        let mut resolved: Vec<Result<Option<Account>, String>> = accounts
            .iter()
            .map(|a| {
                let full = resolve(&a.id).map_err(|e| e.message)?;
                Ok(full.is_the_same_mailbox(a).then_some(full))
            })
            .collect();
        let own: Vec<String> = resolved
            .iter()
            .filter_map(|r| r.as_ref().ok().and_then(|f| f.as_ref()).map(|f| f.email.to_ascii_lowercase()))
            .collect();
        let (mut results, mut more, mut total) = (Vec::new(), false, 0usize);
        for (i, a) in accounts.iter().enumerate() {
            // Switched off, or reset, since this sync began: no other account is opened.
            let (still_on, now_gen) = db.state().map_err(|e| err(format!("mail index: {e}")))?;
            if !still_on || now_gen != generation {
                break;
            }
            // Held only until its own sync ends.
            let mine = std::mem::replace(&mut resolved[i], Ok(None));
            let (db_ref, own_ref) = (&db, &own);
            let run = move || -> Result<Option<sync::Report>, String> {
                // The profile comes from the account that opens the connection.
                let Some(full) = mine? else { return Ok(None) };
                let mut src = self.connector.open(&full)?;
                let view = AccountView::of(&full);
                sync::sync_account(db_ref, &view, own_ref, src.as_mut(), now(), generation).map(Some)
            };
            match run() {
                Ok(None) => results.push(json!({ "account": a.id, "ok": false, "stale": true })),
                Ok(Some(r)) if r.disabled => {
                    results.push(json!({ "account": a.id, "ok": false, "stale": true }));
                    break;
                }
                Ok(Some(r)) => {
                    db.set_status(&a.id, now(), None, generation);
                    more |= r.more;
                    total += r.new_signals;
                    results.push(json!({ "account": a.id, "ok": true, "more": r.more }));
                }
                Err(e) => {
                    // The account's own address never goes into a stored or logged message.
                    let e = e.replace(&a.email, "<account>");
                    db.set_status(&a.id, now(), Some(&e), generation);
                    results.push(json!({ "account": a.id, "ok": false, "error": e }));
                }
            }
        }
        let (still_on, now_gen) = db.state().map_err(|e| err(format!("mail index: {e}")))?;
        if !still_on {
            return Ok(json!({ "status": "disabled" }));
        }
        if now_gen != generation {
            return Ok(json!({ "status": "restarted" }));
        }
        tracing::info!(accounts = accounts.len(), new_count = total, more_count = more as u8, "mail adapter synced");
        Ok(json!({ "status": "ok", "more": more, "new_signals": total, "accounts": results }))
    }
}
