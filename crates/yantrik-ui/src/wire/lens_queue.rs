//! What the Lens's composer does while a mind is busy, said before the person presses Enter.
//!
//! The box used to take any message, answer it with "Hermes Agent is working on … /stop stops it"
//! from the desktop, and then hold it with the mind until the turn ended, with nothing on screen
//! saying so. Now it has three modes, and its placeholder names the one it is in:
//!
//! - **idle**: "Message Hermes Agent…"; Enter sends.
//! - **queue** (the mind is working and asks nothing): "Queue a message for Hermes Agent…". Enter
//!   puts the message in the conversation at once as a queued bubble ("Sends when Hermes Agent
//!   finishes", with × to take it back), and it is sent as an ordinary turn when the turn ends.
//! - **answer** (the mind's run waits on a question): "Answer Hermes Agent's question…", with the
//!   question above the box. Enter answers it, through the same one path as typing in its card.
//!
//! Commands (`/stop` and the rest) are never queued or taken as an answer: they go straight on.
//!
//! The desktop's own status reply (#246, `Progress::told`) went with the old reply: nothing here
//! can tell a status question from any other message, so the queued bubble is the answer, and the
//! reply's own timeline says what the mind is doing.

use std::cell::RefCell;

use slint::{ComponentHandle, Model, SharedString, VecModel};

use crate::agents::AgentId;
use crate::{AgentsState, App, MessageData};

/// What Enter does, as the composer says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Queue,
    Answer,
}

impl Mode {
    /// As the Slint side spells it.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Idle => "",
            Mode::Queue => "queue",
            Mode::Answer => "answer",
        }
    }
}

/// A question the active mind's run is waiting on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub agent: String,
    pub request: String,
    pub prompt: String,
}

/// The active mind, as the composer needs to know it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Composer {
    pub agent: Option<AgentId>,
    pub mind: String,
    /// It has a turn open.
    pub working: bool,
    /// The person's Stop dropped its turn, and its harness has not closed it yet (#1058).
    pub stopping: bool,
    /// The turn the host is waiting on, the one a Stop is for (`lens_stop`).
    pub turn_id: Option<u64>,
    /// The newest question its run waits on.
    pub asking: Option<Asking>,
}

thread_local! {
    static RESTORED: RefCell<Option<(AgentId, u64)>> = const { RefCell::new(None) };
}

pub fn restore(agent: AgentId, id: u64) {
    RESTORED.with(|r| *r.borrow_mut() = Some((agent, id)));
}

/// A saved Lens request can be waiting before its adapter has even attached.
pub fn answering(host: &yantrik_harness::Host) -> AgentId {
    RESTORED.with(|r| {
        let mut restored = r.borrow_mut();
        if let Some((agent, id)) = restored.as_ref() {
            if host.live_turn(agent) == Some(*id) {
                return agent.clone();
            }
            *restored = None;
        }
        crate::agents::feed::main_agent(&host.active_id())
    })
}

impl Composer {
    /// The active mind's main agent, read from the Agents store. A mind the store holds nothing for
    /// (the built-in companion) is idle here: it takes a message beside its work itself.
    pub fn of(agent: &AgentId, mind: &str) -> Composer {
        crate::agents::store().read(|s| {
            let Some(a) = s.agent(agent) else {
                return Composer { agent: Some(agent.clone()), mind: mind.to_string(), ..Composer::default() };
            };
            Composer {
                agent: Some(agent.clone()),
                mind: a.meta.mind.clone(),
                working: a.open_turn().is_some(),
                stopping: false,
                turn_id: None,
                asking: a.waiting_questions().last().map(|q| Asking {
                    agent: a.meta.id.0.clone(),
                    request: q.request.clone(),
                    prompt: q.prompt.trim().to_string(),
                }),
            }
        })
    }

    /// The mind answering in the Lens now. Idle when there is no host yet.
    pub fn active() -> Composer {
        let Some(host) = crate::wire::harness::host() else { return Composer::default() };
        Self::for_host(host)
    }

