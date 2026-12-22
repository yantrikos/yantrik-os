//! An answer that goes quiet or is cut off (#1888, provider recovery 2).
//!
//! The gateway reads an event stream through [`Watched`]. It does three things the bare copy did not:
//!
//! 1. It knows *why* a stream ended ([`End`]): finished, cut by the provider, quiet and ended by the
//!    person's press, or the client gone. A stream that stops without its own end (`[DONE]` or a
//!    finish reason) is a cut, whether the socket broke or closed cleanly.
//! 2. A cut is never passed on as a bare end of stream. Pi retries on one by itself (three tries) and
//!    Hermes turns a clean one into a "length" stub it then continues, which joins the old text to
//!    the new (a stray `31` in 1 to 400). The harness is given one error event instead, in words
//!    neither of them continues from, and the provider side is closed.
//! 3. After a quiet stretch it tells the desktop ([`crate::Accounts::quiet_line`]) so the turn's own
//!    line can say "No reply for 45 seconds." with Stop and Try again. Nothing is cut by itself.
//!
//! The harness then asks again from the start (Pi by its own retry, Hermes before any text by its
//! own). That request is **held** ([`Cuts`]) until the person presses, or goes straight through when
//! the press already came from the quiet line: one press authorises exactly one send, to the model
//! that was answering, and nothing after Stop or Private. A turn that had started a tool call is left
//! exactly as it was: no error event, no button.
//!
//! No timer at rest: a call waits only while it is open, and the count runs only while it is quiet.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Quiet before the first answer byte, for an account off this computer. Under the shortest limit a
/// client acts on alone (Hermes's own 120 s read timeout for a cloud base URL, Pi's 300 s body idle
/// timeout), so the person is told before either gives up.
pub const FIRST_REMOTE: Duration = Duration::from_secs(60);
/// Quiet before the first answer byte, for a model on this computer or network. A local model can
/// take minutes to its first token. This clears Hermes's 180 s stale-stream base, so a 75 s first
/// token is never called broken.
pub const FIRST_LOCAL: Duration = Duration::from_secs(180);
/// Quiet between answer bytes. A thinking model can be quiet for long, so this only speaks.
pub const BETWEEN: Duration = Duration::from_secs(45);
/// While a call is quiet the client is sent a comment line this often, so Pi's idle timer (300 s)
/// cannot fire its own retry under the person's question.
pub const KEEP_ALIVE: Duration = Duration::from_secs(60);
/// A cut answer's retry, or a pressed one, is looked for this long. Pi retries after 2 s, 4 s, 8 s.
pub const WINDOW: Duration = Duration::from_secs(60);
/// Undelivered chunks the reader may run ahead of a slow client.
const AHEAD: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    pub first: Duration,
    pub between: Duration,
}

impl Patience {
    pub fn for_target(local: bool) -> Patience {
        Patience { first: if local { FIRST_LOCAL } else { FIRST_REMOTE }, between: BETWEEN }
    }
}

/// How a stream ended. The call log keeps it as the call's outcome ([`End::outcome`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Finished,
    /// The provider's connection broke, or closed without ending the stream.
    ProviderCut,
    /// It was quiet, and the person pressed Try again.
    QuietEnded,
    /// Nobody was reading any more (Stop, Private, the harness left).
    ClientGone,
}

impl End {
    pub fn outcome(self) -> &'static str {
        match self {
            End::Finished => "",
            End::ProviderCut => "upstream_cut_off",
            End::QuietEnded => "quiet_ended",
            End::ClientGone => "harness_left",
        }
    }
}

/// The error event a cut answer ends with. "Connection lost" so a client that does retry (Pi, and
/// Hermes before any text) does so once, into the held question; it contains none of the words Pi
/// treats as a spent allowance.
pub const CUT_EVENT: &str = "data: {\"error\":{\"message\":\"Connection lost: the answer was cut off.\",\"type\":\"answer_cut\",\"code\":\"answer_cut\"}}\n\n";

/// What a line of an event stream is.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// Keep-alive comment, empty chunk, blank line, a field that carries no answer.
    Nothing,
    Answer,
    Tool,
    /// `finish_reason` or `[DONE]`: the provider said the answer is complete.
    Finish,
}

