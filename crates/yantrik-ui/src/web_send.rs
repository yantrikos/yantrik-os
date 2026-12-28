//! The steps between an Allow and an answer, in their order, for `control_web` (#2049, web 2b). Pure: what each step does is
//! handed in, so the order and the time limits are tested with stand-ins.
//!
//! Right before sending: what may stop it now (Private mode, Plan mode, a lock, a Stop), the setting the card showed, the receipt, and the
//! outside text marked; then the request, with a time of its own; and again what may stop it, before anything is shown.

use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The most the request itself takes, from the moment it leaves. A card's wait is [`crate::control_web`]'s `WAIT` and `yos` waits
/// longer than both together, so a mind always hears the true end.
pub const REQUEST_MOST: Duration = Duration::from_secs(45);

/// What each step does, handed in.
pub struct Gates<'a> {
    /// Why the request must not leave now (Private, Plan, a lock, a Stop), or `None`.
    pub may_go: &'a dyn Fn() -> Option<String>,
    /// The setting the card showed is not the setting now.
    pub setting_changed: &'a dyn Fn() -> bool,
    /// What is said of that.
    pub setting_said: &'a str,
    /// The receipt, written before the request leaves. `Err` is why it could not be kept: then nothing is sent.
    pub receipt: &'a dyn Fn() -> Result<(), String>,
    /// The outside text is marked, before the request leaves: what comes back may be a site's own words even in an error.
    pub mark_outside: &'a dyn Fn(),
}

/// Run `request` between the steps. Nothing is marked when a step before it refuses.
pub fn send<T: Send + 'static>(
    gates: &Gates,
    limit: Duration,
    request: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if let Some(why) = (gates.may_go)() {
        return Err(why);
    }
    if (gates.setting_changed)() {
        return Err(gates.setting_said.to_string());
    }
    (gates.receipt)()?;
    (gates.mark_outside)();
    let Some(answered) = within(limit, request) else {
        return Err(format!("the request took longer than {} seconds, so what it brings, if anything, is not read. Nothing is shown.", limit.as_secs().max(1)));
    };
    let answer = answered.map_err(|why| format!("{} Nothing more was sent.", why.trim_end()))?;
    if let Some(why) = (gates.may_go)() {
        return Err(format!("{why} Nothing is shown."));
    }
    Ok(answer)
}

/// `work` with at most `limit` to finish; `None` when it did not (its thread is let go, and what it brings is dropped).
pub fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(limit).ok()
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