    pub(crate) fn for_host(host: &yantrik_harness::Host) -> Composer {
        let agent = answering(host);
        let active = agent.harness();
        let mind = host.list().into_iter().find(|e| e.id == active).map(|e| e.name).unwrap_or_else(|| active.to_string());
        let turn_id = host.live_turn(&agent);
        let mut composer = Composer::of(&agent, &mind);
        composer.working |= turn_id.is_some();
        Composer { stopping: host.stopping(&agent), turn_id, ..composer }
    }

    /// Only override the header for the exact recovered turn this composer follows.
    /// Clearing both fields lets Slint use the current answerer, even after a switch.
    pub(crate) fn recovered_header(&self) -> (&str, &str) {
        if let (Some(agent), Some(id)) = (&self.agent, self.turn_id) {
            if RESTORED.with(|r| r.borrow().as_ref().is_some_and(|(a, n)| a == agent && *n == id)) {
                return (agent.harness(), &self.mind);
            }
        }
        ("", "")
    }

    /// What the Stop control shows: "" when no turn is running, "running" for the button, and
    /// "stopping" from the press until the harness closes the turn.
    pub fn turn_word(&self) -> &'static str {
        if self.stopping {
            "stopping"
        } else if self.working {
            "running"
        } else {
            ""
        }
    }

    pub fn mode(&self) -> Mode {
        if self.asking.is_some() {
            Mode::Answer
        } else if self.working {
            Mode::Queue
        } else {
            Mode::Idle
        }
    }

    /// The box's placeholder.
    pub fn placeholder(&self) -> String {
        match self.mode() {
            Mode::Idle => format!("Message {}\u{2026}", self.mind),
            Mode::Queue => format!("Queue a message for {}\u{2026}", self.mind),
            Mode::Answer => format!("Answer {}\u{2019}s question\u{2026}", self.mind),
        }
    }

    /// What Enter does with `text`.
    pub fn enter(&self, text: &str) -> Enter {
        self.enter_with_waiting(text, self.agent.as_ref().is_some_and(waiting_for))
    }

    // Between the end of a turn and the next tick an idle composer still has
    // earlier messages to send. Commands and answers keep their usual routes.
    fn enter_with_waiting(&self, text: &str, waiting: bool) -> Enter {
        if text.trim_start().starts_with('/') {
            return Enter::Send;
        }
        // A bare "stop" while a turn is in flight is the Stop control, said in words (#1058). Not
        // while the mind asks a question: then it is the answer to it ("Cancel the subscription?
        // cancel / keep"), and the Stop button is there for stopping.
        if (self.working || self.stopping || waiting) && self.asking.is_none() && is_bare_stop(text) {
            return Enter::Stop;
        }
        match (self.mode(), &self.asking) {
            (Mode::Answer, Some(asking)) => Enter::Answer(asking.clone()),
            (Mode::Idle, _) if waiting => Enter::Queue,
            (Mode::Queue, _) => Enter::Queue,
            _ => Enter::Send,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enter {
    Send,
    Queue,
    Answer(Asking),
    /// The person's Stop, typed: consumed here, never sent or queued as a turn.
    Stop,
}

/// While the answering mind's model changes: whether this waits for the end of it. What would be sent or queued does; a typed stop, an
/// answer to an open question and a command (`/…`) do not.
pub fn waits_for_the_change(entered: &Enter, to_a_mind: bool, text: &str) -> bool {
    to_a_mind && matches!(entered, Enter::Send | Enter::Queue) && !text.trim_start().starts_with('/')
}

/// Whether `text` is nothing but a stop: "stop", "stop.", "stop!" or "cancel", in any case. Words
/// after it ("stop the music") make it an ordinary message.
pub fn is_bare_stop(text: &str) -> bool {
    let word = text.trim().trim_end_matches(['.', '!']).trim_end().to_lowercase();
    matches!(word.as_str(), "stop" | "cancel")
}

/// New chat, as a word: the same as the + of the Lens. Sent as a turn it reached only the mind that is answering, and the desktop kept the
/// old chat and handed it to the next one (#2128). `Some(true)` when it stands alone. With words after it (`Some(false)`) every harness
/// would start again and lose them.
pub fn new_chat(text: &str) -> Option<bool> {
    let mut words = text.split_whitespace();
    matches!(words.next()?.to_lowercase().as_str(), "/new" | "/reset").then(|| words.next().is_none())
}

/// Why a command closes the questions the run waits on, when it ends the run.
pub fn closes_questions(text: &str) -> Option<&'static str> {
    use crate::agents::model::Question;
    let word = text.split_whitespace().next()?.to_lowercase();
    match word.as_str() {
        "/stop" => Some(Question::STOPPED_BY_YOU),
        _ => None,
    }
}

/// Close every question `agent` waits on, saying `why`: the card folds to "Not answered: why".
pub fn close_questions(agent: &AgentId, why: &str) {
    let waiting: Vec<String> = crate::agents::store()
        .read(|s| s.agent(agent).map(|a| a.waiting_questions().map(|q| q.request.clone()).collect()))
        .unwrap_or_default();
    for request in waiting {
        crate::agents::store().question_closed(agent, &request, why);
    }
}

/// One message waiting for a mind to finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    during_switch: bool,
    pub text: String,
    /// Whose turn ending sends it.
    pub agent: AgentId,
    pub mind: String,
    /// Its bubble: the row, in the transcript it was put in (`streaming::transcript`).
    pub row: usize,
    pub transcript: u64,
    /// Whether the person typed it, as `turn_source::typed()` said when it was put in the queue: a message a
    /// program on the socket sent stays one when it is sent later, from a timer.
    pub typed: bool,
    /// Whether the person said it aloud: its answer is read aloud when it is sent, as it would have been at once.
    pub spoken: bool,
    /// How it was asked (`turn_source::request_origin`), for the token of the turn it will be.
    pub asked: yantrik_talk::Origin,
    /// Whether it is the words of "Ask the Mind instead": sent with no files, whenever it is sent.
    pub bare: bool,
}

