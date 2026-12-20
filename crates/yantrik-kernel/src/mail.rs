//! The mail adapter, from the shell's side: the five `email.*` calls over the existing client, and
//! each `MailSignal` turned into the brain's generic `Signal`.
//!
//! The service's identity for a mail holds the account's id, which is made from its address, and
//! the mailbox's name. Neither may be stored by the brain, so the identity the brain keeps is a
//! hash of it, and the adapter remembers which hash names which identity until it is acknowledged.
//! The group key is a hash of the account and `thread_id`: the hash, never the text.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use yantrik_brain::ingest::{Authenticated, Labels, Privacy, Sender, Signal};
use yantrik_ipc_contracts::email::{method, MailAuth, MailSender, MailSignal};

use crate::adapter::{Adapter, Described, Error, Pending, Result, Synced};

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

pub struct MailAdapter<R: Rpc> {
    rpc: R,
    /// Which service identity each brain identity stands for, from the last `pending`.
    names: Mutex<HashMap<String, String>>,
}

impl MailAdapter<yantrik_ipc_transport::SyncRpcClient> {
    /// Over the email service's socket. Answers only inside the shell's process: the service
    /// refuses anyone else.
    pub fn for_email_service() -> Self {
        Self::new(yantrik_ipc_transport::SyncRpcClient::for_service("email").with_timeout(SYNC_TIMEOUT))
    }
}

impl<R: Rpc> MailAdapter<R> {
    pub fn new(rpc: R) -> Self {
        MailAdapter { rpc, names: Mutex::new(HashMap::new()) }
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

/// The key under which two mails are one entry: the account and the thread, hashed.
pub fn group_key(account: &str, thread_id: &str) -> String {
    hashed("thread", &[account, thread_id])
}

/// The brain's identity for a service identity.
pub fn identity(service_id: &str) -> String {
    hashed("identity", &[service_id])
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
        group_key: if m.thread_id.is_empty() { lone_key(&m.id) } else { group_key(&m.account, &m.thread_id) },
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
        Ok(Described {
            system: v["system"].as_str().unwrap_or("mail").to_string(),
            enabled: v["enabled"].as_bool().ok_or_else(|| bad("`enabled`"))?,
        })
    }

    fn sync(&self) -> Result<Synced> {
        let v = self.rpc.call(method::SYNC, json!({}))?;
        Ok(Synced {
            ran: v["status"] == "ok",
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
        names.clear();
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
            tracing::warn!(unreadable, "the mail service holds signals this build cannot read");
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
        Ok(v["acked"].as_u64().ok_or_else(|| bad("`acked`"))? as usize)
    }
}
