//! What the desktop knows about each channel a person can reach it from, and how a message from one
//! is answered (design/channels-2026-09-29.md, #2211).
//!
//! **Who answers a phone.** Yantrik Mind, in a chat it has for the phone alone (`phone::chat`), and no
//! other. A mind with a shell of its own cannot be held to what a phone may ask, and of the built-in
//! companion it is not known what it read for an answer. Nothing is sent to them and the phone is told.
//!
//! **Answered later.** The router asks one message at a time, so a turn from the phone is answered
//! on a thread of its own and its answer sent when it comes ([`Outbox`]). Each sender has one turn
//! at a time. What they write while it runs waits and is asked after it, in order. Right before
//! each message of an answer it is asked again whether it may go ([`stopped`]).
//!
//! **From a phone nothing is changed.** Cards that a phone can answer are the second step of #2211.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use yantrik_app_runtime::notify::{self, Notification};
use yantrik_chat::router::{Asker, Outbox};
use yantrik_harness::event::Read;
use yantrik_harness::protocol::Origin;
use yantrik_harness::{Chunk, Event, Host, Turn};

use crate::agents::feed::{Piece, TrailLines};
use crate::phone::{chat, lock};

pub const PRIVATE: &str = "Private mode is on, so nothing was sent.";
const PRIVATE_NOW: &str = "Private mode is on, so the rest was not sent.";
const ONLY_TEXT: &str = "I can only read text from here so far.";
const ONLY_YOURS: &str = "I only take what you write yourself.";
const STARTING: &str = "The desktop is still starting; ask again in a moment.";
const HELLO: &str = "Hello! Ask me about your calendar, your notes, your files or the weather; from here I only look things up, and /new starts a new chat.";
const NEW: &str = "This is a new chat. What would you like to know?";
const MISSED: &str = "I was not signed in when you wrote. Please ask again.";
const TOO_MANY: &str = "I still have five messages of yours, so this one was not sent. Ask again when I have answered.";
/// The messages of one sender that are kept: the one being answered and those behind it.
const MOST: usize = 5;
pub const FAILED: &str = "The answer did not come. Try again in a moment.";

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

/// A sender whose turn is being answered, and the messages that wait behind it, oldest first.
struct Busy {
    who: chat::Who,
    waiting: VecDeque<Message>,
}

struct Message {
    text: String,
    asker: Asker,
}

/// What the desktop is asked anew at every step of a turn. The tests answer in its place.
#[derive(Clone, Copy)]
struct Desktop {
    private: fn() -> bool,
    locked: fn() -> bool,
    /// Have the apps answer that the Mind is to look in.
    ready: fn(&chat::Who, bool),
    /// Tell the person at the desktop.
    notify: fn(Notification),
}

const DESKTOP: Desktop = Desktop { private: crate::private_mode::is_on, locked: crate::picker::choose::locked, ready: crate::phone::apps::ready, notify: notify::send };

fn busy() -> MutexGuard<'static, Vec<Busy>> {
    static BUSY: Mutex<Vec<Busy>> = Mutex::new(Vec::new());
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The person wrote on a channel: what they are told at once, if anything. The mind's answer comes
/// through `outbox`.
pub fn from_phone(text: &str, max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) -> Option<String> {
    match crate::wire::harness::host() {
        Some(host) => from_phone_on(host, DESKTOP, text, max_reply, asker, outbox),
        None => Some(STARTING.into()),
    }
}

