//! A gateway worker serves one synchronous request, including its waits and
//! resends. Scope cancellation to that request, never the account or harness.
use crate::{hold::Holds, Gateway};
use std::cell::RefCell;
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;
use yantrik_ml::CutFlag;

#[derive(Default)]
pub(crate) struct Active(Mutex<Vec<Weak<Call>>>);

pub(crate) struct Call {
    pub(crate) started: std::time::Instant,
    client: Option<TcpStream>,
    cancel: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    sockets: Arc<CutFlag>,
    agent: OnceLock<String>,
    /// The harness whose grant this call came in on: whose thinking blocks are kept and read (#2110).
    harness: OnceLock<String>,
    /// The account's entry says the old way (`chat/completions`), for the account this call is sent to.
    old_way: std::sync::atomic::AtomicBool,
    /// How many kept thinking blocks the provider left out of this call's request.
    thinking_dropped: Arc<std::sync::atomic::AtomicU32>,
    /// What the one send after a personal press must go to, and nothing else.
    pinned: OnceLock<Pin>,
    /// What this call named before any move (`<account>/<model>`).
    requested: OnceLock<String>,
    /// The run the harness labelled this call with, when the label held.
    run: OnceLock<crate::quiet::Label>,
    /// How many drops in a row before anything was shown this call is the harness's ordinary retry of.
    chain: OnceLock<u8>,
    /// The answer was cut before anything of it was shown: nothing of this call is in the reply.
    unshown: OnceLock<()>,
    /// The sockets of this call's upstream send alone, so a quiet or cut answer can be ended
    /// without closing the harness's own connection.
    upstream: Mutex<Option<Arc<CutFlag>>>,
    holds: Weak<Holds>,
    waiting: Mutex<()>,
    changed: Condvar,
}

impl Call {
    pub(crate) fn tracked(&self) -> bool {
        self.agent.get().is_some()
    }

    /// The gateway handles one HTTP request per socket. While the caller
    /// waits for headers any EOF, error or additional input ends the hold.
    pub(crate) fn connected(&self) -> bool {
        if self.sockets.is_cut() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let Some(client) = &self.client else { return false };
            let mut fd = libc::pollfd { fd: client.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one live descriptor, one writable pollfd, zero timeout.
            unsafe { libc::poll(&mut fd, 1, 0) == 0 }
        }
        #[cfg(not(unix))]
        false
    }

    fn cancel(&self) {
        self.sockets.cut();
        self.cut_upstream();
        let _guard = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        self.changed.notify_all();
        if let Some(holds) = self.holds.upgrade() {
            holds.cards.wake_cancelled();
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Call>>> = const { RefCell::new(None) };
}

pub(crate) struct Scope(Option<Arc<Call>>);

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.set(self.0.take());
    }
}

impl Gateway {
    pub(crate) fn register_call(&self, client: &TcpStream) -> Option<Scope> {
        let call = Arc::new(Call {
            started: std::time::Instant::now(),
            client: client.try_clone().ok(),
            cancel: OnceLock::new(),
            agent: OnceLock::new(),
            harness: OnceLock::new(),
            old_way: std::sync::atomic::AtomicBool::new(true),
            thinking_dropped: Default::default(),
            pinned: OnceLock::new(),
            requested: OnceLock::new(),
            run: OnceLock::new(),
            chain: OnceLock::new(),
            unshown: OnceLock::new(),
            upstream: Mutex::new(None),
            sockets: Arc::default(), holds: Arc::downgrade(&self.holds),
            waiting: Mutex::default(), changed: Condvar::new(),
        });
        if !call.sockets.register(client) {
            return None;
        }
        let mut active = self.holds.active.0.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|c| c.strong_count() != 0);
        active.push(Arc::downgrade(&call));
        Some(Scope(CURRENT.replace(Some(call))))
    }

    pub fn cancel_agent(&self, agent: &str) {
        self.holds.cuts.forget(agent);
        let active = self.holds.active.0.lock().unwrap_or_else(|e| e.into_inner());
        for call in active.iter().filter_map(Weak::upgrade) {
            if call.agent.get().is_some_and(|a| a == agent) {
                call.cancel();
            }
        }
    }

    /// Publish Private first. Registrations which miss this snapshot must
    /// then pass the live Private gate before they can send.
    pub fn cancel_all(&self) {
        self.holds.cuts.clear();
        let calls = std::mem::take(&mut *self.holds.active.0.lock().unwrap_or_else(|e| e.into_inner()));
        for call in calls.into_iter().filter_map(|c| c.upgrade()) {
            call.cancel();
        }
    }
}

impl Call {
    /// Close this call's provider connection and nothing else: the harness's socket stays.
    pub(crate) fn cut_upstream(&self) {
        if let Some(flag) = self.upstream.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            flag.cut();
        }
    }
}

/// The flag the next provider connection of this call registers its sockets with. It is cut when
/// the call is stopped (Stop, Private, a lost client) or when only the provider side is ended.
pub(crate) fn upstream_flag() -> Arc<CutFlag> {
    let flag = Arc::new(CutFlag::default());
    if let Some(call) = current() {
        *call.upstream.lock().unwrap_or_else(|e| e.into_inner()) = Some(flag.clone());
        // A cut that came between the caller's check and now still reaches this send.
        if call.sockets.is_cut() {
            flag.cut();
        }
    }
    flag
}


/// What a personal press may send to: the model the call named, the one that answered, and where.
#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub requested: String,
    pub answered: String,
    pub base_url: String,
}

