//! The mail adapter, from the shell's side: the `email.*` calls over the existing client, and
//! each `MailSignal` turned into the brain's generic `Signal`.
//!
//! The service's identity for a mail holds the account's id, which is made from its address, and
//! the mailbox's name. Neither may be stored by the brain, so the identity the brain keeps is a
//! hash of it, and the adapter remembers which hash names which identity until it is acknowledged.
//! The group key is a hash of the account and `thread_id`: the hash, never the text.

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use yantrik_brain::ingest::{Authenticated, Labels, Privacy, Sender, Signal};
use yantrik_ipc_contracts::email::{mail_key, method, MailAuth, MailSender, MailSignal, TextForJudge};

use crate::adapter::{Adapter, Described, Error, Pending, Result, SyncState, Synced, Vouch};

/// How long `email.sync` may take: it reads a mailbox over the network.
const SYNC_TIMEOUT: Duration = Duration::from_secs(60);

/// A call to the email service. The shell's client is one; a test's is another.
pub trait Rpc {
    fn call(&self, method: &str, params: Value) -> Result<Value>;
}

impl Rpc for yantrik_ipc_transport::SyncRpcClient {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        yantrik_ipc_transport::SyncRpcClient::call(self, method, params).map_err(|e| Error(e.message))
    }
}

/// The shell's client with a limit in wall time: the socket's timeout bounds each read, so a service
/// that answers a byte at a time could hold a call far longer. The call runs on a thread of its own and
/// is given up on after `wall`; the thread ends by the socket's own timeout.
pub struct Bounded {
    client: Arc<yantrik_ipc_transport::SyncRpcClient>,
    wall: Duration,
}

impl Rpc for Bounded {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let (tx, rx) = mpsc::channel();
        let (client, name) = (self.client.clone(), method.to_string());
        std::thread::Builder::new()
            .name("yos-mail-call".into())
            .spawn(move || {
                let _ = tx.send(client.call(&name, params).map_err(|e| Error(e.message)));
            })
            .map_err(|_| Error("a call could not be started".into()))?;
        rx.recv_timeout(self.wall).unwrap_or_else(|_| Err(Error("the call took longer than its limit".into())))
    }
}

/// Which service identity each brain identity stands for, until it is acknowledged. A caller that keeps
/// it for a run lets a later adapter acknowledge what an earlier one offered.
pub type Names = Arc<Mutex<HashMap<String, String>>>;

pub struct MailAdapter<R: Rpc> {
    rpc: R,
    names: Names,
}

impl MailAdapter<Bounded> {
    /// Over the email service's socket. Answers only inside the shell's process: the service
    /// refuses anyone else.
    pub fn for_email_service() -> Self {
        Self::with_timeout(SYNC_TIMEOUT)
    }

    /// As [`for_email_service`](Self::for_email_service), with `timeout` for every call. The client
    /// is pinned to the installed `email-service` helper, which it starts if it is not running.
    pub fn with_timeout(timeout: Duration) -> Self {
        Self::with_timeout_and_names(timeout, Names::default())
    }

    /// As [`with_timeout`](Self::with_timeout), sharing `names` with the caller.
    pub fn with_timeout_and_names(timeout: Duration, names: Names) -> Self {
        let client = yantrik_ipc_transport::SyncRpcClient::for_service("email")
            .with_timeout(timeout)
            .expecting_installed_helper("email-service");
        Self::with_names(Bounded { client: Arc::new(client), wall: timeout }, names)
    }
}

impl<R: Rpc> MailAdapter<R> {
    pub fn new(rpc: R) -> Self {
        Self::with_names(rpc, Names::default())
    }

    pub fn with_names(rpc: R, names: Names) -> Self {
        MailAdapter { rpc, names }
    }

    /// The person's switch, in the service: on or off. Not part of [`Adapter`], which never acts;
    /// only the shell's switch calls it. Answers what the service now holds. Turning it off clears
    /// the service's index.
    pub fn set_enabled(&self, on: bool) -> Result<bool> {
        let v = self.rpc.call(method::ADAPTER_SET_ENABLED, json!({ "on": on }))?;
        v["enabled"].as_bool().ok_or_else(|| bad("`enabled`"))
    }