/// Messages waiting in the current transcript. The ticker takes only the front
/// message and waits for its turn to end before taking another.
#[derive(Debug, Default)]
pub struct Queue {
    held: std::collections::VecDeque<Queued>,
}

impl Queue {
    pub fn hold(&mut self, text: &str, agent: &AgentId, mind: &str, transcript: u64, typed: bool, bubble: impl FnOnce() -> usize) {
        self.for_transcript(transcript);
        self.held.push_back(Queued { during_switch: crate::picker::choose::changing(), text: text.to_string(), agent: agent.clone(), mind: mind.to_string(), row: bubble(), transcript, typed, spoken: false, asked: Default::default(), bare: false });
    }

    fn for_transcript(&mut self, transcript: u64) {
        if self.held.front().is_some_and(|h| h.transcript != transcript) {
            self.held.clear();
        }
    }

    /// The message held was said aloud (or, by `false`, was not): kept with it, for the turn it will be.
    pub fn mark_spoken(&mut self, spoken: bool) {
        if let Some(held) = self.held.back_mut() {
            held.spoken = spoken;
        }
    }

    /// How the message held was asked. Not said, it counts as heard.
    pub fn mark_asked(&mut self, asked: yantrik_talk::Origin) {
        if let Some(held) = self.held.back_mut() {
            held.asked = asked;
        }
    }

    /// The message held is the words of "Ask the Mind instead": it goes with no files when it is sent.
    pub fn mark_bare(&mut self) {
        if let Some(held) = self.held.back_mut() {
            held.bare = true;
        }
    }

    fn cancel_row(&mut self, row: usize, transcript: u64) -> Option<Queued> {
        let index = self.held.iter().position(|h| h.row == row && h.transcript == transcript)?;
        self.held.remove(index)
    }

    pub fn cancel(&mut self) -> Option<Queued> {
        self.held.pop_back()
    }

    pub fn cancel_for(&mut self, agent: &AgentId) -> Option<Queued> {
        let index = self.held.iter().rposition(|h| &h.agent == agent)?;
        self.held.remove(index)
    }