pub(crate) fn pin(pin: Pin) {
    if let Some(call) = current() {
        let _ = call.pinned.set(pin);
    }
}

pub(crate) fn pinned() -> Option<Pin> {
    current().and_then(|c| c.pinned.get().cloned())
}

pub(crate) fn agent() -> Option<String> {
    current().and_then(|c| c.agent.get().cloned())
}

/// The way the entry of the account this call goes to asks for (#2110); a resend of the call goes to the same account.
pub(crate) fn note_old_way(old: bool) {
    if let Some(call) = current() {
        call.old_way.store(old, std::sync::atomic::Ordering::Relaxed);
    }
}

pub(crate) fn old_way() -> crate::messages::Way {
    match current().is_none_or(|c| c.old_way.load(std::sync::atomic::Ordering::Relaxed)) {
        true => crate::messages::Way::ChatCompletions,
        false => crate::messages::Way::Messages,
    }
}

/// The grant's own harness: unlike [`agent`], it is there outside a running turn too.
pub(crate) fn harness() -> Option<String> {
    current().and_then(|c| c.harness.get().cloned())
}

pub(crate) fn note_harness(harness: &str) {
    if let Some(call) = current() {
        let _ = call.harness.set(harness.to_string());
    }
}

/// The one counter of this call: every send of it (a resend, a move) adds the provider's dropped thinking blocks to it, and the call's log
/// line reads it once at the end. Outside a call, a counter of its own.
pub(crate) fn thinking_counter() -> Arc<std::sync::atomic::AtomicU32> {
    current().map(|c| c.thinking_dropped.clone()).unwrap_or_default()
}

pub(crate) fn thinking_dropped() -> u32 {
    current().map_or(0, |c| c.thinking_dropped.load(std::sync::atomic::Ordering::Relaxed))
}

pub(crate) fn note_requested(id: String) {
    if let Some(call) = current() {
        let _ = call.requested.set(id);
    }
}

pub(crate) fn note_run(run: crate::quiet::Label) {
    if let Some(call) = current() {
        let _ = call.run.set(run);
    }
}

pub(crate) fn run() -> Option<crate::quiet::Label> {
    current().and_then(|c| c.run.get().copied())
}

pub(crate) fn requested() -> Option<String> {
    current().and_then(|c| c.requested.get().cloned())
}

pub(crate) fn note_chain(drops: u8) {
    if let Some(call) = current() {
        let _ = call.chain.set(drops);
    }
}

pub(crate) fn note_unshown() {
    if let Some(call) = current() {
        let _ = call.unshown.set(());
    }
}

pub(crate) fn unshown() -> bool {
    current().is_some_and(|c| c.unshown.get().is_some())
}

pub(crate) fn chain() -> u8 {
    current().and_then(|c| c.chain.get().copied()).unwrap_or(0)
}

pub(crate) fn end_upstream_of_current() {
    if let Some(call) = current() {
        call.cut_upstream();
    }
}

pub(crate) fn current() -> Option<Arc<Call>> {
    CURRENT.with_borrow(Clone::clone)
}

pub(crate) fn sockets() -> Arc<CutFlag> {
    current().map(|c| c.sockets.clone()).unwrap_or_default()
}

pub(crate) fn cancelled() -> bool {
    current().is_some_and(|c| c.sockets.is_cut())
}

pub(crate) fn cancel_handle() -> Option<Arc<dyn Fn() + Send + Sync>> {
    let call = current()?;
    let weak = Arc::downgrade(&call);
    Some(call.cancel.get_or_init(|| Arc::new(move || {
        if let Some(call) = weak.upgrade() {
            call.cancel();
        }
    })).clone())
}

pub(crate) fn wait(d: Duration) {
    let Some(call) = current() else { return std::thread::sleep(d) };
    let guard = call.waiting.lock().unwrap_or_else(|e| e.into_inner());
    let _result = call.changed.wait_timeout_while(guard, d, |_| !call.sockets.is_cut());
}

pub(crate) fn identify(agent: String) {
    if let Some(c) = current() {
        let _ = c.agent.set(agent);
    }
}

/// The upstream may end an SSE stream with clean TCP EOF in the middle
/// of a token. Observe only bytes written to the adapter. Never retain
/// the answer, and never accept a marker inside a JSON string.
pub(crate) struct Delivery<'a, W> {
    pub out: &'a mut W,
    pub done: bool,
    pub stream: bool,
    pub line: Vec<u8>,
    pub body: bool,
    pub marker: bool,
    pub failed: bool,
}

impl<W: std::io::Write> std::io::Write for Delivery<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = self.out.write(bytes).inspect_err(|_| self.failed = true)?;
        for part in bytes[..n].split_inclusive(|b| *b == b'\n') {
            if self.done || (self.body && !self.stream) { break; }
            let room = 128 - self.line.len();
            self.line.extend_from_slice(&part[..part.len().min(room)]);
            if !part.ends_with(b"\n") { continue; }
            let line = self.line.trim_ascii();
            if !self.body {
                if line.starts_with(b"Content-Type:") {
                    self.stream = line.windows(12).any(|s| s.eq_ignore_ascii_case(b"event-stream"));
                }
                self.body = line.is_empty();
            } else if line.is_empty() {
                self.done = self.marker;
            } else if let Some(data) = line.strip_prefix(b"data:") {
                self.marker = data.trim_ascii() == b"[DONE]";
            }
            self.line.clear();
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush().inspect_err(|_| self.failed = true)
    }
}