fn classify(line: &[u8]) -> Line {
    let line = line.trim_ascii();
    if line.is_empty() || line[0] == b':' {
        return Line::Nothing;
    }
    let Some(data) = line.strip_prefix(b"data:") else { return Line::Nothing };
    let data = data.trim_ascii();
    if data.is_empty() {
        return Line::Nothing;
    }
    if data == b"[DONE]" {
        return Line::Finish;
    }
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return Line::Answer };
    if !v["error"].is_null() {
        return Line::Answer;
    }
    let Some(choice) = v["choices"].as_array().and_then(|c| c.first()) else {
        // A usage-only chunk ends the stream; an object with nothing in it is an empty chunk.
        return if v["usage"].is_null() { Line::Nothing } else { Line::Finish };
    };
    let delta = &choice["delta"];
    if !delta["tool_calls"].is_null() || !delta["function_call"].is_null() {
        return Line::Tool;
    }
    let said = |k: &str| delta[k].as_str().is_some_and(|s| !s.is_empty());
    if said("content") || said("reasoning_content") || said("reasoning") || said("refusal") {
        return Line::Answer;
    }
    if !choice["finish_reason"].is_null() {
        return Line::Finish;
    }
    Line::Nothing
}

/// Reads an event stream line by line, as it arrives, keeping only what it needs to know.
#[derive(Default)]
pub(crate) struct Scan {
    carry: Vec<u8>,
    pub tools: bool,
    pub finished: bool,
}

impl Scan {
    /// Whether these bytes carry any part of an answer. Keep-alives and empty chunks do not.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        let mut answered = false;
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            self.carry.extend_from_slice(&part[..part.len().min(64 * 1024 - self.carry.len().min(64 * 1024))]);
            if !part.ends_with(b"\n") {
                continue;
            }
            match classify(&self.carry) {
                Line::Nothing => {}
                Line::Answer => answered = true,
                Line::Tool => (self.tools, answered) = (true, true),
                Line::Finish => (self.finished, answered) = (true, true),
            }
            self.carry.clear();
        }
        answered
    }
}

/// A press on the quiet line. The desktop holds it for Try again; the gateway's reader wakes on it.
#[derive(Default)]
pub struct Pressed {
    flag: AtomicBool,
    wake: Mutex<Option<Arc<Shared>>>,
}

