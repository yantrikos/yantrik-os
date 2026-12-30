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
/// A cut turn's later requests end at once for as long as its Try again lasts.
const MARK_WINDOW: Duration = Duration::from_secs(300);
/// Undelivered chunks the reader may run ahead of a slow client.
const AHEAD: usize = 8;
/// The longest event that may wait for its blank line.
const MAX_EVENT: usize = 1024 * 1024;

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

/// The comment line the translation of Claude's own API writes while the answer is silent (a ping, an empty piece, a held tool call): a
/// sign of life that counts as part of the answer for the count of quiet. An upstream's own comment does not.
pub(crate) const WORKING: &str = ": working";

/// What a line of an event stream carries.
#[derive(Debug, Default, PartialEq, Eq)]
struct Line {
    /// Part of an answer, for the count of quiet: thinking and an error event are, a keep-alive
    /// comment, an empty chunk or a blank line is not.
    answer: bool,
    /// Text or a tool call reached the harness. Thinking alone is nothing shown.
    shown: bool,
    tool: bool,
    /// `finish_reason` or `[DONE]`: the provider said the answer is complete. Recorded on its own,
    /// whatever else the same chunk carries.
    finish: bool,
    /// A usage event alone: the end, if something was answered before it and nothing comes after.
    usage: bool,
}

fn classify(line: &[u8]) -> Line {
    let line = line.trim_ascii();
    let some = |answer, tool, finish| Line { answer, shown: false, tool, finish, usage: false };
    if line == WORKING.as_bytes() {
        return some(true, false, false);
    }
    if line.is_empty() || line[0] == b':' {
        return Line::default();
    }
    let Some(data) = line.strip_prefix(b"data:") else { return Line::default() };
    let data = data.trim_ascii();
    if data.is_empty() {
        return Line::default();
    }
    if data == b"[DONE]" {
        return some(true, false, true);
    }
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return some(true, false, false) };
    if !v["error"].is_null() {
        return some(true, false, false);
    }
    let Some(choice) = v["choices"].as_array().and_then(|c| c.first()) else {
        // An object with nothing in it is an empty chunk.
        return if v["usage"].is_null() { Line::default() } else { Line { usage: true, ..some(true, false, false) } };
    };
    let delta = &choice["delta"];
    let tool = !delta["tool_calls"].is_null() || !delta["function_call"].is_null();
    let said = |k: &str| delta[k].as_str().is_some_and(|s| !s.is_empty());
    // Some providers send the text as a list of parts.
    let parts = delta["content"].as_array();
    let text_part = |p: &Value| p["text"].as_str().is_some_and(|s| !s.is_empty());
    let shown = said("content") || said("refusal") || parts.is_some_and(|p| p.iter().any(text_part));
    let thinking = said("reasoning_content") || said("reasoning") || parts.is_some_and(|p| !p.is_empty());
    // Only a reason that says something is a finish.
    let finish = choice["finish_reason"].as_str().is_some_and(|r| !r.is_empty());
    Line { shown: shown || tool, ..some(tool || shown || thinking || finish, tool, finish) }
}

/// Reads an event stream line by line, as it arrives, keeping only what it needs to know.
#[derive(Default)]
pub(crate) struct Scan {
    carry: Vec<u8>,
    pub tools: bool,
    pub shown: bool,
    pub finished: bool,
    /// `finished` rests on a usage event only: more of the answer takes it back.
    by_usage: bool,
}

impl Scan {
    /// Whether these bytes carry any part of an answer. Keep-alives and empty chunks do not.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        let mut answered = false;
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            self.carry.extend_from_slice(&part[..part.len().min(MAX_EVENT - self.carry.len().min(MAX_EVENT))]);
            if !part.ends_with(b"\n") {
                continue;
            }
            let line = classify(&self.carry);
            answered |= line.answer;
            self.shown |= line.shown;
            self.tools |= line.tool;
            if line.finish {
                self.finished = true;
                self.by_usage = false;
            } else if line.usage {
                self.by_usage |= !self.finished && self.shown;
                self.finished |= self.shown;
            } else if line.answer && self.by_usage {
                self.finished = false;
                self.by_usage = false;
            }
            self.carry.clear();
        }
        answered
    }
}

