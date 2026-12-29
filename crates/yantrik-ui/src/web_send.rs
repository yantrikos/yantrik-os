//! The steps between an Allow and an answer, in their order, for `control_web` (#2049, web 2b). Pure: what each step does is
//! handed in, so the order and the time limits are tested with stand-ins.
//!
//! Right before sending: what may stop it now (Private mode, Plan mode, a lock, a Stop), the setting the card showed, the receipt, and the
//! outside text marked; then the request, with a time of its own; and again what may stop it, before anything is shown.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// The most the request itself takes, from the moment it leaves: both engines and the plain page, named once where they are
/// (`browser::search`). The browser's own start is no part of it: it is warmed before, within [`START_MOST`]. A card's wait is
/// [`crate::control_web`]'s `WAIT` and `yos` waits longer than the three together, so a mind always hears the true end.
pub const REQUEST_MOST: Duration = yantrik_companion::tools::browser::REQUEST_MOST;

/// The most the browser's start takes, before the request's clock starts.
pub const START_MOST: Duration = yantrik_companion::tools::browser::START_MOST;

/// What each step does, handed in.
pub struct Gates<'a> {
    /// Why the request must not leave now (Private, Plan, a lock, a Stop), or `None`.
    pub may_go: &'a dyn Fn() -> Option<String>,
    /// The same look once the request has ended, in words that are true then: it may have been sent, and nothing of it is shown.
    pub may_show: &'a dyn Fn() -> Option<String>,
    /// The setting the card showed is not the setting now.
    pub setting_changed: &'a dyn Fn() -> bool,
    /// What is said of that.
    pub setting_said: &'a str,
    /// What a request that was sent and brought nothing is called ("The search could not run"): every such answer begins with it, so that
    /// the person's line over the step (`assistant_words_web`) never has to guess from a site's or a server's words.
    pub failed: &'a str,
    /// The receipt, written before the request leaves. `Err` is why it could not be kept: then nothing is sent.
    pub receipt: &'a dyn Fn() -> Result<(), String>,
    /// The outside text is marked, before the request leaves: what comes back may be a site's own words even in an error.
    pub mark_outside: &'a dyn Fn(),
    /// "Still wanted?": the request reads it before each step that would send something more (each engine, each redirect). Owned, so
    /// that the request's own thread may hold it: it says no after a Stop, Private mode, Plan mode, a lock and the end of the turn.
    pub wanted: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Run `request` between the steps. Nothing is marked when a step before it refuses.
pub fn send<T: Send + 'static>(
    gates: &Gates,
    limit: Duration,
    request: impl FnOnce(&dyn Fn() -> bool) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if let Some(why) = (gates.may_go)() {
        return Err(why);
    }
    if (gates.setting_changed)() {
        return Err(gates.setting_said.to_string());
    }
    (gates.receipt)()?;
    (gates.mark_outside)();
    // Told to the request, which reads it before each step that would send more: no after a Stop, Private mode, Plan mode, a lock,
    // the end of the turn, and once its thread was let go.
    let let_go = Arc::new(AtomicBool::new(false));
    let wanted = {
        let (let_go, still) = (let_go.clone(), gates.wanted.clone());
        move || !let_go.load(Ordering::SeqCst) && still()
    };
    let ended = within(limit, move || request(&wanted));
    if !matches!(ended, Within::Done(_)) {
        let_go.store(true, Ordering::SeqCst);
    }
    // A Stop, a lock, Private or Plan mode while it ran: that is what is said, however the request ended.
    if let Some(why) = (gates.may_show)() {
        return Err(why);
    }
    let answered = match ended {
        Within::Done(answered) => answered,
        Within::TooSlow => {
            return Err(failed(gates.failed, &format!("the request took longer than {} seconds, so what it brings, if anything, is not read. Nothing is shown.", limit.as_secs().max(1))));
        }
        Within::Crashed => return Err(failed(gates.failed, "the request stopped without an answer. Nothing is shown.")),
    };
    answered.map_err(|why| format!("{} Nothing more was sent.", failed(gates.failed, &why)))
}

/// `why` behind the fixed beginning, said once.
fn failed(beginning: &str, why: &str) -> String {
    let why = why.trim();
    let why = why.strip_prefix("Error: ").unwrap_or(why);
    let why = why.strip_prefix(beginning).and_then(|rest| rest.strip_prefix(": ")).unwrap_or(why);
    let end = if why.ends_with(['.', '!', '?']) { "" } else { "." };
    format!("{beginning}: {why}{end}")
}

