//! The chat Yantrik Mind has with the person's phone, and what of its answers may leave the machine.
//!
//! It is an agent of its own, never the chat on the desk: that one has read mail before long, and
//! every answer after that would have to stay here. It goes on from message to message; a new one
//! begins when the last is gone, after [`QUIET`], when the person says `/new`, and after an answer
//! that stayed here.
//!
//! **What goes out.** The channel's operator can read it. So an answer is sent only when the Mind
//! told at the turn's end all that it read ([`Said::reads`]), when everything this chat has read is
//! of what may be said (`seat::may_leave`), and when no code, password or card number is found in
//! the text. Everything else stays in this chat's pane, in the workroom, and the phone is told so.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use yantrik_harness::event::Read;
use yantrik_harness::{Host, Turn};

use crate::agents::{launch, reaches, AgentId};
use crate::channels::{gather, Said, PRIVATE};
use crate::seat;

/// The mind a phone talks to.
pub const MIND: &str = crate::memory_grants::FIRST_PARTY_MIND;
/// After this long with nothing said, the next message begins a new chat.
const QUIET: Duration = Duration::from_secs(30 * 60);
const TITLE: &str = "From your phone";
pub const STAYS: &str = "That answer has something in it that stays on your computer. It is waiting for you there.";
const NOT_NOW: &str = "Yantrik Mind could not take that right now. Ask again in a moment.";

/// Who writes: the channel and the sender's id there.
pub type Who = (String, String);

struct Chat {
    who: Who,
    agent: AgentId,
    last: Instant,
}

fn chats() -> MutexGuard<'static, Vec<Chat>> {
    static CHATS: Mutex<Vec<Chat>> = Mutex::new(Vec::new());
    CHATS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The chat `who` has now, if the next message goes on with it.
fn current(host: &Host, who: &Who) -> Option<AgentId> {
    let (agent, last) = chats().iter().find(|c| c.who == *who).map(|c| (c.agent.clone(), c.last))?;
    let goes_on = last.elapsed() < QUIET && host.agents().iter().any(|a| a.id == agent);
    if !goes_on {
        end(host, who, "The next message from the phone began a new chat.");
    }
    goes_on.then_some(agent)
}

fn begin(host: &Host, who: &Who) -> Result<AgentId, String> {
    let agent = host.start_agent_for(MIND, false)?;
    seat::begin_own(&agent);
    chats().push(Chat { who: who.clone(), agent: agent.clone(), last: Instant::now() });
    Ok(agent)
}

/// End the chat of `who`: the next message begins a new one. What was said stays in its pane, with `why`.
pub fn end(host: &Host, who: &Who, why: &str) {
    let ended: Option<Chat> = {
        let mut chats = chats();
        chats.iter().position(|c| c.who == *who).map(|at| chats.remove(at))
    };
    if let Some(chat) = ended {
        launch::let_go(host, &chat.agent, why);
    }
}

/// End the chats of everybody on `channel`: it was unlinked.
pub fn end_all_on(host: &Host, channel: &str) {
    let on: Vec<Who> = chats().iter().filter(|c| c.who.0 == channel).map(|c| c.who.clone()).collect();
    for who in on {
        end(host, &who, "The phone was unlinked.");
    }
}

/// Ask the Mind `text` for `who`, and what the phone is told. `None`: this chat was ended meanwhile
/// (`/new`, unlinked), and nobody waits for its answer.
pub fn ask(host: &Host, who: &Who, text: &str, turn: Turn) -> Option<String> {
    let agent = match current(host, who).map_or_else(|| begin(host, who), Ok) {
        Ok(agent) => agent,
        Err(why) => return Some(not_taken("start", &why)),
    };
    // On every door from before the turn is queued until its answer has ended.
    let hold = match reaches::hold_reading(host, &agent) {
        Ok(hold) => hold,
        Err(why) => return Some(not_taken("hold", &why)),
    };
    let answer = match launch::send_from_phone(host, &agent, TITLE, text, turn) {
        Ok(answer) => answer,
        Err(why) => return Some(not_taken("send", &why)),
    };
    let said = gather(answer);
    drop(hold);
    match chats().iter_mut().find(|c| c.agent == agent) {
        Some(chat) => chat.last = Instant::now(),
        None => return None,
    }
    if let Some(failed) = said.failed {
        return Some(failed);
    }
    if !may_go(&agent, text, &said) {
        tracing::info!("an answer to the phone stayed on this machine");
        end(host, who, "Not sent to the phone: this answer, or what was read for it, stays on this computer.");
        return Some(STAYS.into());
    }
    Some(said.text)
}

/// Whether the answer `said` may be sent where others can read it.
fn may_go(agent: &AgentId, question: &str, said: &Said) -> bool {
    // Nothing told is not "nothing read": a mind that could not say it gives nothing out.
    let Some(reads) = &said.reads else { return false };
    for Read { name, app } in reads {
        let app = Some(app.as_str()).filter(|a| !a.is_empty());
        seat::note_own(agent, Some(name), None, crate::voice_kind::of_an_agent(name, app));
    }
    seat::may_leave(agent) && !yantrik_aloud::codes::hidden(question, &said.text, &said.text)
}

fn not_taken(step: &str, why: &str) -> String {
    if why == crate::private_mode::PAUSED {
        return PRIVATE.into();
    }
    tracing::warn!(step, kind = yantrik_ipc_transport::service_kind(why), "a message from the phone was not given to the Mind");
    NOT_NOW.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything else of this file is tested with a whole turn, in `channels_tests`.
    #[test]
    fn after_half_an_hour_of_silence_the_next_message_begins_a_new_chat() {
        let host = Host::new(vec![]);
        let hello = serde_json::json!({ "id": MIND, "name": "Mind", "conversations": true });
        host.handle(yantrik_harness::protocol::ATTACH, &hello).unwrap();
        let who = ("t-quiet".to_string(), "42".to_string());
        let agent = begin(&host, &who).unwrap();
        assert_eq!(current(&host, &who), Some(agent.clone()));
        assert!(seat::may_leave(&agent), "it has read nothing");
        let Some(long_ago) = Instant::now().checked_sub(QUIET) else { return };
        chats().iter_mut().find(|c| c.who == who).unwrap().last = long_ago;
        assert_eq!(current(&host, &who), None);
        assert!(chats().iter().all(|c| c.who != who) && host.agents().is_empty(), "and the old one is let go");
    }
}
