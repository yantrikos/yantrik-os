//! Reading ahead: a mind's rules and tools are read by the model while the person is still typing.
//!
//! A model at home keeps what it read last, and whoever asks it next pushes that out. On VM 541 (24 December 2026) the
//! first answer after a pause began 4 to 5.5 s after Enter instead of half a second: the model read 10,000 tokens of
//! rules and tools again. So the shell says when the Lens opens ([`Gateway::read_ahead`]) and the same beginning is
//! sent once, for one token.
//!
//! - Only the beginning: the system text and the tools of the mind's last request, and a dot for a question. Nothing
//!   the person wrote, no answer and no result is kept here or sent.
//! - Only to where it went before, and only a model at home, where it costs nobody anything: an account that is local,
//!   or one with no key at an address of the home network. It is routed again first, so Private mode, a switched-off
//!   account or another pick stops it.
//! - A question that comes meanwhile waits for it ([`Ahead::settle`]): beside it, the model would start from nothing.

use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::policy::Target;
use crate::server::Gateway;
use crate::tokens::Grant;

/// Read less than this long ago, it is still there.
const STILL_THERE: Duration = Duration::from_secs(20);
/// The longest a question waits for a reading that is under way: longer than any seen, and never for ever.
const MOST: Duration = Duration::from_secs(12);
/// A beginning longer than this is not kept.
const LONGEST: usize = 512 * 1024;

#[derive(Clone)]
struct Seen {
    grant: Grant,
    /// The model as the mind named it.
    named: String,
    target: Target,
    beginning: Vec<u8>,
    last: Instant,
    reading: bool,
}

/// The last request's beginning of each harness, in memory only.
#[derive(Default)]
pub struct Ahead {
    seen: Mutex<HashMap<String, Seen>>,
    done: Condvar,
}

/// The shell's one.
pub static SHARED: LazyLock<Ahead> = LazyLock::new(Ahead::default);

/// The request that reads `body`'s beginning: its system text and tools, and everything that shapes how the model is
/// shown them. `None` when it has no system text, which would be nothing to read ahead.
fn beginning(body: &Value) -> Option<Vec<u8>> {
    let mut start = body.clone();
    let map = start.as_object_mut()?;
    let system: Vec<Value> = map.get("messages")?.as_array()?.iter().take_while(|m| m["role"] == "system").cloned().collect();
    if system.is_empty() {
        return None;
    }
    // A template may refuse a request with no question in it.
    map.insert("messages".into(), system.into_iter().chain([json!({ "role": "user", "content": "." })]).collect());
    for gone in ["stream_options", "tool_choice", "max_completion_tokens", "n"] {
        map.remove(gone);
    }
    map.insert("stream".into(), json!(false));
    map.insert("max_tokens".into(), json!(1));
    serde_json::to_vec(&start).ok().filter(|b| b.len() <= LONGEST)
}

fn keyless(target: &Target) -> bool {
    target.key.as_deref().is_none_or(str::is_empty)
}

fn home_ip(ip: IpAddr) -> bool {
    yantrik_offline::is_here_or_home(&match ip {
        IpAddr::V4(v4) => format!("http://{v4}"),
        IpAddr::V6(v6) => format!("http://[{v6}]"),
    })
}

/// Whether the model runs at home: by what the account says, by its address, or by where its name leads now.
fn at_home(target: &Target) -> bool {
    if target.local || (keyless(target) && yantrik_offline::is_here_or_home(&target.base_url)) {
        return true;
    }
    let Some(host) = keyless(target).then(|| yantrik_shown_address::shown_host(&target.base_url)).filter(|h| !h.is_empty()) else { return false };
    let host = host.split(':').next().unwrap_or_default().to_string();
    let found: Vec<IpAddr> = (host.as_str(), 443).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect()).unwrap_or_default();
    !found.is_empty() && found.into_iter().all(home_ip)
}

impl Ahead {
    fn held(&self) -> MutexGuard<'_, HashMap<String, Seen>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `body` is about to be sent to `target` for this harness.
    pub(crate) fn remember(&self, grant: &Grant, named: &str, target: &Target, body: &Value) {
        if !target.local && !keyless(target) {
            // It went to a paid or shared account: nothing older is read ahead in its place either.
            self.held().remove(&grant.harness);
            return;
        }
        let Some(beginning) = beginning(body) else { return };
        let mut seen = self.held();
        let reading = seen.get(&grant.harness).is_some_and(|s| s.reading);
        let now = Seen { grant: grant.clone(), named: named.into(), target: target.clone(), beginning, last: Instant::now(), reading };
        seen.insert(grant.harness.clone(), now);
    }

    /// Take the reading of this harness's beginning on, if there is one and it is not there or under way already.
    fn begin(&self, harness: &str, still_there: Duration) -> Option<Seen> {
        let mut seen = self.held();
        let s = seen.get_mut(harness).filter(|s| !s.reading && s.last.elapsed() >= still_there)?;
        s.reading = true;
        Some(s.clone())
    }

    fn end(&self, harness: &str) {
        if let Some(s) = self.held().get_mut(harness) {
            s.reading = false;
            s.last = Instant::now();
        }
        self.done.notify_all();
    }

    /// Wait for a reading of this harness's beginning that is under way.
    pub(crate) fn settle(&self, harness: &str) {
        let seen = self.held();
        drop(self.done.wait_timeout_while(seen, MOST, |s| s.get(harness).is_some_and(|s| s.reading)));
    }
}

/// Ends the reading however it ends.
struct Reading<'a>(&'a Ahead, &'a str);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.end(self.1);
    }
}

impl Gateway {
    /// The person opened the Lens: the mind that answers there may be asked in a moment. Takes as long as the model
    /// does, so never on the UI thread. True when something was read.
    pub fn read_ahead(&self, harness: &str) -> bool {
        self.read_ahead_of(&SHARED, harness, STILL_THERE)
    }

    fn read_ahead_of(&self, ahead: &Ahead, harness: &str, still_there: Duration) -> bool {
        if self.accounts.private_mode() {
            return false;
        }
        let Some(s) = ahead.begin(harness, still_there) else { return false };
        let _reading = Reading(ahead, harness);
        let began = Instant::now();
        // Where it would go now, by the same rules as the request itself; anywhere else, nothing is sent.
        let Ok(target) = self.resolve_again(&s.grant, &s.named, &s.target) else { return false };
        if target.base_url != s.target.base_url || !at_home(&target) {
            return false;
        }
        let status = match self.upstream.chat(&target.base_url, target.key.as_deref(), &s.beginning) {
            Ok(mut reply) => {
                let _ = reply.body.by_ref().take(64 * 1024).read_to_end(&mut Vec::new());
                reply.status
            }
            Err(_) => 0,
        };
        // Not in the call log, which says what answered: nothing did.
        tracing::info!(harness, account = %target.account, model = %target.model, status, ms = began.elapsed().as_millis() as u64, "gateway read ahead");
        status == 200
    }
}

#[cfg(test)]
#[path = "ahead_tests.rs"]
mod tests;