impl Pressed {
    /// Asks the call to end now and the harness to ask again. True once, for the first press.
    pub fn press(&self) -> bool {
        if self.flag.swap(true, Ordering::SeqCst) {
            return false;
        }
        if let Some(shared) = self.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            shared.nudge();
        }
        true
    }

    fn pressed(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// What the desktop is told when a call has been quiet for its threshold.
pub struct QuietCall {
    /// The handle the gateway registered for this call's Stop.
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    /// When the last answer byte came (or the call began): "No reply for N seconds" counts from it.
    pub since: Instant,
    /// Whether Try again may be offered: the harness will ask again by itself after the end, and no
    /// tool call had started in this answer.
    pub can_retry: bool,
    pub press: Arc<Pressed>,
}

struct Chunks {
    queue: VecDeque<Vec<u8>>,
    eof: bool,
    broke: bool,
    closed: bool,
}

pub(crate) struct Shared {
    state: Mutex<Chunks>,
    changed: Condvar,
}

impl Shared {
    fn nudge(&self) {
        let _guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.changed.notify_all();
    }
}

/// What the gateway reads back after the stream: how it ended, and what the answer held.
#[derive(Default)]
pub(crate) struct Note {
    end: Mutex<Option<End>>,
    pub tools: AtomicBool,
    pub answered: AtomicBool,
    /// The person pressed Try again on the quiet line.
    pub pressed: AtomicBool,
    pub bytes: AtomicU64,
}

impl Note {
    pub fn end(&self) -> Option<End> {
        *self.end.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn set(&self, end: End) {
        self.end.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(end);
    }
}

/// Whom the stream is for and what it may do while quiet.
pub(crate) struct Quiet {
    pub patience: Patience,
    pub accounts: Arc<dyn crate::Accounts>,
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    /// Pi asks again by itself after any cut. Hermes does before its first text only.
    pub retries_after_text: bool,
    /// This stream is the one send a press paid for: its first answer byte replaces the half answer.
    pub replaces: bool,
    pub connected: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Ends the provider side of this call only, never the harness's connection.
    pub end_upstream: Arc<dyn Fn() + Send + Sync>,
    pub cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(crate) struct Watched {
    shared: Arc<Shared>,
    note: Arc<Note>,
    cfg: Quiet,
    scan: Scan,
    pending: Vec<u8>,
    at: usize,
    answered: bool,
    since: Instant,
    last_keep: Instant,
    line: Option<(Box<dyn Send>, Arc<Pressed>)>,
    done: bool,
}

impl Watched {
    pub fn new(mut body: Box<dyn Read + Send>, cfg: Quiet) -> (Watched, Arc<Note>) {
        let shared = Arc::new(Shared {
            state: Mutex::new(Chunks { queue: VecDeque::new(), eof: false, broke: false, closed: false }),
            changed: Condvar::new(),
        });
        let reader = shared.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                let read = body.read(&mut buf);
                let mut s = reader.state.lock().unwrap_or_else(|e| e.into_inner());
                match read {
                    Ok(0) => s.eof = true,
                    Ok(n) => {
                        // A slow client holds the provider back; it never makes memory grow.
                        while s.queue.len() >= AHEAD && !s.closed {
                            s = reader.changed.wait(s).unwrap_or_else(|e| e.into_inner());
                        }
                        s.queue.push_back(buf[..n].to_vec());
                    }
                    Err(_) => s.broke = true,
                }
                reader.changed.notify_all();
                if s.eof || s.broke || s.closed {
                    return;
                }
            }
        });
        let note = Arc::new(Note::default());
        let now = Instant::now();
        (
            Watched {
                shared, note: note.clone(), cfg, scan: Scan::default(), pending: Vec::new(), at: 0, answered: false,
                since: now, last_keep: now, line: None, done: false,
            },
            note,
        )
    }

    fn limit(&self) -> Duration {
        if self.answered { self.cfg.patience.between } else { self.cfg.patience.first }
    }

    /// The harness is given the error event and then a clean end; the call is over either way.
    fn finish(&mut self, end: End) {
        self.note.set(end);
        self.line = None;
        self.done = true;
        (self.cfg.end_upstream)();
        // A tool call that had started is left as it always was: no event, no second try.
        if !self.note.tools.load(Ordering::SeqCst) && matches!(end, End::ProviderCut | End::QuietEnded) {
            self.pending = CUT_EVENT.as_bytes().to_vec();
            self.at = 0;
        }
    }

    fn quiet(&mut self) {
        let press = Arc::new(Pressed::default());
        *press.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.shared.clone());
        let can_retry = (!self.answered || self.cfg.retries_after_text) && !self.scan.tools;
        let guard = self.cfg.accounts.quiet_line(QuietCall {
            cancel: self.cfg.cancel.clone(),
            since: self.since,
            can_retry,
            press: press.clone(),
        });
        self.last_keep = Instant::now();
        self.line = guard.map(|g| (g, press));
    }
}