    /// The message to send now that its mind is no longer `working`, taken out so it is sent once.
    /// One whose conversation was emptied since (New chat) is let go, unsent.
    pub fn due(&mut self, working: impl Fn(&AgentId) -> bool, transcript: u64) -> Option<Queued> {
        if !crate::picker::choose::settled() { return None; }
        self.for_transcript(transcript);
        if working(&self.held.front()?.agent) { return None; }
        self.held.pop_front()
    }

    pub(crate) fn after_failed_switch(&mut self) -> Option<Queued> {
        let index = self.held.iter().rposition(|h| h.during_switch)?;
        self.held.remove(index)
    }

    pub fn held(&self) -> Option<&Queued> {
        self.held.front()
    }
}

// ── The Lens's queue, on the UI thread ──────────────────────────────────────────────────────

/// A queued message's bubble: the person's words, drawn as waiting until they are sent.
pub const QUEUED_ROLE: &str = "queued";
/// A queued message taken back while other messages stood after it: drawn as nothing, because a
/// reply still arriving finds its bubble by row and a removed row would move it.
pub const WITHDRAWN_ROLE: &str = "withdrawn";

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
}

fn with_model<R>(ui: &App, f: impl FnOnce(&VecModel<MessageData>) -> R) -> Option<R> {
    let messages = ui.get_messages();
    let model = messages.as_any().downcast_ref::<VecModel<MessageData>>()?;
    Some(f(model))
}

fn set_role(model: &VecModel<MessageData>, row: usize, role: &str, mind: Option<&str>) {
    if let Some(mut m) = model.row_data(row) {
        m.role = role.into();
        if let Some(mind) = mind {
            m.mind = mind.into();
        }
        model.set_row_data(row, m);
    }
}

/// Put `text` in the queue for the active mind, as a queued bubble at the end of the conversation.
pub fn hold(ui: &App, text: &str, composer: &Composer) {
    hold_at(ui, text, composer, None);
}

/// `hold`, for words whose bubble is already in the conversation at `shown` (the direct lane put
/// it there at once, and then found the sentence was the mind's): that bubble waits, and no second
/// is made.
pub fn hold_at(ui: &App, text: &str, composer: &Composer, shown: Option<usize>) {
    let Some(agent) = composer.agent.clone() else { return };
    let transcript = crate::streaming::transcript();
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        q.hold(text, &agent, &composer.mind, transcript, crate::turn_source::typed(), || {
            with_model(ui, |model| match shown {
                Some(row) => {
                    set_role(model, row, QUEUED_ROLE, Some(&composer.mind));
                    row
                }
                None => {
                    model.push(MessageData { role: QUEUED_ROLE.into(), mind: composer.mind.as_str().into(), content: text.into(), ..Default::default() });
                    model.row_count() - 1
                }
            })
            .unwrap_or(0)
        });
        q.mark_spoken(crate::turn_source::source() == crate::turn_source::Source::Spoken);
        q.mark_asked(crate::turn_source::request_origin());
        if crate::say_lane::sending_bare() {
            q.mark_bare();
        }
    });
    ui.set_lens_chat_mode(true);
    publish(ui);
    if let Some(t) = TICKER.with(|t| t.borrow().clone()) {
        t.wake();
    }
}

thread_local! {
    /// The check that sends a held message once its mind has finished: runs only while one is held (#1615).
    static TICKER: RefCell<Option<crate::at_rest::Ticker>> = const { RefCell::new(None) };
}

/// Keep the ticker `hold` wakes.
pub fn set_ticker(t: crate::at_rest::Ticker) {
    TICKER.with(|c| *c.borrow_mut() = Some(t));
}

/// Whether a message is held, waiting for its mind to finish.
fn waiting_for(agent: &AgentId) -> bool {
    let transcript = crate::streaming::transcript();
    QUEUE.with(|q| q.borrow().held.iter().any(|h| h.transcript == transcript && &h.agent == agent))
}

pub fn pending() -> bool {
    QUEUE.with(|q| q.borrow().held().is_some())
}