/// How much of `bytes` is whole events: up to and including the last blank line.
fn whole(bytes: &[u8]) -> usize {
    let at = |pat: &[u8]| bytes.windows(pat.len()).rposition(|w| w == pat).map(|i| i + pat.len());
    at(b"\n\n").max(at(b"\r\n\r\n")).unwrap_or(0)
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
    fn new() -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(Chunks { queue: VecDeque::new(), eof: false, broke: false, closed: false }),
            changed: Condvar::new(),
        })
    }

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
    /// Text or a tool call reached the harness.
    pub shown: AtomicBool,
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
    /// Run before the error event is written, so the next ask of the harness already finds the cut:
    /// `(shown, pressed)`.
    pub on_cut: Arc<dyn Fn(bool, bool) + Send + Sync>,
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
    /// Bytes of an event that is not whole yet: forwarded when it is, dropped on a cut.
    held: Vec<u8>,
    pending: Vec<u8>,
    at: usize,
    answered: bool,
    since: Instant,
    last_keep: Instant,
    /// This quiet stretch was announced (whatever the desktop answered): never asked again, and the
    /// keep-alives run.
    quiet_on: bool,
    line: Option<(Box<dyn Send>, Arc<Pressed>)>,
    done: bool,
}

impl Watched {
    pub fn new(mut body: Box<dyn Read + Send>, cfg: Quiet) -> (Watched, Arc<Note>) {
        let shared = Shared::new();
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
                shared, note: note.clone(), cfg, scan: Scan::default(), held: Vec::new(), pending: Vec::new(), at: 0,
                answered: false, since: now, last_keep: now, quiet_on: false, line: None, done: false,
            },
            note,
        )
    }

    fn limit(&self) -> Duration {
        if self.answered { self.cfg.patience.between } else { self.cfg.patience.first }
    }

    /// The harness is given the error event and then a clean end. An event the cut left half written
    /// is dropped, so the error is never joined to it.
    fn finish(&mut self, end: End) {
        self.note.set(end);
        self.line = None;
        self.done = true;
        (self.cfg.end_upstream)();
        self.held.clear();
        // What was whole and not yet written still goes first.
        self.pending.drain(..self.at.min(self.pending.len()));
        self.at = 0;
        if matches!(end, End::ProviderCut | End::QuietEnded) {
            (self.cfg.on_cut)(self.note.shown.load(Ordering::SeqCst), self.note.pressed.load(Ordering::SeqCst));
            self.pending.extend_from_slice(CUT_EVENT.as_bytes());
        }
    }

    /// The stream ended whole: what is held goes out with it.
    fn complete(&mut self) {
        self.note.set(End::Finished);
        self.line = None;
        self.done = true;
        self.pending = std::mem::take(&mut self.held);
        self.at = 0;
    }

    fn quiet(&mut self) {
        let press = Arc::new(Pressed::default());
        *press.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.shared.clone());
        // The host decides: not after an action, and a shown answer is retried as a new attempt.
        let can_retry = true;
        let guard = self.cfg.accounts.quiet_line(QuietCall {
            cancel: self.cfg.cancel.clone(),
            since: self.since,
            can_retry,
            press: press.clone(),
        });
        self.quiet_on = true;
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
                return Ok(0);
            }
            // Stop and Private come first, whatever is still queued: nothing more is written and
            // nothing is asked again. A stream that had already said it was complete stays complete.
            if (self.cfg.cancelled)() || !(self.cfg.connected)() {
                if self.scan.finished {
                    self.complete();
                    continue;
                }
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
                    self.answered = true;
                    self.since = Instant::now();
                    self.line = None;
                    self.quiet_on = false;
                    self.note.answered.store(true, Ordering::SeqCst);
                }
                self.note.tools.fetch_or(self.scan.tools, Ordering::SeqCst);
                self.note.shown.fetch_or(self.scan.shown, Ordering::SeqCst);
                self.note.bytes.fetch_add(chunk.len() as u64, Ordering::SeqCst);
                // Only whole events go on; the rest waits for its end (or is dropped on a cut).
                self.held.extend_from_slice(&chunk);
                let n = whole(&self.held);
                self.pending = self.held.drain(..n).collect();
                if self.held.len() > MAX_EVENT {
                    // An event with no end in sight is a broken stream, not a long answer.
                    self.finish(End::ProviderCut);
                }
                continue;
            }
            if s.eof || s.broke {
                drop(s);
                // `finish_reason` or `[DONE]` is recorded on its own: once the provider said it was
                // complete, however the connection then ends, it is complete.
                if self.scan.finished {
                    self.complete();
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
            let wake = if !self.quiet_on {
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

/// The quiet watch over a send that has not answered yet, before response headers: the same line,
/// with Try again, counted from the send.
pub(crate) struct SendWatch {
    shared: Arc<Shared>,
    press: Arc<Pressed>,
}

impl SendWatch {
    pub fn start(
        patience: Duration,
        accounts: Arc<dyn crate::Accounts>,
        cancel: Arc<dyn Fn() + Send + Sync>,
        end_upstream: Arc<dyn Fn() + Send + Sync>,
    ) -> SendWatch {
        let shared = Shared::new();
        let press = Arc::new(Pressed::default());
        *press.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(shared.clone());
        let (s2, p2) = (shared.clone(), press.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut s = s2.state.lock().unwrap_or_else(|e| e.into_inner());
            while !s.closed {
                let left = patience.saturating_sub(start.elapsed());
                if left.is_zero() {
                    break;
                }
                s = s2.changed.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
            }
            if s.closed {
                return;
            }
            drop(s);
            let guard = accounts.quiet_line(QuietCall { cancel, since: start, can_retry: true, press: p2.clone() });
            let mut s = s2.state.lock().unwrap_or_else(|e| e.into_inner());
            while !s.closed && !p2.pressed() {
                s = s2.changed.wait_timeout(s, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            }
            if p2.pressed() && !s.closed {
                end_upstream();
            }
            drop(guard);
        });
        SendWatch { shared, press }
    }

    /// The person pressed Try again while the send was quiet.
    pub fn pressed(&self) -> bool {
        self.press.pressed()
    }

    fn close(&self) {
        let mut s = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        s.closed = true;
        self.shared.changed.notify_all();
    }

    /// The send has answered (or failed). True when the person pressed Try again while it was quiet.
    pub fn finish(self) -> bool {
        let pressed = self.press.pressed();
        self.close();
        pressed
    }
}

impl Drop for SendWatch {
    /// Any way out of the send, an early refusal included, takes the line away.
    fn drop(&mut self) {
        self.close();
    }
}

/// The text of one message, whether its content is a string or a list of parts.
pub(crate) fn text_of(m: &Value) -> Option<String> {
    m["content"].as_str().map(str::to_owned).or_else(|| {
        let parts = m["content"].as_array()?;
        Some(parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"))
    })
}

/// A fingerprint of one user message, never the text.
fn hash(m: &Value) -> Option<[u8; 32]> {
    Some(Sha256::digest(text_of(m)?.as_bytes()).into())
}

/// The last user message's fingerprint.
pub(crate) fn digest(body: &Value) -> Option<[u8; 32]> {
    hash(body.get("messages")?.as_array()?.iter().rev().find(|m| m["role"] == "user")?)
}

/// Hermes's own continuation of a cut answer: its last message is its nudge, after the goal and the
/// half answer (`turn_truncation`).
fn cut_nudge(body: &Value) -> bool {
    body.get("messages")
        .and_then(Value::as_array)
        .and_then(|m| m.iter().rev().find(|m| m["role"] == "user"))
        .and_then(text_of)
        .is_some_and(|t| t.starts_with("[System:") && t.contains("previous response was cut off"))
}

/// Every user message's fingerprint: a harness asking again for the same turn carries the original
/// goal somewhere in its history, whatever it appended (Hermes adds the partial answer and a nudge).
fn digests(body: &Value) -> Vec<[u8; 32]> {
    body.get("messages")
        .and_then(Value::as_array)
        .map(|m| m.iter().filter(|m| m["role"] == "user").filter_map(hash).collect())
        .unwrap_or_default()
}

/// One cut before anything was shown, waiting for its harness's own second ask. Nothing of the
/// request is kept: only a hash of the goal, and where it was going.
pub(crate) struct Cut {
    pub agent: String,
    /// The turn's run and attempt: another turn is never the same ask.
    pub turn: Option<(u64, u32)>,
    pub digest: [u8; 32],
    /// What the call named before any move, and what finally answered, with that account's address.
    pub requested: String,
    pub answered: String,
    pub base_url: String,
    /// The person pressed Try again on the quiet line before it was cut.
    pub pressed: bool,
    /// Drops in a row before anything was shown.
    pub drops: u8,
    pub at: Instant,
}

/// What a harness's `X-Yantrik-Run` header says: the desktop turn a request belongs to, and the
/// attempt the desktop granted that message with (`<turn>` or `<turn>.<attempt>`). A label is compared
/// with another label only, never with a lease's generation or with the host's `turn_of`: a lease
/// moved to a reconnected adapter raises the generation without any new attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Label {
    pub turn: u64,
    pub attempt: Option<u32>,
}

impl Label {
    /// `<turn>` or `<turn>.<attempt>`, digits only, bounded. Anything else is no label.
    pub(crate) fn parse(raw: &str) -> Option<Label> {
        let (turn, attempt) = match raw.split_once('.') {
            Some((turn, attempt)) => (turn, Some(attempt)),
            None => (raw, None),
        };
        let digits = |s: &str, most: usize| !s.is_empty() && s.len() <= most && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(turn, 20) || attempt.is_some_and(|a| !digits(a, 9)) {
            return None;
        }
        Some(Label { turn: turn.parse().ok()?, attempt: attempt.map(|a| a.parse()).transpose().ok()? })
    }

    /// Whether a request labelled `self` is of the same or an older attempt than the call that was
    /// cut under `cut`. When it cannot be told (one label has an attempt and the other has not) it is
    /// not newer: refusing is the plain, safe answer.
    fn not_newer_than(self, cut: Label) -> bool {
        match (self.attempt, cut.attempt) {
            (Some(now), Some(was)) => now <= was,
            _ => true,
        }
    }
}

/// A turn whose answer was cut after text or a tool call: its later main requests end at once.
struct Mark {
    harness: String,
    /// The last user message's fingerprint, for a harness that does not say which turn a request is.
    digest: Option<[u8; 32]>,
    /// The label of the call that was cut (Hermes): the mark is that run's, whatever its requests
    /// say, and it remembers the attempt that was cut.
    run: Option<Label>,
    turn: Option<(u64, u32)>,
    at: Instant,
}

/// The cut answers, in memory, each gone with its window, its turn or Private.
#[derive(Default)]
pub struct Cuts {
    open: Mutex<Vec<Cut>>,
    marks: Mutex<Vec<Mark>>,
    patience: Mutex<Option<Patience>>,
}

const MAX_CUTS: usize = 16;

impl Cuts {
    pub(crate) fn record(&self, cut: Cut) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        // One kept cut per agent and goal: a helper's drop (a title, a compaction) has its own goal and
        // never replaces the turn's.
        open.retain(|c| c.at.elapsed() < WINDOW && !(c.agent == cut.agent && c.digest == cut.digest));
        if open.len() >= MAX_CUTS {
            open.remove(0);
        }
        open.push(cut);
    }

    /// The cut this request asks again for, if it is still open. Taken: it is used up whether or not
    /// the person presses. A request that is not its ask (a helper, another turn) leaves every cut
    /// where it is.
    pub(crate) fn take(&self, agent: &str, turn: Option<(u64, u32)>, body: &Value) -> Option<Cut> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|c| c.at.elapsed() < WINDOW);
        let users = digests(body);
        let i = open.iter().position(|c| c.agent == agent && c.turn == turn && users.contains(&c.digest))?;
        Some(open.remove(i))
    }

    /// The turn's answer was cut after text or a tool call. `run` is the label the cut call carried.
    pub(crate) fn mark(&self, harness: &str, body: &Value, turn: Option<(u64, u32)>, run: Option<Label>) {
        let digest = digest(body);
        if digest.is_none() && run.is_none() {
            return;
        }
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        marks.retain(|m| m.at.elapsed() < MARK_WINDOW);
        // A run is cut once at a time: a later cut of an older attempt never lowers what is refused.
        let run = run.map(|l| {
            let at = marks.iter().position(|m| m.harness == harness && m.run.is_some_and(|r| r.turn == l.turn));
            match at.and_then(|i| marks.remove(i).run) {
                Some(old) if old.attempt > l.attempt => old,
                _ => l,
            }
        });
        marks.retain(|m| !(m.harness == harness && run.is_none() && m.run.is_none() && m.digest == digest));
        marks.push(Mark { harness: harness.into(), digest, run, turn, at: Instant::now() });
        if marks.len() > MAX_CUTS {
            marks.remove(0);
        }
    }

    /// Whether this harness cut that run's answer (a label of it is believed).
    pub(crate) fn has_run(&self, harness: &str, run: u64) -> bool {
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        marks.retain(|m| m.at.elapsed() < MARK_WINDOW);
        marks.iter().any(|m| m.harness == harness && m.run.is_some_and(|r| r.turn == run))
    }

    /// Hermes's own continuation of a cut answer (its nudge after the goal and the half answer): it is
    /// the cut turn's whoever it is attributed to, and is never attributed at all. Only for a cut that
    /// no label names: a labelled run's requests carry its label, and the label says whose they are.
    pub(crate) fn is_continuation(&self, harness: &str, body: &Value) -> bool {
        if !cut_nudge(body) {
            return false;
        }
        let users = digests(body);
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        marks.retain(|m| m.at.elapsed() < MARK_WINDOW);
        marks.iter().any(|m| m.harness == harness && m.run.is_none() && m.digest.is_some_and(|d| users.contains(&d)))
    }

    /// Whether this request is a main request of a cut turn.
    /// - With a label: that run's own, whatever its text. Refused when the run was cut and the label's
    ///   attempt is the same as, or older than, the attempt that was cut (label against label, also
    ///   after a newer attempt was claimed). A higher attempt is the new attempt's: it passes, and
    ///   the mark stays for a late request of the old one (it ends with its window). A label of another run is never refused for this run's words and never
    ///   touches its mark.
    /// - Without a label: a mark that a label names is not read by words (an unlabelled request of a
    ///   run that labels is a helper's). A mark without a label is matched as before: the turn's goal
    ///   as the last word, and a request of the same run's later attempt clears it.
    pub(crate) fn is_marked(&self, harness: &str, turn: Option<(u64, u32)>, label: Option<Label>, body: &Value) -> bool {
        let last = digest(body);
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        marks.retain(|m| m.at.elapsed() < MARK_WINDOW);
        if let Some(label) = label {
            let found = marks.iter().position(|m| m.harness == harness && m.run.is_some_and(|r| r.turn == label.turn));
            let Some(i) = found else { return false };
            return label.not_newer_than(marks[i].run.expect("found by its label"));
        }
        let found = marks.iter().position(|m| m.harness == harness && m.run.is_none() && last.is_some() && m.digest == last);
        let Some(i) = found else { return false };
        match (turn, marks[i].turn) {
            (Some((run, attempt)), Some((marked, was))) if run == marked => {
                if attempt > was {
                    marks.remove(i);
                    return false;
                }
                true
            }
            // Another turn's request, with the same words: not this cut's, and it keeps the mark.
            (Some(_), Some(_)) => false,
            _ => true,
        }
    }

    /// Stop on one agent.
    pub(crate) fn forget(&self, agent: &str) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| c.agent != agent);
    }

    /// Private mode.
    pub(crate) fn clear(&self) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.marks.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub(crate) fn patience(&self, local: bool) -> Patience {
        self.patience.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(|| Patience::for_target(local))
    }

    #[cfg(test)]
    pub(crate) fn hurry(&self, patience: Patience) {
        *self.patience.lock().unwrap() = Some(patience);
    }
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
