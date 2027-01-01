//! What the desktop knows about each channel a person can reach it from, and how a message from one
//! is answered (design/channels-2026-09-29.md, #2211).
//!
//! **Who answers a phone.** Yantrik Mind, in a chat it has for the phone alone (`phone::chat`), or the
//! built-in companion, where that is the answering mind: it holds its own tools to `Safe` for the
//! turn (`Turn::is_remote`). A mind with a shell of its own cannot be held to what a phone may ask,
//! so nothing is sent to it and the phone is told.
//!
//! **Answered later.** The router asks one message at a time, so a turn from the phone is answered
//! on a thread of its own and its answer sent when it comes ([`Outbox`]). Each sender has one turn
//! at a time. What they write while it runs waits, one message, and is asked after it.
//!
//! **From a phone nothing is changed.** Cards that a phone can answer are the second step of #2211.

use std::sync::{Mutex, MutexGuard};

use yantrik_chat::router::{Asker, Outbox};
use yantrik_harness::event::Read;
use yantrik_harness::protocol::Origin;
use yantrik_harness::{Chunk, Event, Host, Turn};

use crate::agents::feed::{Piece, TrailLines};
use crate::phone::chat;

pub const PRIVATE: &str = "Private mode is on, so nothing was sent.";
const ONLY_TEXT: &str = "I can only read text from here so far.";
const STARTING: &str = "The desktop is still starting; ask again in a moment.";
const HELLO: &str = "Hello! Ask me about your calendar, your notes, your files or the weather; from here I only look things up, and /new starts a new chat.";
const NEW: &str = "This is a new chat. What would you like to know?";
const NEXT: &str = "I will take this one next.";
const TOO_MANY: &str = "I still have two messages of yours, so this one was not sent. Ask again when I have answered.";
const FAILED: &str = "The answer did not come. Try again in a moment.";
/// Of the companion, whose answers to a phone are shown nowhere else.
const NOT_FROM_HERE: &str = "That answer has something in it that stays on your computer. Ask again when you are there.";

/// Who besides the person can read a channel: `e2e` when it is end-to-end to this box, else
/// `provider-readable` — the operator can read it, as Telegram can a bot's chats. An unknown
/// channel is the latter: saying a channel is private when it is not is the mistake that matters.
pub fn trust_of(provider: &str) -> &'static str {
    match provider {
        // Only Signal. The paired app (`native`) is not end-to-end yet: plain WebSocket, shared
        // tokens, a client id it names itself (security review, 29 Sep 2026).
        "signal" => "e2e",
        _ => "provider-readable",
    }
}

/// A sender whose turn is being answered, and the one message that waits behind it.
struct Busy {
    who: chat::Who,
    waiting: Option<Message>,
}

struct Message {
    text: String,
    /// The same with what was said before it, for the companion, which keeps no chat of its own for a phone.
    with_history: String,
    asker: Asker,
}

fn busy() -> MutexGuard<'static, Vec<Busy>> {
    static BUSY: Mutex<Vec<Busy>> = Mutex::new(Vec::new());
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The person wrote on a channel: what they are told at once, if anything. The mind's answer comes
/// through `outbox`.
pub fn from_phone(text: &str, context: &[String], max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) -> Option<String> {
    match crate::wire::harness::host() {
        Some(host) => from_phone_on(host, crate::phone::apps::ready, text, context, max_reply, asker, outbox),
        None => Some(STARTING.into()),
    }
}