/// The × belongs only to this bubble in this conversation.
pub fn cancel_row(ui: &App, row: usize) {
    let held = QUEUE.with(|q| q.borrow_mut().cancel_row(row, crate::streaming::transcript()));
    withdraw(ui, held);
}

/// New chat takes back all the waiting messages.
pub fn cancel(ui: &App) {
    while let Some(held) = QUEUE.with(|q| q.borrow_mut().cancel()) {
        withdraw(ui, Some(held));
    }
}

/// Restore typed drafts newest first. restore_draft prepends each one.
pub(crate) fn switch_failed(ui: &App) {
    while let Some(held) = QUEUE.with(|q| q.borrow_mut().after_failed_switch()) {
        if held.typed && held.transcript == crate::streaming::transcript() {
            crate::forward_question::restore_draft(ui, &held.text);
        }
        withdraw(ui, Some(held));
    }
}

/// Stop takes back all the words for this agent and leaves the others alone.
pub fn take_back(ui: &App, agent: &AgentId) -> bool {
    let mut any = false;
    while let Some(held) = QUEUE.with(|q| q.borrow_mut().cancel_for(agent)) {
        any |= withdraw(ui, Some(held));
    }
    any
}

fn withdraw(ui: &App, held: Option<Queued>) -> bool {
    let Some(held) = held else { return false };
    if held.transcript == crate::streaming::transcript() {
        with_model(ui, |model| {
            if held.row + 1 == model.row_count() {
                model.remove(held.row);
            } else {
                set_role(model, held.row, WITHDRAWN_ROLE, None);
            }
        });
    }
    publish(ui);
    true
}

/// The queued message, if its mind has finished: its bubble becomes the person's ordinary one,
/// and the words are handed back with their marks, to be sent as a turn. Taken once.
pub fn due(ui: &App) -> Option<Queued> {
    // Its mind may finish behind the lock: the vault is shut then, and the words wait for the person, and after the unlock for the
    // password they just typed to have been tried on the vault (a second or so).
    if crate::vault_unlock::screen_locked() || crate::vault_unlock::being_opened() {
        return None;
    }
    let transcript = crate::streaming::transcript();
    let working = |agent: &AgentId| {
        super::harness::host().is_some_and(|host| host.active_id() != agent.harness() || host.live_turn(agent).is_some())
            || crate::agents::store().read(|s| s.agent(agent).is_some_and(|a| a.open_turn().is_some()))
    };
    let held = QUEUE.with(|q| q.borrow_mut().due(working, transcript))?;
    with_model(ui, |model| set_role(model, held.row, "user", None));
    publish(ui);
    Some(held)
}

/// Dispatch opens its reply synchronously. Give that reply the space just below
/// the message that left the queue, and let the other messages follow it.
pub fn send_before_waiting(ui: &App, send: impl FnOnce()) {
    let messages = ui.get_messages();
    match messages.as_any().downcast_ref::<VecModel<MessageData>>() {
        Some(model) => reply_before_waiting(model, send),
        None => send(),
    }
}

fn reply_before_waiting(model: &VecModel<MessageData>, send: impl FnOnce()) {
    let transcript = crate::streaming::transcript();
    let mut waiting: std::collections::BTreeMap<_, _> = QUEUE.with(|q| {
        q.borrow().held.iter().filter(|h| h.transcript == transcript).filter_map(|h| {
            let bubble = model.row_data(h.row)?;
            (bubble.role == QUEUED_ROLE).then_some((h.row, bubble))
        }).collect()
    });
    // Only remove from the end. A reply that is still streaming owns its row.
    for &row in waiting.keys().rev() {
        if row + 1 == model.row_count() {
            model.remove(row);
        } else {
            set_role(model, row, WITHDRAWN_ROLE, None);
        }
    }
    // No queue borrow across dispatch. A new chat must never inherit the old bubbles.
    send();
    if transcript != crate::streaming::transcript() {
        return;
    }
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        for entry in q.held.iter_mut().filter(|h| h.transcript == transcript) {
            if let Some(bubble) = waiting.remove(&entry.row) {
                entry.row = model.row_count();
                model.push(bubble);
            }
        }
    });
}

