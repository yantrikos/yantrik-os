//! Reading ahead: a mind's rules and tools are read by the model while the person is still typing.
//!
//! A model at home keeps what it read last, and whoever asks it next pushes that out. On VM 541 (24 December 2026) the
//! first answer after a pause began 4 to 5.5 s after Enter instead of half a second: the model read 10,000 tokens of
//! rules and tools again. So the shell says when the Lens opens ([`Gateway::read_ahead`]) and the same beginning is
//! sent once, for one token.
//!
//! - **Only a beginning that is the same for everybody.** Yantrik Mind's front says so of its own ([`HEADER`]): its
//!   system text is fixed, and what changes goes with the message. No other mind is read ahead: the companion puts
//!   memories and parts of the chat into its system text, and DeepSeek the turn's context (review of #1953). What is
//!   kept is that text, the tools and a dot for a question.
//! - **Only to a model that runs at home**, where it costs nobody anything: a local account, or one with no key at an
//!   address of the home network, and never one that forwards what it is given (`Accounts::forwards_elsewhere`). It
//!   is routed again first, so Private mode, a switched-off account or another pick stops it.
//! - A question to the same model that comes meanwhile waits for it ([`Gateway::after_reading`]): beside it, the model
//!   would start from nothing.

use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::http::Request;
use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;

/// What a request says of its own beginning, and the one word it may say. Believed only of [`MIND`]: its front is part
/// of the OS, and its token is its own.
pub const HEADER: &str = "X-Yantrik-Beginning";
pub const FIXED: &str = "fixed";
/// The harness id of Yantrik Mind.
pub const MIND: &str = "mind";

/// Whether this request's beginning is the same for everybody.
pub(crate) fn fixed(grant: &Grant, req: &Request) -> bool {
    grant.harness == MIND && req.header(HEADER).is_some_and(|v| v.trim() == FIXED)
}

/// Read less than this long ago, it is still there.
const STILL_THERE: Duration = Duration::from_secs(20);
/// The longest a question waits for a reading that is under way: longer than any seen, and never for ever.
const MOST: Duration = Duration::from_secs(12);
/// A beginning longer than this is not kept.
const LONGEST: usize = 512 * 1024;

/// What was read, and by whom. No key: it is looked up again when it is needed.
#[derive(Clone)]
struct Seen {
    grant: Grant,
    /// The model as the mind named it, and where that led.
    named: String,
    account: String,
    model: String,
    base_url: String,
    beginning: Vec<u8>,
    last: Instant,
    reading: bool,
}

impl Seen {
    fn is_for(&self, target: &Target) -> bool {
        self.account == target.account && self.model == target.model && self.base_url == target.base_url
    }
}

/// The last request's beginning of each harness, in memory only.
#[derive(Default)]
pub struct Ahead {
    seen: Mutex<HashMap<String, Seen>>,
    done: Condvar,
}

/// The shell's one.
pub static SHARED: LazyLock<Ahead> = LazyLock::new(Ahead::default);

/// The request that reads `body`'s beginning: its system text and tools, and what shapes how the model is shown them.
/// `None` when there is not exactly one system text.
fn beginning(body: &Value) -> Option<Vec<u8>> {
    // One system message, first: a second one is something this file does not know.
    let messages = body.get("messages")?.as_array()?;
    let system = messages.first().filter(|m| m["role"] == "system")?;
    if messages.iter().skip(1).any(|m| m["role"] == "system") {
        return None;
    }
    // A template may refuse a request with no question in it.
    let mut start = json!({ "messages": [system, { "role": "user", "content": "." }], "stream": false, "max_tokens": 1 });
    // Named one by one, so a field nobody thought of is not sent.
    for shapes in ["model", "tools", "chat_template_kwargs", "reasoning_effort", "think"] {
        if let Some(v) = body.get(shapes) {
            start[shapes] = v.clone();
        }
    }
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

    /// `body` is about to be sent to `target` for this harness. `may`: its beginning is fixed and the model may be read
    /// ahead for. If not, what was kept of this harness before goes too.
    fn remember(&self, grant: &Grant, named: &str, target: &Target, body: &Value, may: bool) {
        let kept = may.then(|| beginning(body)).flatten();
        let mut seen = self.held();
        let reading = seen.get(&grant.harness).is_some_and(|s| s.reading);
        match kept {
            Some(beginning) => {
                let (account, model, base_url) = (target.account.clone(), target.model.clone(), target.base_url.clone());
                seen.insert(grant.harness.clone(), Seen { grant: grant.clone(), named: named.into(), account, model, base_url, beginning, last: Instant::now(), reading });
            }
            None => drop(seen.remove(&grant.harness)),
        }
        drop(seen);
        self.done.notify_all();
    }

    fn kept(&self, harness: &str) -> Option<Seen> {
        self.held().get(harness).cloned()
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

    /// Wait for a reading of this harness's beginning by this very model. True if it waited.
    fn settle(&self, harness: &str, target: &Target) -> bool {
        let under_way = |s: &mut HashMap<String, Seen>| s.get(harness).is_some_and(|s| s.reading && s.is_for(target));
        let mut seen = self.held();
        let waits = under_way(&mut seen);
        if waits {
            drop(self.done.wait_timeout_while(seen, MOST, under_way));
        }
        waits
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
        // Where it would go now, by the same rules as the request itself; anywhere else, nothing is sent. Asked before
        // the reading begins: a name can take long to look up, and no question waits for that.
        let Some(target) = ahead.kept(harness).and_then(|s| self.reads_for(&s)) else { return false };
        let Some(s) = ahead.begin(harness, still_there) else { return false };
        let _reading = Reading(ahead, harness);
        if !s.is_for(&target) {
            return false;
        }
        let began = Instant::now();
        if self.accounts.private_mode() {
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

impl Gateway {
    /// Where a kept beginning may be read now, if anywhere.
    fn reads_for(&self, s: &Seen) -> Option<Target> {
        if self.accounts.private_mode() {
            return None;
        }
        let target = crate::server::route_call(self.accounts.as_ref(), &s.grant, &s.named, |_| {}).ok()?.target;
        (s.is_for(&target) && !self.accounts.forwards_elsewhere(&target) && at_home(&target)).then_some(target)
    }

    /// A request is about to be sent: wait for the reading of its own beginning, if the same model is at it, and keep
    /// this one's. After a wait the call is routed again, for the person may have closed something meanwhile.
    pub(crate) fn after_reading(&self, grant: &Grant, req: &Request, named: &str, target: Target, body: &Value) -> Result<Target, Refusal> {
        let target = if SHARED.settle(&grant.harness, &target) { self.resolve_again(grant, named, &target).map(|fresh| Target { reasoning: target.reasoning, efforts: target.efforts.clone(), ..fresh })? } else { target };
        let may = fixed(grant, req) && (target.local || keyless(&target)) && !self.accounts.forwards_elsewhere(&target);
        SHARED.remember(grant, named, &target, body, may);
        Ok(target)
    }
}

#[cfg(test)]
#[path = "ahead_tests.rs"]
mod tests;