/// `ready` is called before the Mind is asked: it starts what the Mind is to look in.
fn from_phone_on(host: &Host, ready: fn(), text: &str, context: &[String], max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) -> Option<String> {
    if let Some(said) = at_once(crate::private_mode::is_on(), asker.sent, text) {
        return Some(said.into());
    }
    let who = (asker.provider.clone(), asker.sender_id.clone());
    if command(text) == "/new" && host.active_id() == chat::MIND {
        if let Some(busy) = busy().iter_mut().find(|b| b.who == who) {
            busy.waiting = None;
        }
        chat::end(host, &who, "The phone asked for a new chat.");
        return Some(NEW.into());
    }
    let message = Message { text: text.to_string(), with_history: with_history(text, context), asker: asker.clone() };
    {
        let mut busy = busy();
        if let Some(busy) = busy.iter_mut().find(|b| b.who == who) {
            if busy.waiting.is_some() {
                return Some(TOO_MANY.into());
            }
            busy.waiting = Some(message);
            return Some(NEXT.into());
        }
        busy.push(Busy { who: who.clone(), waiting: None });
    }
    let (host, outbox, mut place) = (host.clone(), outbox.clone(), Place(Some(who)));
    let spawned = std::thread::Builder::new().name("phone-turn".into()).spawn(move || {
        let mut next = Some(message);
        while let Some(message) = next {
            if host.active_id() == chat::MIND {
                ready();
            }
            // Not for a phone that was unlinked while it waited.
            if outbox.people.has(&message.asker.provider, &message.asker.sender_id) {
                deliver(answer(&host, &message), max_reply, &message.asker, &outbox);
            }
            next = place.next();
        }
    });
    // A thread that did not start gave the sender's place back when it dropped it.
    spawned.is_err().then(|| "The desktop could not take that right now; ask again in a moment.".to_string())
}

fn command(text: &str) -> String {
    text.trim().to_ascii_lowercase()
}

/// What is said with nobody asked.
fn at_once(private: bool, sent: &str, text: &str) -> Option<&'static str> {
    match (private, sent, command(text).as_str()) {
        (true, ..) => Some(PRIVATE),
        (_, "text", "/start" | "/help") => Some(HELLO),
        (_, "text", _) => None,
        _ => Some(ONLY_TEXT),
    }
}

/// A sender's place in [`busy`], given back once when its turns end, however they end.
struct Place(Option<chat::Who>);

impl Place {
    /// The message that waited, or the place is free from now on.
    fn next(&mut self) -> Option<Message> {
        let mut busy = busy();
        let at = busy.iter().position(|b| Some(&b.who) == self.0.as_ref())?;
        let waiting = busy[at].waiting.take();
        if waiting.is_none() {
            busy.remove(at);
            self.0 = None;
        }
        waiting
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(who) = self.0.take() {
            busy().retain(|b| b.who != who);
        }
    }
}

fn with_history(text: &str, context: &[String]) -> String {
    if context.is_empty() {
        return text.to_string();
    }
    let history = context.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n");
    format!("[Chat context]\n{history}\n\n[Latest message]\n{text}")
}

fn deliver(said: Option<String>, max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) {
    // Unlinked while it was answered: there is nobody any more it could be for.
    let Some(mut said) = said.filter(|s| !s.trim().is_empty() && outbox.people.has(&asker.provider, &asker.sender_id)) else { return };
    if crate::private_mode::is_on() {
        said = PRIVATE.into();
    }
    if let Some(max) = max_reply.filter(|m| said.len() > *m) {
        let at = said.floor_char_boundary(max.saturating_sub(3));
        said = format!("{}...", &said[..at]);
    }
    if let Err(why) = outbox.send(&asker.provider, &asker.conversation, &said) {
        tracing::warn!(provider = %asker.provider, kind = yantrik_ipc_transport::service_kind(&why), "an answer to the phone could not be sent");
    }
}

/// A channel was unlinked: what waits on it is dropped, and its chats with the Mind end.
pub fn forget(provider: &str) {
    busy().iter_mut().filter(|b| b.who.0 == provider).for_each(|b| b.waiting = None);
    if let Some(host) = crate::wire::harness::host() {
        chat::end_all_on(host, provider);
    }
}

/// What the phone is told when a mind answers that no phone may ask.
fn desk_only(name: &str) -> String {
    format!("{name} answers only at the desk. From your phone you talk to Yantrik Mind: make it the answering mind, or ask again when you are back.")
}

