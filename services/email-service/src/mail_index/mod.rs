//! The mail adapter (design `work-and-initiative-architecture-2026-12-19.md`, 4.1): a small index
//! of headers, the people the person has written to, and the `mail.new` signals the shell takes.
//! It reads and never acts. Off until the shell turns it on. Headers only: no body is ever
//! stored, and nothing here logs an address, a subject or a header value.
//!
//! The five methods answer the shell alone; a mind's token is refused on each.

mod auth;
mod db;
mod source;
mod sync;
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
    matches!(m, method::ADAPTER_DESCRIBE | method::ADAPTER_SET_ENABLED | method::SYNC | method::PENDING | method::ACK)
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
    config: PathBuf,
    connector: Box<dyn Connector>,
    one_sync_at_a_time: Mutex<()>,
}

fn err(message: impl Into<String>) -> ServiceError {
    ServiceError { code: -32000, message: message.into() }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `trusted_authserv_ids` per account, read from `email.json` beside the other settings.
fn trusted_ids(config: &Path, id: &str, email: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(config) else { return Vec::new() };
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    for entry in list {
        let eid = entry["id"].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string)
            .unwrap_or_else(|| crate::accounts::id_for(entry["email"].as_str().unwrap_or("")));
        if eid == id || entry["email"].as_str() == Some(email) {
            return entry["trusted_authserv_ids"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
        }
    }
    Vec::new()
}

impl MailAdapter {
    pub fn new(config: &Path, connector: Box<dyn Connector>) -> Self {
        MailAdapter {
            path: config.with_file_name("mail-index.db"),
            config: config.to_path_buf(),
            connector,
            one_sync_at_a_time: Mutex::new(()),
        }
    }

    /// The index when the adapter is on; nothing, and no file created, when it is off.
    fn open_if_on(&self) -> Result<Option<db::Db>, ServiceError> {
        if !self.path.exists() {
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
                if !on && !self.path.exists() {
                    return Ok(json!({ "enabled": false }));
                }
                let db = db::Db::open(&self.path).map_err(|e| err(format!("mail index: {e}")))?;
                db.set_enabled(on).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "enabled": on }))
            }
            method::SYNC => self.sync(accounts, resolve),
            method::PENDING => {
                let limit = params["limit"].as_u64().unwrap_or(50).min(50) as usize;
                let Some(db) = self.open_if_on()? else { return Ok(json!({ "signals": [] })) };
                let signals = db.pending(limit).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "signals": signals }))
            }
            method::ACK => {
                let ids: Vec<String> = params["identities"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let Some(db) = self.open_if_on()? else { return Ok(json!({ "acked": 0 })) };
                let n = db.ack(&ids).map_err(|e| err(format!("mail index: {e}")))?;
                Ok(json!({ "acked": n }))
            }
            _ => Err(err("not an adapter method")),
        }
    }

    fn describe(&self, accounts: &[Account]) -> Result<Value, ServiceError> {
        // A missing index is a clean, disabled adapter; one that cannot be opened or read is an
        // error, not the same thing.
        let db = if self.path.exists() {
            Some(db::Db::open(&self.path).map_err(|e| err(format!("mail index could not be opened: {e}")))?)
        } else {
            None
        };
        let enabled = match &db {
            Some(d) => d.enabled().map_err(|e| err(format!("mail index state could not be read: {e}")))?,
            None => false,
        };
        let list: Vec<Value> = accounts
            .iter()
            .map(|a| {
                let (last_sync, last_error) = db.as_ref().map(|d| d.status(&a.id)).unwrap_or((None, None));
                json!({
                    "account": a.id, "last_sync": last_sync, "last_error": last_error,
                    // Not an empty list when the state could not be read: null says so.
                    "rollover_unreconciled": match db.as_ref() {
                        None => json!([]),
                        Some(d) => d.unreconciled(&a.id).map(|v| json!(v)).unwrap_or(Value::Null),
                    },
                })
            })
            .collect();
        Ok(json!({
            "system": "mail",
            "signal_kinds": ["mail.new"],
            "identity_fields": ["account", "mailbox", "uidvalidity", "uid"],
            "enabled": enabled,
            "accounts": list,
        }))
    }

    fn sync(&self, accounts: &[Account], resolve: &dyn Fn(&str) -> Result<Account, ServiceError>) -> Result<Value, ServiceError> {
        let _one = self.one_sync_at_a_time.lock().unwrap_or_else(|p| p.into_inner());
        if !self.path.exists() {
            return Ok(json!({ "status": "disabled" }));
        }
        let db = db::Db::open(&self.path).map_err(|e| err(format!("mail index: {e}")))?;
        // Whether it is on and which generation, in one read.
        let (on, generation) = db.state().map_err(|e| err(format!("mail index: {e}")))?;
        if !on {
            return Ok(json!({ "status": "disabled" }));
        }
        let own: Vec<String> = accounts.iter().map(|a| a.email.to_ascii_lowercase()).collect();
        let (mut results, mut more, mut total) = (Vec::new(), false, 0usize);
        for a in accounts {
            // Switched off, or reset, since this sync began: no other account is opened.
            let (still_on, now_gen) = db.state().map_err(|e| err(format!("mail index: {e}")))?;
            if !still_on || now_gen != generation {
                break;
            }
            let run = || -> Result<sync::Report, String> {
                let full = resolve(&a.id).map_err(|e| e.message)?;
                let mut src = self.connector.open(&full)?;
                let view = AccountView {
                    id: a.id.clone(),
                    email: a.email.to_ascii_lowercase(),
                    imap_host: a.imap_server.clone(),
                    trusted: trusted_ids(&self.config, &a.id, &a.email),
                };
                sync::sync_account(&db, &view, &own, src.as_mut(), now(), generation)
            };
            match run() {
                Ok(r) if r.disabled => {
                    results.push(json!({ "account": a.id, "ok": false, "stale": true }));
                    break;
                }
                Ok(r) => {
                    db.set_status(&a.id, now(), None);
                    more |= r.more;
                    total += r.new_signals;
                    results.push(json!({ "account": a.id, "ok": true, "more": r.more }));
                }
                Err(e) => {
                    // The account's own address never goes into a stored or logged message.
                    let e = e.replace(&a.email, "<account>");
                    db.set_status(&a.id, now(), Some(&e));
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
        tracing::info!(accounts = accounts.len(), new_signals = total, more, "mail adapter synced");
        Ok(json!({ "status": "ok", "more": more, "new_signals": total, "accounts": results }))
    }
}