fn publish(ui: &App) {
    let g = ui.global::<AgentsState>();
    let mind = QUEUE.with(|q| q.borrow().held().map(|h| h.mind.clone())).unwrap_or_default();
    g.set_lens_queued_mind(mind.into());
    g.set_lens_queued_note(SharedString::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hermes(working: bool, asking: bool) -> Composer {
        Composer {
            agent: Some(AgentId::new("hermes", AgentId::MAIN)),
            mind: "Hermes Agent".into(),
            working,
            stopping: false,
            turn_id: None,
            asking: asking.then(|| Asking {
                agent: "hermes:main".into(),
                request: "c1".into(),
                prompt: "Which days is this weekend for you?".into(),
            }),
        }
    }

    #[test]
    fn the_composer_says_which_of_its_three_modes_it_is_in_and_enter_does_that() {
        let idle = hermes(false, false);
        assert_eq!((idle.mode(), idle.placeholder().as_str()), (Mode::Idle, "Message Hermes Agent\u{2026}"));
        assert_eq!(idle.enter("Dallas weather this weekend?"), Enter::Send);

        let working = hermes(true, false);
        assert_eq!((working.mode(), working.placeholder().as_str()), (Mode::Queue, "Queue a message for Hermes Agent\u{2026}"));
        assert_eq!(working.enter("and Austin?"), Enter::Queue);

        let asking = hermes(true, true);
        assert_eq!((asking.mode(), asking.placeholder().as_str()), (Mode::Answer, "Answer Hermes Agent\u{2019}s question\u{2026}"));
        assert_eq!(asking.enter("Saturday only"), Enter::Answer(asking.asking.clone().unwrap()), "the free answer, not a new turn");
    }

    #[test]
    fn stop_and_a_new_conversation_close_a_waiting_question_with_the_persons_reason() {
        use crate::agents::model::Question;
        assert_eq!(closes_questions("/stop"), Some(Question::STOPPED_BY_YOU));
        assert_eq!((new_chat(" /New "), new_chat("/reset")), (Some(true), Some(true)));
        assert_eq!((new_chat("/new idea: a red door"), new_chat("new"), new_chat("/newer"), new_chat(" ")), (Some(false), None, None, None));
        assert_eq!(closes_questions("/approve"), None);
        assert_eq!(closes_questions("stop it"), None, "words are not a command");
    }

    #[test]
    fn a_command_goes_straight_on_whatever_the_mode() {
        for composer in [hermes(false, false), hermes(true, false), hermes(true, true)] {
            assert_eq!(composer.enter("/stop"), Enter::Send, "{:?}", composer.mode());
            assert_eq!(composer.enter("  /approve"), Enter::Send);
        }
    }

    #[test]
    fn a_new_message_cannot_overtake_the_queue_between_turns() {
        let idle = hermes(false, false);
        assert_eq!(idle.enter_with_waiting("third", true), Enter::Queue);
        assert_eq!(idle.enter_with_waiting("third", false), Enter::Send);
        assert_eq!(idle.enter_with_waiting("stop", true), Enter::Stop);
        assert_eq!(idle.enter_with_waiting("/stop", true), Enter::Send);
        assert!(matches!(hermes(true, true).enter_with_waiting("yes", true), Enter::Answer(_)));
    }

    #[test]
    fn replies_stay_under_their_own_messages_and_cancel_follows_a_moved_row() {
        let agent = AgentId::new("mind", AgentId::MAIN);
        let model = VecModel::default();
        let push = |role: &str, text: &str| {
            model.push(MessageData { role: role.into(), content: text.into(), ..Default::default() });
            model.row_count() - 1
        };
        let contents = || model.iter().map(|m| m.content.to_string()).collect::<Vec<_>>();
        let transcript = crate::streaming::transcript();
        push("user", "one");
        let running = push("assistant", "reply 1");
        for text in ["two", "three", "four"] {
            QUEUE.with(|q| q.borrow_mut().hold(text, &agent, "Mind", transcript, true, || push(QUEUED_ROLE, text)));
        }
        let send = |answer: &str| {
            let held = QUEUE.with(|q| q.borrow_mut().due(|_| false, transcript)).unwrap();
            set_role(&model, held.row, "user", None);
            let reply = || { push("assistant", answer); };
            reply_before_waiting(&model, reply);
        };
        send("reply 2");
        assert_eq!(contents(), ["one", "reply 1", "two", "reply 2", "three", "four"]);
        assert_eq!(model.row_data(running).unwrap().content, "reply 1");
        let cancelled = QUEUE.with(|q| q.borrow_mut().cancel_row(5, transcript)).unwrap();
        assert_eq!(cancelled.text, "four");
        model.remove(cancelled.row);
        send("reply 3");
        assert_eq!(contents(), ["one", "reply 1", "two", "reply 2", "three", "reply 3"]);
        assert!(!pending());
        println!("{:?}", contents());
    }

    #[test]
    fn three_messages_wait_for_three_turns_in_order() {
        use yantrik_talk::Origin::{Heard, Pressed};
        let mut q = Queue::default();
        let agent = AgentId::new("mind", AgentId::MAIN);
        let messages = [
            (5, "one", true, false, Pressed),
            (6, "two", false, true, Pressed),
            (7, "three", false, true, Heard),
        ];
        for (row, text, typed, spoken, asked) in messages {
            q.hold(text, &agent, "Mind", 1, typed, || row);
            q.mark_spoken(spoken);
            q.mark_asked(asked);
        }
        for (row, text, typed, spoken, asked) in messages {
            assert!(q.due(|_| true, 1).is_none());
            let msg = q.due(|_| false, 1).unwrap();
            assert_eq!((msg.row, msg.text.as_str(), msg.typed, msg.spoken, msg.asked), (row, text, typed, spoken, asked));
            println!("sent {} at row {} ({:?})", msg.text, msg.row, msg.asked);
        }
        assert!(q.due(|_| false, 1).is_none());
    }

    #[test]
    fn a_queued_message_is_sent_exactly_once_when_the_turn_ends() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        let mut rows = 4;
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || { rows += 1; rows });
        assert_eq!(queue.due(|_| true, 7), None, "not while the turn runs");
        let sent = queue.due(|_| false, 7).expect("the turn ended");
        assert_eq!((sent.text.as_str(), sent.row), ("and Austin?", 5));
        assert_eq!(queue.due(|_| false, 7), None, "and only once");
    }

    #[test]
    fn a_cancelled_message_is_never_sent() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        assert_eq!(queue.cancel().map(|q| q.text), Some("and Austin?".to_string()));
        assert_eq!(queue.due(|_| false, 7), None);
    }

    #[test]
    fn cancelling_the_middle_bubble_keeps_both_neighbours_and_their_marks() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("one", &agent, "Hermes Agent", 7, true, || 5);
        queue.mark_bare();
        queue.hold("two", &agent, "Hermes Agent", 7, true, || 6);
        queue.hold("three", &agent, "Hermes Agent", 7, false, || 7);
        assert!(queue.cancel_row(6, 8).is_none());
        assert_eq!(queue.cancel_row(6, 7).unwrap().text, "two");
        assert!(queue.cancel_row(6, 7).is_none());
        let first = queue.due(|_| false, 7).unwrap();
        assert_eq!((first.row, first.bare, first.typed), (5, true, true));
        let last = queue.due(|_| false, 7).unwrap();
        assert_eq!((last.row, last.bare, last.typed), (7, false, false));
        assert!(queue.due(|_| false, 7).is_none());
    }

    #[test]
    fn a_new_chat_lets_go_of_a_queued_message_unsent() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        assert_eq!(queue.due(|_| false, 8), None, "its conversation is gone");
        assert!(queue.held().is_none());
    }

    #[test]
    fn a_queued_message_keeps_whether_the_person_typed_it() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, false, || 5);
        assert!(!queue.due(|_| false, 7).expect("sent").typed, "a message a program sent stays one");
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        queue.hold("and Houston?", &agent, "Hermes Agent", 7, false, || 6);
        assert!(queue.due(|_| false, 7).unwrap().typed);
        assert!(!queue.due(|_| false, 7).unwrap().typed);
    }

    /// A message queued behind a turn is asked as it was when it was queued, not as the turn that is open when it goes.
    #[test]
    fn a_queued_message_keeps_how_it_was_asked() {
        use yantrik_talk::Origin::{Heard, Pressed};
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        queue.mark_asked(crate::turn_source::from_the_composer(crate::turn_source::request_origin));
        assert_eq!(queue.held().unwrap().asked, Pressed);
        queue.hold("and Houston?", &agent, "Hermes Agent", 7, true, || 6);
        assert_eq!(queue.due(|_| false, 7).unwrap().asked, Pressed);
        assert_eq!(queue.due(|_| false, 7).unwrap().asked, Heard);
    }

    #[test]
    fn a_bare_stop_while_a_turn_runs_is_the_stop_control_and_is_consumed() {
        for word in ["stop", "Stop.", " STOP! ", "cancel", "Cancel.", "stop!!"] {
            for composer in [hermes(true, false), Composer { stopping: true, ..hermes(false, false) }] {
                assert_eq!(composer.enter(word), Enter::Stop, "{word:?} in {:?}", composer.mode());
            }
        }
    }

    /// Changed with #1072's review: a bare "stop" or "cancel" used to stop the turn even while the
    /// mind asked a question. It is the person's answer now ("Cancel the subscription? cancel /
    /// keep"); the Stop button covers stopping.
    #[test]
    fn a_bare_stop_or_cancel_while_a_question_is_open_is_the_answer() {
        for word in ["stop", "cancel", "Cancel."] {
            assert!(matches!(hermes(true, true).enter(word), Enter::Answer(_)), "{word:?}");
            assert!(matches!(Composer { stopping: true, ..hermes(true, true) }.enter(word), Enter::Answer(_)), "{word:?}");
        }
    }

    #[test]
    fn other_words_mid_turn_are_held_as_before() {
        for word in ["stop the music", "please stop", "don't stop", "stopwatch", "cancel my 3pm", ""] {
            assert_eq!(hermes(true, false).enter(word), Enter::Queue, "{word:?}");
        }
        assert!(matches!(hermes(true, true).enter("stop the music"), Enter::Answer(_)));
    }

    #[test]
    fn stop_with_no_turn_in_flight_is_a_normal_message() {
        assert_eq!(hermes(false, false).enter("stop"), Enter::Send);
        assert_eq!(hermes(false, false).enter("cancel."), Enter::Send);
    }

    #[test]
    fn the_stop_control_shows_running_then_stopping_and_nothing_when_idle() {
        assert_eq!(hermes(false, false).turn_word(), "");
        assert_eq!(hermes(true, false).turn_word(), "running");
        assert_eq!(Composer { stopping: true, ..hermes(true, false) }.turn_word(), "stopping", "pressed, not yet closed");
        assert_eq!(Composer { stopping: true, ..hermes(false, false) }.turn_word(), "stopping");
    }

    /// The consume rule, read from the source: the Stop arm of `submit` hands the word to the
    /// stop and to nothing else, so it is never sent as a turn and never queued to be.
    #[test]
    fn a_typed_stop_is_never_delivered_as_a_turn_or_queued() {
        let chat = include_str!("chat.rs");
        let submit = chat.split_once("fn submit(").expect("submit").1;
        let submit = &submit[..submit.find("
}
").unwrap()];
        let arm = submit.split_once("Enter::Stop =>").expect("submit handles Enter::Stop").1;
        let arm = arm.lines().next().unwrap();
        assert!(arm.contains("lens_stop::press("), "{arm}");
        assert!(!arm.contains("dispatch(") && !arm.contains("hold(") && !arm.contains("send"), "{arm}");
    }
}

#[cfg(test)]
mod at_rest_tests {
    use super::*;

    #[test]
    fn nothing_held_means_nothing_to_check() {
        assert!(!pending());
        assert!(!crate::at_rest::needed(false, pending()));
    }
}