fn from_phone_on(host: &Host, desktop: Desktop, text: &str, max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) -> Option<String> {
    let who = chat_of(asker);
    let private = (desktop.private)();
    if asker.sent == "missed" {
        return (!private).then(|| MISSED.into());
    }
    let again = passed_on_again(&who, asker.sent == "forwarded" && !private);
    if let Some(said) = at_once(private, asker.sent, text) {
        return (!again).then(|| said.into());
    }
    if command(text) == "/new" && host.active_id() == chat::MIND {
        if let Some(busy) = busy().iter_mut().find(|b| b.who == who) {
            busy.waiting.clear();
        }
        chat::end(host, &who, "The phone asked for a new chat.");
        return Some(NEW.into());
    }
    let message = Message { text: text.to_string(), asker: asker.clone() };
    {
        let mut busy = busy();
        if let Some(busy) = busy.iter_mut().find(|b| b.who == who) {
            if busy.waiting.len() + 1 >= MOST {
                return Some(TOO_MANY.into());
            }
            busy.waiting.push_back(message);
            return None;
        }
        busy.push(Busy { who: who.clone(), waiting: VecDeque::new() });
    }
    let (host, outbox, mut place) = (host.clone(), outbox.clone(), Place(Some(who)));
    let spawned = std::thread::Builder::new().name("phone-turn".into()).spawn(move || {
        let mut next = Some(message);
        while let Some(message) = next {
            if host.active_id() == chat::MIND {
                (desktop.ready)(&chat_of(&message.asker), (desktop.locked)());
            }
            // Not for a phone that was unlinked while it waited.
            if linked(&message.asker, &outbox) {
                let said = answer(&host, desktop, &message);
                deliver(&host, desktop, said, max_reply, &message.asker, &outbox);
            }
            next = place.next();
        }
    });
    // A thread that did not start gave the sender's place back when it dropped it.
    spawned.is_err().then(|| "The desktop could not take that right now; ask again in a moment.".to_string())
}

fn chat_of(asker: &Asker) -> chat::Who {
    (asker.provider.clone(), asker.sender_id.clone())
}

/// Whether the link the message came over still holds.
fn linked(asker: &Asker, outbox: &Outbox) -> bool {
    outbox.people.link(&asker.provider, &asker.sender_id) == Some(asker.link)
}

/// Whether `who` passes things on once more and was told already. What they write themselves starts it anew.
fn passed_on_again(who: &chat::Who, passed_on: bool) -> bool {
    static TOLD: Mutex<Vec<chat::Who>> = Mutex::new(Vec::new());
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let again = passed_on && told.contains(who);
    told.retain(|w| w != who);
    if passed_on {
        told.push(who.clone());
    }
    again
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
        (_, "forwarded", _) => Some(ONLY_YOURS),
        _ => Some(ONLY_TEXT),
    }
}

/// A sender's place in [`busy`], given back once when its turns end, however they end.
struct Place(Option<chat::Who>);