impl Read for Watched {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.at < self.pending.len() {
                let n = out.len().min(self.pending.len() - self.at);
                out[..n].copy_from_slice(&self.pending[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            self.pending.clear();
            self.at = 0;
            if self.done {
                // The cut left no end for a tool call: the harness sees the break itself.
                return if self.note.end() == Some(End::ProviderCut) && self.note.tools.load(Ordering::SeqCst) {
                    Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the answer was cut off"))
                } else {
                    Ok(0)
                };
            }
            // Stop and Private come first, whatever is still queued: nothing more is written and
            // nothing is asked again.
            if (self.cfg.cancelled)() || !(self.cfg.connected)() {
                let end = if self.line.is_some() && (self.cfg.cancelled)() { End::QuietEnded } else { End::ClientGone };
                self.note.set(end);
                self.line = None;
                self.done = true;
                (self.cfg.end_upstream)();
                return Err(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "stopped"));
            }
            let mut s = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(chunk) = s.queue.pop_front() {
                self.shared.changed.notify_all();
                drop(s);
                if self.scan.feed(&chunk) {
                    if !self.answered && self.cfg.replaces && !self.cfg.accounts.answer_restarted(&self.cfg.cancel) {
                        // The half answer could not be replaced: nothing of this one is written.
                        self.finish(End::ProviderCut);
                        continue;
                    }
                    self.answered = true;
                    self.since = Instant::now();
                    self.line = None;
                    self.note.answered.store(true, Ordering::SeqCst);
                }
                self.note.tools.fetch_or(self.scan.tools, Ordering::SeqCst);
                self.note.bytes.fetch_add(chunk.len() as u64, Ordering::SeqCst);
                self.pending = chunk;
                continue;
            }
            if s.eof || s.broke {
                let eof = s.eof;
                drop(s);
                if eof && self.scan.finished {
                    self.note.set(End::Finished);
                    self.done = true;
                } else {
                    self.finish(End::ProviderCut);
                }
                continue;
            }
            if self.line.as_ref().is_some_and(|(_, press)| press.pressed()) {
                drop(s);
                self.note.pressed.store(true, Ordering::SeqCst);
                self.finish(End::QuietEnded);
                continue;
            }
            // Wait for the next thing that can change: a chunk, a press, the end, the threshold, or
            // (only while quiet) the next keep-alive. Nothing runs when the call is not open.
            let now = Instant::now();
            let wake = if self.line.is_none() {
                let left = self.limit().saturating_sub(now.saturating_duration_since(self.since));
                if left.is_zero() {
                    drop(s);
                    self.quiet();
                    continue;
                }
                left
            } else {
                let due = KEEP_ALIVE.saturating_sub(now.saturating_duration_since(self.last_keep));
                if due.is_zero() {
                    drop(s);
                    self.last_keep = Instant::now();
                    self.pending = b": keep-alive\n\n".to_vec();
                    continue;
                }
                due
            };
            // Re-check cancellation and the client at least once a second while waiting.
            let (guard, _) = self
                .shared
                .changed
                .wait_timeout(s, wake.min(Duration::from_secs(1)))
                .unwrap_or_else(|e| e.into_inner());
            drop(guard);
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if self.note.end().is_none() {
            self.note.set(End::ClientGone);
            (self.cfg.end_upstream)();
        }
        let mut s = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        s.closed = true;
        self.shared.changed.notify_all();
    }
}

/// A fingerprint of what a turn asked, never the text: the last user message.
pub(crate) fn digest(body: &Value) -> Option<[u8; 32]> {
    let m = body.get("messages")?.as_array()?.iter().rev().find(|m| m["role"] == "user")?;
    let text = m["content"].as_str().map(str::to_owned).or_else(|| {
        let parts = m["content"].as_array()?;
        Some(parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"))
    })?;
    Some(Sha256::digest(text.as_bytes()).into())
}

/// One cut answer waiting for its harness to ask again.
struct Cut {
    agent: String,
    digest: [u8; 32],
    /// `<account>/<model>` that was answering: the only one a press may send to.
    model: String,
    pressed: bool,
    at: Instant,
}

/// The cut answers, in memory, as a name, a hash and an instant each. At most a few at once.
#[derive(Default)]
pub struct Cuts {
    open: Mutex<Vec<Cut>>,
    patience: Mutex<Option<Patience>>,
    window: Mutex<Option<Duration>>,
}

const MAX_CUTS: usize = 16;

impl Cuts {
    pub(crate) fn record(&self, agent: &str, digest: [u8; 32], model: String, pressed: bool) {
        let window = self.window();
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|c| c.at.elapsed() < window && c.agent != agent);
        if open.len() >= MAX_CUTS {
            open.remove(0);
        }
        open.push(Cut { agent: agent.into(), digest, model, pressed, at: Instant::now() });
    }

    /// The cut this request asks again for, if there is one that is still open. Taken: it is used up
    /// whether or not the person presses.
    pub(crate) fn take(&self, agent: &str, digest: [u8; 32]) -> Option<(String, bool)> {
        let window = self.window();
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|c| c.at.elapsed() < window);
        let i = open.iter().position(|c| c.agent == agent && c.digest == digest)?;
        let c = open.remove(i);
        Some((c.model, c.pressed))
    }

    /// Stop on one agent.
    pub(crate) fn forget(&self, agent: &str) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| c.agent != agent);
    }

    /// Private mode.
    pub(crate) fn clear(&self) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub(crate) fn patience(&self, local: bool) -> Patience {
        self.patience.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(|| Patience::for_target(local))
    }

    fn window(&self) -> Duration {
        self.window.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(WINDOW)
    }

    #[cfg(test)]
    pub(crate) fn hurry(&self, patience: Patience) {
        *self.patience.lock().unwrap() = Some(patience);
    }
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