/// Ask the mind answering, and gather its answer. What the phone is told when nothing came is a
/// sentence, never an internal error: the channel's operator can read it.
fn answer(host: &Host, message: &Message) -> Option<String> {
    let asker = &message.asker;
    let origin = Origin {
        channel: asker.provider.clone(),
        remote: true,
        person: asker.sender_name.clone(),
        carries: vec!["text".into()],
        trust: trust_of(&asker.provider).to_string(),
    };
    let active = host.active_id();
    if active == crate::wire::harness::BUILTIN_ID {
        // By id, not "whoever is active": a switch in between does not redirect it.
        let turn = Turn::new(message.with_history.clone()).with_origin(origin);
        return Some(match host.send_builtin(&active, turn) {
            Some(answer) => {
                let said = gather(answer);
                // What it read is not known, so only the text is judged.
                let secret = yantrik_aloud::codes::hidden(&message.text, &said.text, &said.text);
                said.failed.unwrap_or(if secret { NOT_FROM_HERE.to_string() } else { said.text })
            }
            None => "The desktop's companion is not available right now.".to_string(),
        });
    }
    if active == chat::MIND {
        let context = crate::now_line::from_a_phone(crate::wire::chat::desktop_context(&crate::wire::settings::place()));
        let turn = Turn::new(message.text.clone()).with_origin(origin).with_context(context);
        return chat::ask(host, &(asker.provider.clone(), asker.sender_id.clone()), &message.text, turn);
    }
    let name = host.list().into_iter().find(|e| e.id == active).map(|e| e.name).unwrap_or_else(|| active.clone());
    tracing::info!(harness = %active, "a turn from a phone was not sent: this mind cannot be held to what a phone may ask");
    Some(desk_only(&name))
}

/// An answer, whole.
#[derive(Default)]
pub struct Said {
    /// The words, without the lines about the calls made on the way.
    pub text: String,
    /// What the turn read, when the mind told it at its end (`Event::Reads`).
    pub reads: Option<Vec<Read>>,
    /// What the phone is told when the answer did not come.
    pub failed: Option<String>,
}

/// The answer as one message, read the way the Lens reads a stream: the built-in companion's
/// `__DONE__`, `__REPLACE__` and run marks are conventions, not text. A failure is said as a
/// sentence; its detail goes to the log, not to a channel someone else may read.
pub fn gather(answer: yantrik_harness::Answer) -> Said {
    let mut said = String::new();
    let mut reads = None;
    let mut replacing = false;
    while let Ok(chunk) = answer.recv() {
        match chunk {
            Chunk::ReplyRestarted => {
                said.clear();
                replacing = false;
            }
            Chunk::Text(token) => {
                if token == "__DONE__" {
                    break;
                }
                if token.starts_with(crate::streaming::RUN_MARK) {
                    continue;
                }
                if let Some(rest) = token.strip_prefix("__REPLACE__") {
                    said.clear();
                    if rest.is_empty() {
                        replacing = true;
                    } else {
                        said.push_str(rest);
                    }
                    continue;
                }
                if replacing {
                    said = token;
                    replacing = false;
                } else {
                    said.push_str(&token);
                }
            }
            Chunk::Failed(why) => {
                let words = match why.as_str() {
                    crate::private_mode::PAUSED => PRIVATE.to_string(),
                    yantrik_harness::host::PHONE_NOT_TAKEN => why.clone(),
                    _ => FAILED.to_string(),
                };
                tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why), "a turn from a phone failed");
                return Said { failed: Some(words), ..Said::default() };
            }
            Chunk::Event(Event::Reads { reads: told }) => reads.get_or_insert_with(Vec::new).extend(told),
            Chunk::Event(_) => {}
        }
    }
    Said { text: without_the_trail(&said), reads, failed: None }
}

/// The words alone: a line about a call names what was touched, and is for the desk.
fn without_the_trail(said: &str) -> String {
    let mut lines = TrailLines::default();
    let mut pieces = lines.push(said);
    pieces.extend(lines.finish());
    pieces.into_iter().filter_map(|piece| match piece { Piece::Text(text) => Some(text), Piece::Call(_) => None }).collect()
}

#[cfg(test)]
#[path = "channels_tests.rs"]
mod tests;