    /// The text of one mail, by the brain's identity for it, for the judge's question alone. The caller
    /// asks whether it may be read first, and keeps, logs and shows nothing of it.
    pub fn text_for_judge(&self, identity: &str) -> Result<TextForJudge> {
        let v = self.rpc.call(method::TEXT_FOR_JUDGE, json!({ "key": identity }))?;
        // The parse error could quote the mail.
        serde_json::from_value(v).map_err(|_| bad("text this build can read"))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A hash for storing: 128 bits of SHA-256, under a label so one text never has two meanings.
fn hashed(label: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(label.as_bytes());
    for p in parts {
        h.update([0]);
        h.update(p.as_bytes());
    }
    hex(&h.finalize()[..16])
}

/// The brain's namespace for an account: two accounts never share one.
pub fn namespace(account: &str) -> String {
    format!("mail/{}", hashed("account", &[account]))
}

/// The key of a mail that has no thread: the message itself, under its own label so it can never
/// equal a thread's key.
pub fn lone_key(service_id: &str) -> String {
    hashed("message", &[service_id])
}

/// The key under which two mails are one entry: the account, the thread and the sender's address, hashed.
/// The sender is in it because a thread's id is in every reply's headers: without it, anyone who knows the id
/// could write into the thread and take the place of its notice. The address is compared as written but for
/// its case and the space around it.
///
/// Entries made before this keep the key they had (the account and the thread only): the agenda does not
/// rewrite a key. A later mail of such a thread has the new key, so it is an entry of its own.
pub fn group_key(account: &str, thread_id: &str, sender: &str) -> String {
    hashed("thread-sender", &[account, thread_id, &sender.trim().to_lowercase()])
}

/// The brain's identity for a service identity.
pub fn identity(service_id: &str) -> String {
    mail_key(service_id)
}

/// A `MailSignal` as the brain's generic signal: labels and hashes, none of the mail's text.
pub fn to_signal(m: &MailSignal) -> Signal {
    let authenticated = match m.authenticated {
        MailAuth::Pass => Authenticated::Pass,
        MailAuth::Fail => Authenticated::Fail,
        MailAuth::Unknown => Authenticated::Unknown,
    };
    // The service is the judge; a known or own sender whose check did not pass is a stranger here,
    // so a label never outlives a mistake upstream.
    let sender = match (m.sender, authenticated) {
        (MailSender::Known, Authenticated::Pass) => Sender::Known,
        (MailSender::SelfSent, Authenticated::Pass) => Sender::Own,
        _ => Sender::Stranger,
    };
    Signal {
        namespace: namespace(&m.account),
        identity: identity(&m.id),
        kind: m.kind.clone(),
        at: m.received_at,
        group_key: if m.thread_id.is_empty() { lone_key(&m.id) } else { group_key(&m.account, &m.thread_id, &m.from) },
        labels: Labels::outside("mail", Privacy::Private, sender, authenticated, m.list_mail),
        needs_review: m.needs_review,
    }
}

fn bad(what: &str) -> Error {
    Error(format!("the mail service's answer had no {what}"))
}

impl<R: Rpc> Adapter for MailAdapter<R> {
    fn describe(&self) -> Result<Described> {
        let v = self.rpc.call(method::ADAPTER_DESCRIBE, json!({}))?;
        let enabled = v["enabled"].as_bool().ok_or_else(|| bad("`enabled`"))?;
        let list: &[Value] = v["accounts"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        Ok(Described {
            system: v["system"].as_str().unwrap_or("mail").to_string(),
            enabled,
            accounts: list.len(),
            last_sync: list.iter().filter_map(|a| a["last_sync"].as_i64()).max(),
            trouble: list.iter().any(|a| !a["last_error"].is_null()),
            // A name outside the allow-list is `other`; the name itself goes no further.
            vouching: list
                .iter()
                .map(|a| match a["vouching"]["profile"].as_str() {
                    Some("hostinger") => Vouch::Hostinger,
                    Some(_) => Vouch::Other,
                    None => Vouch::None,
                })
                .collect(),
        })
    }

    fn sync(&self) -> Result<Synced> {
        let v = self.rpc.call(method::SYNC, json!({}))?;
        let state = match v["status"].as_str() {
            Some("ok") => SyncState::Read,
            Some("restarted") => SyncState::Restarted,
            Some("disabled") => SyncState::Off,
            _ => return Err(bad("`status`")),
        };
        Ok(Synced {
            state,
            more: v["more"].as_bool().unwrap_or(false),
            new_signals: v["new_signals"].as_u64().unwrap_or(0) as usize,
        })
    }

    fn pending(&self, limit: usize) -> Result<Pending> {
        let v = self.rpc.call(method::PENDING, json!({ "limit": limit }))?;
        let list = v["signals"].as_array().ok_or_else(|| bad("`signals`"))?;
        let mut out = Vec::with_capacity(list.len());
        let mut unreadable = 0;
        let mut names = self.names.lock().unwrap_or_else(|p| p.into_inner());
        for item in list.iter().take(limit) {
            // One that cannot be read is not offered and not acknowledged: it must not hold up the rest.
            let Ok(m) = serde_json::from_value::<MailSignal>(item.clone()) else {
                unreadable += 1;
                continue;
            };
            let s = to_signal(&m);
            names.insert(s.identity.clone(), m.id);
            out.push(s);
        }
        if unreadable > 0 {
            tracing::warn!(unreadable_count = unreadable, "the mail service holds signals this build cannot read");
        }
        Ok(Pending { signals: out, unreadable })
    }

    fn ack(&self, identities: &[String]) -> Result<usize> {
        // Only what the last `pending` offered can be named: anything else is not ours to settle.
        let named: Vec<String> = {
            let names = self.names.lock().unwrap_or_else(|p| p.into_inner());
            identities.iter().filter_map(|i| names.get(i).cloned()).collect()
        };
        if named.is_empty() {
            return Ok(0);
        }
        let v = self.rpc.call(method::ACK, json!({ "identities": named }))?;
        let acked = v["acked"].as_u64().ok_or_else(|| bad("`acked`"))? as usize;
        let mut names = self.names.lock().unwrap_or_else(|p| p.into_inner());
        for i in identities {
            names.remove(i);
        }
        Ok(acked)
    }
}
