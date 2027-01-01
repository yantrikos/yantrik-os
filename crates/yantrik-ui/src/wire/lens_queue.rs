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
        if text.trim_start().starts_with('/') {
            return Enter::Send;
        }
        // A bare "stop" while a turn is in flight is the Stop control, said in words (#1058). Not
        // while the mind asks a question: then it is the answer to it ("Cancel the subscription?
        // cancel / keep"), and the Stop button is there for stopping.
        if (self.working || self.stopping) && self.asking.is_none() && is_bare_stop(text) {
            return Enter::Stop;
        }
        match (self.mode(), &self.asking) {
            (Mode::Answer, Some(asking)) => Enter::Answer(asking.clone()),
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

/// The one message waiting for a mind to finish.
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

/// At most one queued message. A second replaces the first's words rather than lining up behind
/// it: a person who typed twice while the mind worked usually corrected themselves, and two queued
/// turns would each start a run the mind had not seen the other's answer to. The bubble says it
/// was replaced, so nothing is dropped unseen.
#[derive(Debug, Default)]
pub struct Queue {
    held: Option<Queued>,
}

impl Queue {
    /// Hold `text` for `agent`. A message already held keeps its bubble and takes the new words;
    /// otherwise `bubble` puts one in the conversation and gives its row. True when it replaced one.
    pub fn hold(&mut self, text: &str, agent: &AgentId, mind: &str, transcript: u64, typed: bool, bubble: impl FnOnce() -> usize) -> bool {
        if let Some(held) = self.held.as_mut().filter(|h| h.transcript == transcript) {
            held.text = text.to_string();
            held.agent = agent.clone();
            held.mind = mind.to_string();
            held.typed = typed;
            held.asked = Default::default();
            held.bare = false;
            held.during_switch = crate::picker::choose::changing();
            return true;
        }
        self.held = Some(Queued { during_switch: crate::picker::choose::changing(), text: text.to_string(), agent: agent.clone(), mind: mind.to_string(), row: bubble(), transcript, typed, spoken: false, asked: Default::default(), bare: false });
        false
    }

    /// The message held was said aloud (or, by `false`, was not): kept with it, for the turn it will be.
    pub fn mark_spoken(&mut self, spoken: bool) {
        if let Some(held) = self.held.as_mut() {
            held.spoken = spoken;
        }
    }

    /// How the message held was asked. Not said, it counts as heard.
    pub fn mark_asked(&mut self, asked: yantrik_talk::Origin) {
        if let Some(held) = self.held.as_mut() {
            held.asked = asked;
        }
    }

    /// The message held is the words of "Ask the Mind instead": it goes with no files when it is sent.
    pub fn mark_bare(&mut self) {
        if let Some(held) = self.held.as_mut() {
            held.bare = true;
        }
    }

    /// Take it back before it is sent.
    pub fn cancel(&mut self) -> Option<Queued> {
        self.held.take()
    }

    /// Take back the message held for `agent` and no other: a Stop of one mind leaves a message
    /// queued behind another alone.
    pub fn cancel_for(&mut self, agent: &AgentId) -> Option<Queued> {
        if self.held.as_ref().is_some_and(|h| &h.agent == agent) {
            self.held.take()
        } else {
            None
        }
    }

    /// The message to send now that its mind is no longer `working`, taken out so it is sent once.
    /// One whose conversation was emptied since (New chat) is let go, unsent.
    pub fn due(&mut self, working: impl Fn(&AgentId) -> bool, transcript: u64) -> Option<Queued> {
        if !crate::picker::choose::settled() { return None; }
        if self.held.as_ref().is_some_and(|h| h.transcript != transcript) {
            self.held = None;
        }
        if self.held.as_ref().is_some_and(|h| !working(&h.agent)) {
            return self.held.take();
        }
        None
    }

    pub(crate) fn after_failed_switch(&mut self) -> Option<Queued> {
        self.held.take_if(|h| h.during_switch)
    }

    pub fn held(&self) -> Option<&Queued> {
        self.held.as_ref()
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

fn set_role(model: &VecModel<MessageData>, row: usize, role: &str, text: Option<&str>) {
    if let Some(mut m) = model.row_data(row) {
        m.role = role.into();
        if let Some(text) = text {
            m.content = SharedString::from(text);
        }
        model.set_row_data(row, m);
    }
}

/// The bubble the direct lane put in the conversation for words that then replaced a message already held: the held
/// bubble takes the new words (`Queue::hold`), so this one is a second showing of them and goes (#1931). `None`
/// when the words made the held bubble themselves, or the lane showed nothing.
pub fn second_showing(shown: Option<usize>, replaced: bool, held_row: Option<usize>) -> Option<usize> {
    shown.filter(|row| replaced && held_row != Some(*row))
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
    let replaced = QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        let replaced = q.hold(text, &agent, &composer.mind, transcript, crate::turn_source::typed(), || {
            with_model(ui, |model| match shown {
                Some(row) => {
                    set_role(model, row, QUEUED_ROLE, None);
                    row
                }
                None => {
                    model.push(MessageData { role: QUEUED_ROLE.into(), content: text.into(), ..Default::default() });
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
        if replaced {
            if let Some(row) = q.held().map(|h| h.row) {
                with_model(ui, |model| set_role(model, row, QUEUED_ROLE, Some(text)));
            }
        }
        // The words show once: the lane's own bubble for them is withdrawn when the held bubble took them.
        if let Some(row) = second_showing(shown, replaced, q.held().map(|h| h.row)) {
            with_model(ui, |model| {
                if row + 1 == model.row_count() {
                    model.remove(row);
                } else {
                    set_role(model, row, WITHDRAWN_ROLE, None);
                }
            });
        }
        replaced
    });
    ui.set_lens_chat_mode(true);
    publish(ui, replaced);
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
pub fn pending() -> bool {
    QUEUE.with(|q| q.borrow().held().is_some())
}

/// The × on the queued bubble: it is taken back and never sent.
pub fn cancel(ui: &App) {
    let held = QUEUE.with(|q| q.borrow_mut().cancel());
    withdraw(ui, held);
}

/// A failed switch must not release the new message to the old provider.
pub(crate) fn switch_failed(ui: &App) {
    let Some(held) = QUEUE.with(|q| q.borrow_mut().after_failed_switch()) else { return };
    if held.typed && held.transcript == crate::streaming::transcript() {
        crate::forward_question::restore_draft(ui, &held.text);
    }
    withdraw(ui, Some(held));
}

/// The Stop of `agent`: the message queued for it is taken back and never sent. Whether there was
/// one. The words are not put back in the composer; the bubble is withdrawn.
pub fn take_back(ui: &App, agent: &AgentId) -> bool {
    let held = QUEUE.with(|q| q.borrow_mut().cancel_for(agent));
    withdraw(ui, held)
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
    publish(ui, false);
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
    publish(ui, false);
    Some(held)
}

/// What the queued bubble says under the words: whose finishing sends it, and that a second
/// message replaced the first.
fn publish(ui: &App, replaced: bool) {
    let g = ui.global::<AgentsState>();
    let mind = QUEUE.with(|q| q.borrow().held().map(|h| h.mind.clone())).unwrap_or_default();
    g.set_lens_queued_mind(mind.into());
    g.set_lens_queued_note(if replaced { "Replaced your earlier queued message".into() } else { SharedString::default() });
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
    fn a_queued_message_is_sent_exactly_once_when_the_turn_ends() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        let mut rows = 4;
        assert!(!queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || { rows += 1; rows }));
        assert_eq!(queue.due(|_| true, 7), None, "not while the turn runs");
        let sent = queue.due(|_| false, 7).expect("the turn ended");
        assert_eq!((sent.text.as_str(), sent.row), ("and Austin?", 5));
        assert_eq!(queue.due(|_| false, 7), None, "and only once");
    }

    /// #1931 round 3: words the lane showed and then passed on while another message waits show once.
    #[test]
    fn words_passed_on_while_another_waits_show_once() {
        // The lane showed them at row 9; the message held at row 5 takes them: row 9 goes.
        assert_eq!(second_showing(Some(9), true, Some(5)), Some(9));
        // Nothing held before: the lane's bubble becomes the held one, and stays.
        assert_eq!(second_showing(Some(9), false, Some(9)), None);
        // The same row, or no row shown (a message the lane never showed): nothing to withdraw.
        assert_eq!(second_showing(Some(5), true, Some(5)), None);
        assert_eq!(second_showing(None, true, Some(5)), None);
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
    fn a_second_message_replaces_the_first_in_the_same_bubble() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        let replaced = queue.hold("and Houston?", &agent, "Hermes Agent", 7, true, || panic!("no second bubble"));
        assert!(replaced);
        let sent = queue.due(|_| false, 7).unwrap();
        assert_eq!((sent.text.as_str(), sent.row), ("and Houston?", 5));
    }

    /// The words of "Ask the Mind instead" stay bare while they wait; words that replace them are an ordinary message again.
    #[test]
    fn queued_words_of_ask_the_mind_go_without_files_until_replaced() {
        let agent = AgentId::new("hermes", AgentId::MAIN);
        let mut queue = Queue::default();
        queue.hold("and Austin?", &agent, "Hermes Agent", 7, true, || 5);
        assert!(!queue.held().unwrap().bare, "an ordinary message carries its files");
        queue.mark_bare();
        assert!(queue.held().unwrap().bare);
        queue.hold("and Houston?", &agent, "Hermes Agent", 7, true, || panic!("no second bubble"));
        assert!(!queue.held().unwrap().bare, "the words that replaced them are a message of their own");
        queue.mark_bare();
        assert!(queue.due(|_| false, 7).unwrap().bare, "it is sent bare");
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
        queue.hold("and Houston?", &agent, "Hermes Agent", 7, false, || panic!("no second bubble"));
        assert!(!queue.due(|_| false, 7).unwrap().typed, "a replacement takes the replacing message's mark");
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
        queue.hold("and Houston?", &agent, "Hermes Agent", 7, true, || panic!("no second bubble"));
        assert_eq!(queue.due(|_| false, 7).unwrap().asked, Heard, "words that replaced them bring their own mark, or none");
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