/// How work given a time ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Within<T> {
    Done(T),
    /// It did not finish in time: its thread is let go, and what it brings is dropped.
    TooSlow,
    /// Its thread ended without an answer (a panic): that is a failure, not a slow one.
    Crashed,
}

/// `work` with at most `limit` to finish.
pub fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Within<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(limit) {
        Ok(done) => Within::Done(done),
        Err(mpsc::RecvTimeoutError::Timeout) => Within::TooSlow,
        Err(mpsc::RecvTimeoutError::Disconnected) => Within::Crashed,
    }
}

/// `work` with at most `limit`, looking every `step` whether the turn is still `open`. `None`: the turn ended first, and the work is let go
/// (it may go on by itself; what it brings is dropped), so whatever the caller holds for it is free at once.
pub fn within_while_open<T: Send + 'static>(limit: Duration, open: &dyn Fn() -> bool, step: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<Within<T>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    let until = Instant::now() + limit;
    loop {
        match rx.recv_timeout(step) {
            Ok(done) => return Some(Within::Done(done)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Some(Within::Crashed),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if !open() {
            return None;
        }
        if Instant::now() >= until {
            return Some(Within::TooSlow);
        }
    }
}

/// How the browser's start before a request ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Warm {
    Up,
    /// It did not start, in the one sentence the request would have said ([`yantrik_companion::tools::browser::not_started`]).
    Failed(String),
    /// The turn ended during the start: nothing is sent, and the place is let go.
    Gone,
}

/// The browser's start, with a time of its own, ended with the turn. A failed start is passed on, so the request does not start it again.
pub fn warmed(limit: Duration, open: &dyn Fn() -> bool, step: Duration, warm: impl FnOnce() -> Result<(), String> + Send + 'static) -> Warm {
    let not = yantrik_companion::tools::browser::not_started;
    match within_while_open(limit, open, step, warm) {
        Some(Within::Done(Ok(()))) => Warm::Up,
        Some(Within::Done(Err(why))) => Warm::Failed(not(&why)),
        Some(Within::TooSlow) => Warm::Failed(not(&format!("it did not start within {} seconds", limit.as_secs()))),
        Some(Within::Crashed) => Warm::Failed(not("its start stopped without an answer")),
        None => Warm::Gone,
    }
}

/// How a wait for the person's answer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The card is no longer pending: the person answered, or it expired (the status says which).
    Answered,
    /// The wait was used up.
    TimedOut,
    /// The agent's turn, or its harness, is gone: nothing is waited for any more, and the desktop's one place and the agent's one card are let go.
    Gone,
}

/// Wait while `waiting`, for at most `wait`, looking every `step` whether the agent is still `alive`.
pub fn wait_for(waiting: &dyn Fn() -> bool, alive: &dyn Fn() -> bool, wait: Duration, step: Duration) -> Waited {
    let until = Instant::now() + wait;
    loop {
        if !waiting() {
            return Waited::Answered;
        }
        if !alive() {
            return Waited::Gone;
        }
        if Instant::now() >= until {
            return Waited::TimedOut;
        }
        std::thread::sleep(step);
    }
}

/// Why nobody is answering a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAsked {
    /// Not an agent with a token the shell believes: the companion, or a terminal that carries none.
    NotAnAgent,
    /// The token was not believed, said in the shell's own words.
    Why(String),
    /// An agent, but no turn the person started is open for it, in the chat it answers.
    NoTurn,
}

/// The agent whose open turn of the person's this call is. `calling` is what the shell verified of the caller (`None`: not an
/// agent); `attached` is the mind answering the person's turn now (`turn_source::calling_attached_mind_in_persons_turn`), which
/// knows that Hermes calls as `hermes:gateway` while its turn is open for `hermes:main`, and that the open turn is the chat's.
/// The name is never the caller's own word.
pub fn who_answers(calling: Option<Result<String, String>>, attached: impl FnOnce() -> Option<String>) -> Result<String, NotAsked> {
    match calling {
        None => Err(NotAsked::NotAnAgent),
        Some(Err(why)) => Err(NotAsked::Why(why)),
        Some(Ok(_)) => attached().ok_or(NotAsked::NoTurn),
    }
}

#[cfg(test)]
#[path = "web_send_tests.rs"]
mod tests;