impl Place {
    /// The message that waited longest, or the place is free from now on.
    fn next(&mut self) -> Option<Message> {
        let mut busy = busy();
        let at = busy.iter().position(|b| Some(&b.who) == self.0.as_ref())?;
        let waiting = busy[at].waiting.pop_front();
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

/// Why nothing (more) of an answer goes out.
enum Stop {
    /// There is nobody any more it could be for.
    Gone,
    Say(&'static str),
    /// It stays here.
    Held(chat::Stays),
}

/// Whether the next message of `answer` may go: the link, Private mode and the answer itself, as they
/// are now. `begun`: some of it has gone.
fn stopped(desktop: Desktop, answer: &chat::Answer, asker: &Asker, outbox: &Outbox, begun: bool) -> Option<Stop> {
    if !linked(asker, outbox) || !answer.wanted() {
        return Some(Stop::Gone);
    }
    if (desktop.private)() {
        return Some(Stop::Say(if begun { PRIVATE_NOW } else { PRIVATE }));
    }
    answer.stays((desktop.locked)()).map(Stop::Held)
}

fn deliver(host: &Host, desktop: Desktop, said: Result<chat::Answer, Option<String>>, max_reply: Option<usize>, asker: &Asker, outbox: &Outbox) {
    let answer = match said {
        Ok(answer) => answer,
        Err(Some(sentence)) => return tell(desktop, &sentence, asker, outbox),
        Err(None) => return,
    };
    let text = match max_reply.filter(|m| answer.text.len() > *m) {
        Some(max) => format!("{}...", &answer.text[..answer.text.floor_char_boundary(max.saturating_sub(3))]),
        None => answer.text.clone(),
    };
    let (mut stop, mut begun) = (None, false);
    let sent = outbox.send_while(&asker.provider, &asker.conversation, &text, &mut || {
        stop = stopped(desktop, &answer, asker, outbox, std::mem::replace(&mut begun, true));
        stop.is_none()
    });
    could_not(sent.map(|_| ()), asker);
    match stop {
        Some(Stop::Say(sentence)) => send(sentence, asker, outbox),
        Some(Stop::Held(stays)) => {
            answer.held_back(host);
            if let chat::Stays::Here = stays {
                (desktop.notify)(answer.waits_here());
            }
            send(stays.sentence(), asker, outbox);
        }
        Some(Stop::Gone) | None => {}
    }
}

/// A fixed sentence of the desktop's, to the one it is for.
fn tell(desktop: Desktop, sentence: &str, asker: &Asker, outbox: &Outbox) {
    send(if (desktop.private)() { PRIVATE } else { sentence }, asker, outbox);
}

fn send(sentence: &str, asker: &Asker, outbox: &Outbox) {
    if linked(asker, outbox) {
        could_not(outbox.send(&asker.provider, &asker.conversation, sentence), asker);
    }
}

fn could_not(sent: Result<(), String>, asker: &Asker) {
    if let Err(why) = sent {
        tracing::warn!(provider = %asker.provider, kind = yantrik_ipc_transport::service_kind(&why), "an answer to the phone could not be sent");
    }
}

/// A channel was unlinked: what waits on it is dropped, and its chats with the Mind end.
pub fn forget(provider: &str) {
    busy().iter_mut().filter(|b| b.who.0 == provider).for_each(|b| b.waiting.clear());
    if let Some(host) = crate::wire::harness::host() {
        chat::end_all_on(host, provider);
    }
}

/// The answer of a mind that takes nothing from a phone.
pub fn not_taken() -> yantrik_harness::Answer {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(Chunk::Failed(yantrik_harness::host::PHONE_NOT_TAKEN.into()));
    rx
}

/// What the phone is told when a mind answers that no phone may ask.
fn desk_only(name: &str) -> String {
    format!("{name} answers only at the desk. From your phone you talk to Yantrik Mind: make it the answering mind, or ask again when you are back.")
}

/// Ask the mind answering. `Err` is what the phone is told when nothing came: a sentence, never an
/// internal error, since the channel's operator can read it.
fn answer(host: &Host, desktop: Desktop, message: &Message) -> Result<chat::Answer, Option<String>> {
    let asker = &message.asker;
    let active = host.active_id();
    if active != chat::MIND {
        let name = host.list().into_iter().find(|e| e.id == active).map(|e| e.name).unwrap_or_else(|| active.clone());
        tracing::info!(harness = %active, "a turn from a phone was not sent: this mind answers only at the desk");
        return Err(Some(desk_only(&name)));
    }
    let who = chat_of(asker);
    let origin = Origin {
        channel: asker.provider.clone(),
        remote: true,
        person: asker.sender_name.clone(),
        carries: vec!["text".into()],
        trust: trust_of(&asker.provider).to_string(),
        locked: lock::told(&who, (desktop.locked)()),
    };
    let context = crate::now_line::from_a_phone(crate::wire::chat::desktop_context(&crate::wire::settings::place()));
    let turn = Turn::new(message.text.clone()).with_origin(origin).with_context(context);
    chat::ask(host, &who, &message.text, turn)
}

/// An answer, whole.
#[derive(Default)]
pub struct Said {
    /// The words, without the lines about the calls made on the way.
    pub text: String,
    /// What the turn read, and whether the mind told it, at its end (`Event::Reads`).
    pub reads: Vec<Read>,
    pub told: bool,
    /// What the phone is told when the answer did not come.
    pub failed: Option<String>,
}

/// The answer as one message. Of a turn that failed, was stopped or was cut off nothing is kept but
/// that it failed; why goes to the log, not to a channel someone else may read.
pub fn gather(answer: yantrik_harness::Answer) -> Said {
    let mut said = String::new();
    let mut reads = None;
    while let Ok(chunk) = answer.recv() {
        match chunk {
            Chunk::ReplyRestarted => said.clear(),
            Chunk::Text(token) => said.push_str(&token),
            Chunk::Failed(why) => {
                let words = match why.as_str() {
                    crate::private_mode::PAUSED => PRIVATE,
                    yantrik_harness::host::PHONE_NOT_TAKEN => yantrik_harness::host::PHONE_NOT_TAKEN,
                    _ => FAILED,
                };
                tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why), "a turn from a phone failed");
                return Said { failed: Some(words.to_string()), ..Said::default() };
            }
            Chunk::Event(Event::Reads { reads: told }) => reads.get_or_insert_with(Vec::new).extend(told),
            Chunk::Event(_) => {}
        }
    }
    Said { text: without_the_trail(&said), told: reads.is_some(), reads: reads.unwrap_or_default(), failed: None }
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
