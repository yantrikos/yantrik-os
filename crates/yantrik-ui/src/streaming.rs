//! Shared token streaming — the chat panel's pump, used by on_send_message and on_lens_submit.
//!
//! Each answer gets a bubble and a 16ms timer that appends whatever arrives to that bubble until
//! the stream ends.
//!
//! # Why a list of streams and not one
//!
//! There used to be one slot holding one timer, and starting a second answer replaced it. Since
//! the pump's receiver lives in the timer's closure, replacing the timer dropped the receiver of
//! the answer still arriving — and the sender on the other side is the harness host's channel for
//! that turn. The host saw the send fail, dropped the turn, and refused every chunk after it:
//! "turn 18 is not one this harness was given".
//!
//! A mind working on a long task and a person typing something else meanwhile is not an edge
//! case. It is exactly what an approval is: Hermes asked to run a command, the person answered
//! `/approve` — and that answer killed the task that was waiting for it. Everything the agent said
//! for the next twenty minutes had nowhere to go, and the conversation looked dead while the work
//! carried on.
//!
//! So every stream keeps its own pump and its own bubble, and a stream ends only when its own
//! answer ends. Finished pumps are pruned when the next one starts.
//!
//! # Why a bubble is a row in a transcript, not just a row
//!
//! A pump finds its bubble by row, and rows are only ever appended — until New chat empties the
//! conversation. New chat waits for the answering mind to finish, but not for a mind the person
//! has switched away from. On VM 541 a Hermes turn was stuck, the person switched to Yantrik Mind
//! and started afresh, and Hermes's pump went on writing to its old row: the row the Mind's reply
//! now stood in, which opened with Hermes's "⏳ Working — 3 min" line. So a bubble also names the
//! transcript it was opened in ([`clear`] starts a new one), and a pump whose transcript is gone
//! writes nothing more and stops listening. The harness host then treats that turn as one the
//! person left, the way New chat always meant: it keeps it on the Agents screen and tells the
//! late answer as a notification.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::{Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::bridge::CompanionBridge;
use crate::markdown;
use crate::{App, ContentBlock, MessageData};

/// One running pump: whether it has finished, and whatever has to stay alive for it to run.
struct Stream {
    done: Rc<Cell<bool>>,
    /// An answer arriving. `false` for a wait of the shell's own ([`wait_for`]): the panel is not thinking for that one, and an
    /// answer that ends beside it must still put the spinner out.
    answer: bool,
    /// The timer driving this pump. Held as `Any` only so the bookkeeping below can be tested
    /// without a Slint event loop to own a real `Timer`.
    _driver: Box<dyn std::any::Any>,
}

/// The answers arriving on screen right now.
///
/// Held by the callback that starts streams, so the timers outlive the call that created them.
#[derive(Clone, Default)]
pub struct Streams(Rc<RefCell<Vec<Stream>>>);

impl Streams {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many answers are still arriving.
    pub fn active(&self) -> usize {
        self.0.borrow().iter().filter(|s| s.answer && !s.done.get()).count()
    }

    fn remember(&self, done: Rc<Cell<bool>>, timer: Timer) {
        self.keep(done, Box::new(timer));
    }

    fn keep(&self, done: Rc<Cell<bool>>, driver: Box<dyn std::any::Any>) {
        self.hold(done, driver, true);
    }

    fn hold(&self, done: Rc<Cell<bool>>, driver: Box<dyn std::any::Any>, answer: bool) {
        // A finished pump has nothing left to do; dropping its timer here is the cleanup that
        // used to happen by replacing the single slot. A pump still running is left alone, which
        // is the whole point.
        self.let_go();
        self.0.borrow_mut().push(Stream { done, answer, _driver: driver });
    }

    /// Drop every finished pump, and its timer with it.
    ///
    /// A pump calls this from its own last tick. Until it did, a finished pump was dropped only
    /// when the *next* answer began ([`Streams::keep`]), so after the first answer of a session its
    /// 16 ms timer fired for as long as nobody asked anything else: on the test VM (11 Dec 2026)
    /// the UI thread woke 4 to 5 times a second in a fresh session and 58 times a second from the
    /// first Lens answer on, with nothing on screen changing (#1615). Dropping a `Timer` inside
    /// its own callback is what the other waits in `wire/` already do.
    /// A pump's end: mark it finished, say whether nothing else is arriving (the panel's spinner
    /// stops only then), and let go of every finished pump's timer, this one's included.
    fn finish(&self, done: &Cell<bool>) -> bool {
        done.set(true);
        let idle = self.active() == 0;
        self.let_go();
        idle
    }

    fn let_go(&self) {
        // Taken out first and dropped after the borrow ends: a driver's drop must never find the
        // list borrowed.
        let finished: Vec<Stream> = {
            let mut streams = self.0.borrow_mut();
            let (done, live) = std::mem::take(&mut *streams).into_iter().partition(|s| s.done.get());
            *streams = live;
            done
        };
        drop(finished);
    }
}

thread_local! {
    /// Which transcript the conversation is showing: one more each time [`clear`] empties it. Only
    /// the UI thread, which owns the transcript, reads or writes it.
    static TRANSCRIPT: Cell<u64> = const { Cell::new(0) };
}

/// Which transcript the conversation is showing now.
pub(crate) fn transcript() -> u64 {
    TRANSCRIPT.with(Cell::get)
}

/// Empty the conversation (New chat). Every answer still arriving loses its bubble with it, and
/// none of them may write into the bubbles that take their rows next.
pub fn clear(model: &VecModel<MessageData>) {
    model.set_vec(Vec::new());
    TRANSCRIPT.with(|t| t.set(t.get() + 1));
}

/// Where one answer is drawn: its row, in the transcript it was opened in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bubble {
    row: usize,
    transcript: u64,
}

impl Bubble {
    /// A new reply bubble at the end of the conversation, signed by `speaker`.
    fn open(model: &VecModel<MessageData>, speaker: &Speaker) -> Bubble {
        model.push(reply_bubble(speaker));
        Bubble { row: model.row_count() - 1, transcript: transcript() }
    }

    /// Whether the bubble is still in the conversation. Its row may hold another reply now.
    fn here(&self) -> bool {
        self.transcript == transcript()
    }
}

/// What one token did to its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Took {
    More,
    Done,
    /// The bubble went with the conversation it was in.
    Gone,
}

/// One answer as it arrives: what it has said, and the bubble it says it in.
struct Reply {
    bubble: Bubble,
    /// The reply as it arrived, trail lines and all. The bubble shows it without them while it
    /// streams, and gets the whole of it back at the end, for the fold.
    whole: String,
    /// `__REPLACE__` was seen: the next token is the whole reply (tool calls use it to strip raw
    /// XML from what was already streamed).
    replace_next: bool,
    /// The answer to a spoken request is read aloud as it arrives (`aloud_shell`); `None` for every other turn.
    aloud: Option<crate::aloud_shell::Listening>,
}

impl Reply {
    fn new(bubble: Bubble, aloud: Option<crate::aloud_shell::Listening>) -> Reply {
        Reply { bubble, whole: String::new(), replace_next: false, aloud }
    }

    /// Put one token where it belongs: in this answer's own bubble, and nowhere else.
    fn take(&mut self, model: &VecModel<MessageData>, token: String) -> Took {
        if !self.bubble.here() {
            return Took::Gone;
        }
        if token == "__DONE__" {
            return Took::Done;
        }
        // The run this reply was: its link, not its text. Never the desktop's own offer to leave
        // Private mode, which only the desktop puts on a bubble (`streaming::offer`).
        // Nor the lane's "Undo" (`say_lane::UNDO_LINK`) or its "Add" (`say_lane::CONFIRM_LINK`): a mind's stream cannot put a button on its own bubble.
        if matches!(token.strip_prefix(RUN_MARK), Some(r) if r == crate::private_mode::LEAVE_LINK || r == crate::say_lane::UNDO_LINK || r == crate::say_lane::CONFIRM_LINK || r == crate::say_lane::ASKED_LINK || r == crate::say_lane::MADE_LINK || r == crate::say_lane::MIND_LINK) {
            return Took::More;
        }
        if let Some(run) = token.strip_prefix(RUN_MARK) {
            if let Some(mut bubble) = model.row_data(self.bubble.row) {
                bubble.run = run.into();
                model.set_row_data(self.bubble.row, bubble);
            }
            return Took::More;
        }
        if token == "__REPLACE__" {
            self.replace_next = true;
            return Took::More;
        }
        if let Some(mut bubble) = model.row_data(self.bubble.row) {
            if std::mem::take(&mut self.replace_next) {
                // What the mind took back is not said any more: the replacement is read in its place, once.
                if let Some(aloud) = self.aloud.as_mut() {
                    aloud.replace(&token);
                }
                self.whole = token;
            } else {
                if let Some(aloud) = self.aloud.as_mut() {
                    aloud.push(&token);
                }
                self.whole.push_str(&token);
            }
            bubble.content = SharedString::from(crate::trail::without_trail(&self.whole));
            model.set_row_data(self.bubble.row, bubble);
        }
        Took::More
    }

    /// The answer has ended: the bubble stops streaming and gets its whole text, under its
    /// timeline.
    fn finish(&self, model: &VecModel<MessageData>) {
        let row = self.bubble.row;
        if !self.bubble.here() {
            return;
        }
        let Some(mut bubble) = model.row_data(row) else { return };
        bubble.is_streaming = false;
        if crate::answered_turns::summarised(&bubble.run) {
            bubble.model = if bubble.model.is_empty() {
                "Older messages were summarised".into()
            } else {
                format!("{} · Older messages were summarised", bubble.model).into()
            };
        }
        if !self.whole.is_empty() {
            bubble.content = SharedString::from(self.whole.as_str());
        }
        let blocks = parse_content_blocks(&bubble.content);
        bubble.blocks = with_timeline(blocks, &crate::wire::lens_stopped::fold(row, &bubble.mind, &bubble.content));
        model.set_row_data(row, bubble);
    }
}

/// Who says a reply (#673): the mind answering when it begins, and the model it is on. Kept on
/// the message, so switching mind later never relabels it: `use_harness companion` used to put
/// the Mind's earlier answers under "Yantrik Companion", because every bubble was labelled with
/// whichever mind was answering now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Speaker {
    pub mind: String,
    pub model: String,
}

impl Speaker {
    /// The mind answering now, as the picker names it.
    pub fn now() -> Speaker {
        crate::picker::speaker()
    }

    /// The built-in companion, which speaks unprompted whoever is answering the person.
    pub fn companion() -> Speaker {
        Speaker { mind: crate::wire::harness::BUILTIN_NAME.to_string(), model: String::new() }
    }
}

/// A reply's bubble, before its first word: empty, streaming, and signed by `speaker`.
pub fn reply_bubble(speaker: &Speaker) -> MessageData {
    MessageData {
        run: Default::default(),
        role: "assistant".into(),
        content: "".into(),
        is_streaming: true,
        blocks: ModelRc::default(),
        mind: speaker.mind.as_str().into(),
        model: speaker.model.as_str().into(),
    }
}

/// The same thing, from whatever is answering.
///
/// Split out because the body had the builtin companion welded into it: it called
/// `bridge.send_message` itself, so every message anyone typed went to the builtin no matter
/// which mind the picker said was driving. The harness host, the socket, the picker and the
/// status-bar chip were all built and all correct, and the conversation walked straight past
/// them. Selecting a mind changed a label.
pub fn stream_into(
    ui_weak: slint::Weak<App>,
    token_rx: crossbeam_channel::Receiver<String>,
    text: &str,
    streams: &Streams,
) {
    // The turn begins here, on the thread that sent it: how it began is read now, and a new message ends what was said.
    let aloud = crate::aloud_shell::begin(crate::turn_source::source());
    if aloud.is_some() {
        crate::aloud_shell::watch(&ui_weak);
    }
    let Some(bubble) = open_bubbles(&ui_weak, Some(text), &Speaker::now()) else {
        return;
    };
    pump(ui_weak, token_rx, bubble, streams, aloud);
}

/// Wait on the event loop, without blocking it, for what a worker sends back, and hand each message
/// to `on_message` on the UI thread. `on_message` says whether that was the last (`true`). Held by
/// `streams` like a pump is, and let go when it ends. Nothing here gives up: whoever waits decides,
/// on a message of its own or in `on_tick`, which is asked every few milliseconds with how long it
/// has been and says whether to stop waiting.
pub fn wait_for<T: 'static>(
    streams: &Streams,
    rx: std::sync::mpsc::Receiver<T>,
    mut on_message: impl FnMut(T) -> bool + 'static,
    mut on_tick: impl FnMut(Duration) -> bool + 'static,
    on_gone: impl FnOnce() + 'static,
) {
    let done = Rc::new(Cell::new(false));
    let timer = Timer::default();
    let (finished, held) = (done.clone(), streams.clone());
    let started = std::time::Instant::now();
    let on_gone = RefCell::new(Some(on_gone));
    timer.start(TimerMode::Repeated, Duration::from_millis(5), move || {
        if finished.get() {
            return;
        }
        let mut end = false;
        loop {
            match rx.try_recv() {
                Ok(m) => {
                    if on_message(m) {
                        end = true;
                        break;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if let Some(f) = on_gone.borrow_mut().take() {
                        f();
                    }
                    end = true;
                    break;
                }
            }
        }
        if !end && on_tick(started.elapsed()) {
            end = true;
        }
        if end {
            held.finish(&finished);
        }
    });
    streams.hold(done, Box::new(timer), false);
}

/// Put a finished message in the conversation: `asked` as the person's bubble first when given,
/// then `said` under `role`. For words the desktop itself says (`"desktop"`), which the bubble
/// labels as the desktop's so they are never read as the mind's.
pub fn say(ui_weak: &slint::Weak<App>, asked: Option<&str>, role: &str, said: &str) {
    let Some(ui) = ui_weak.upgrade() else { return };
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<MessageData>>() else { return };
    if let Some(text) = asked {
        model.push(MessageData {
            run: Default::default(),
            role: "user".into(),
            content: SharedString::from(text),
            is_streaming: false,
            blocks: ModelRc::default(),
            mind: Default::default(),
            model: Default::default(),
        });
        enter_chat(&ui, text);
    }
    model.push(MessageData {
        run: Default::default(),
        role: role.into(),
        content: SharedString::from(said),
        is_streaming: false,
        blocks: ModelRc::default(),
        mind: Default::default(),
        model: Default::default(),
    });
}

/// The chat is up with `text` in it, and the search field no longer holds those words: the reply box is made from that field, so
/// the first question of an empty chat stood in it a second time, to be sent again with whatever was typed next.
fn enter_chat(ui: &App, text: &str) {
    if ui.get_lens_input_text().trim() == text.trim() {
        ui.set_lens_input_text(SharedString::default());
    }
    ui.set_lens_chat_mode(true);
}

/// Put the person's own words in the conversation at once, and say which row they are. The line
/// that answers them follows under them when it is ready (`say_lane`).
pub fn person_said(ui_weak: &slint::Weak<App>, text: &str) -> Option<usize> {
    let ui = ui_weak.upgrade()?;
    let messages = ui.get_messages();
    let model = messages.as_any().downcast_ref::<VecModel<MessageData>>()?;
    model.push(MessageData {
        run: Default::default(),
        role: "user".into(),
        content: SharedString::from(text),
        is_streaming: false,
        blocks: ModelRc::default(),
        mind: Default::default(),
        model: Default::default(),
    });
    enter_chat(&ui, text);
    Some(model.row_count() - 1)
}

/// `say` as the desktop, with a link under the words: `link` is what the bubble's link carries
/// (a run id, or `private_mode::LEAVE_LINK`).
pub fn offer(ui_weak: &slint::Weak<App>, asked: Option<&str>, said: &str, link: &str) {
    say(ui_weak, asked, "desktop", said);
    let Some(ui) = ui_weak.upgrade() else { return };
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<MessageData>>() else { return };
    let last = model.row_count().saturating_sub(1);
    if let Some(mut row) = model.row_data(last) {
        row.run = link.into();
        model.set_row_data(last, row);
    }
}

/// Stream an answer into a bubble of its own, under a question already in the conversation.
pub fn stream_answer(ui_weak: slint::Weak<App>, token_rx: crossbeam_channel::Receiver<String>, streams: &Streams) {
    let aloud = crate::aloud_shell::begin(crate::turn_source::source());
    if aloud.is_some() {
        crate::aloud_shell::watch(&ui_weak);
    }
    let Some(bubble) = open_bubbles(&ui_weak, None, &Speaker::now()) else {
        return;
    };
    pump(ui_weak, token_rx, bubble, streams, aloud);
}

/// Start a proactive AI stream — only the assistant's response is shown (no user bubble).
/// Used for morning brief and other proactive messages where the AI speaks first.
pub fn start_proactive_stream(
    ui_weak: slint::Weak<App>,
    bridge: &Arc<CompanionBridge>,
    hidden_prompt: &str,
    streams: &Streams,
) {
    // The companion speaks first here, whoever is answering the person.
    let Some(bubble) = open_bubbles(&ui_weak, None, &Speaker::companion()) else {
        return;
    };
    pump(ui_weak, bridge.send_message(hidden_prompt.to_string()), bubble, streams, None);
}

/// Restore both sides even if a different mind is active during startup.
pub fn stream_saved(
    ui: slint::Weak<App>, prompt: &str, mind: &str, rx: crossbeam_channel::Receiver<String>, streams: &Streams,
) {
    let speaker = Speaker { mind: mind.to_string(), model: String::new() };
    if let Some(bubble) = open_bubbles(&ui, Some(prompt), &speaker) {
        pump(ui, rx, bubble, streams, None);
    }
}

fn append_bubbles(model: &VecModel<MessageData>, asked: Option<&str>, speaker: &Speaker) -> Bubble {
    if let Some(text) = asked {
        model.push(MessageData {
            run: Default::default(),
            role: "user".into(),
            content: SharedString::from(text),
            is_streaming: false,
            blocks: ModelRc::default(),
            mind: Default::default(),
            model: Default::default(),
        });
    }
    Bubble::open(model, speaker)
}

/// Add the bubbles an answer streams into. Returns the assistant's bubble.
///
/// Its own row, not "the last row": with two answers arriving at once, the last row belongs to
/// whichever started most recently, and the other one would write its words into it. Rows are
/// only appended within a transcript, so the row keeps pointing at the same message for as long
/// as the bubble is [`Bubble::here`].
fn open_bubbles(ui_weak: &slint::Weak<App>, asked: Option<&str>, speaker: &Speaker) -> Option<Bubble> {
    let ui = ui_weak.upgrade()?;
    let messages = ui.get_messages();
    let model = messages.as_any().downcast_ref::<VecModel<MessageData>>()?;
    let bubble = append_bubbles(model, asked, speaker);
    ui.set_is_generating(true);
    crate::wire::agents::speed_up();
    ui.set_is_thinking(true);
    ui.set_companion_status("thinking".into());
    // Readable from the companion worker thread, which cannot touch a Slint property and must
    // not put an unprompted message into a transcript that is mid-answer.
    crate::wire::notifications::note_answer_started();
    if let Some(text) = asked {
        // Shown, not merely recorded.
        enter_chat(&ui, text);
    }
    Some(bubble)
}

/// A token naming the run a reply was (`mind:main#n`), sent just before `__DONE__`.
pub const RUN_MARK: &str = "__RUN__:";

/// Take every token that has arrived. `one` takes a token and says whether the answer goes on.
///
/// A sender that is gone ends the answer. It will never say `__DONE__`, and `while let Ok(..)`
/// read "gone" as "nothing yet": the pump then polled every 16 ms for ever, its bubble still
/// streaming and the panel still thinking (a harness whose channel is dropped mid-answer; the
/// 180 s ceiling in `wire/notifications.rs` is for the same case).
fn drain(rx: &crossbeam_channel::Receiver<String>, mut one: impl FnMut(String) -> Took) -> Took {
    loop {
        match rx.try_recv() {
            Ok(token) => {
                let took = one(token);
                if took != Took::More {
                    return took;
                }
            }
            Err(crossbeam_channel::TryRecvError::Empty) => return Took::More,
            Err(crossbeam_channel::TryRecvError::Disconnected) => return Took::Done,
        }
    }
}

/// Poll one answer at 60fps and append it to its own bubble.
fn pump(
    ui_weak: slint::Weak<App>,
    token_rx: crossbeam_channel::Receiver<String>,
    bubble: Bubble,
    streams: &Streams,
    aloud: Option<crate::aloud_shell::Listening>,
) {
    let done_flag = Rc::new(Cell::new(false));
    let finished = done_flag.clone();
    let mine = streams.clone();
    // Held so that it can be let go of: an answer whose bubble is gone stops being listened to.
    let receiver = RefCell::new(Some(token_rx));
    let reply = RefCell::new(Reply::new(bubble, aloud));

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        crate::timer_census::tick(concat!(file!(), ":", line!()));
        if finished.get() {
            return;
        }
        let ui = ui_weak.upgrade();
        let messages = ui.as_ref().map(|ui| ui.get_messages());
        let model = messages.as_ref().and_then(|m| m.as_any().downcast_ref::<VecModel<MessageData>>());
        let mut took = if reply.borrow().bubble.here() { Took::More } else { Took::Gone };
        if took == Took::More {
            if let Some(rx) = receiver.borrow().as_ref() {
                took = drain(rx, |token| match model {
                    Some(model) => reply.borrow_mut().take(model, token),
                    None if token == "__DONE__" => Took::Done,
                    None => Took::More,
                });
            }
        }
        match took {
            Took::More => return,
            Took::Done => {
                if let Some(aloud) = reply.borrow_mut().aloud.as_mut() {
                    aloud.finish();
                }
                if let Some(model) = model {
                    reply.borrow().finish(model);
                }
                // What the OS's record says this turn made is read off this thread and joins the
                // reply between its steps and its words (`wire::lens_deeds`).
                if let Some(ui) = ui.as_ref().filter(|_| reply.borrow().bubble.here()) {
                    crate::wire::lens_deeds::follow(ui, reply.borrow().bubble.row, reply.borrow().bubble.transcript);
                }
            }
            // Its conversation was emptied. Whatever it says next belongs to no bubble here, and
            // listening on would only keep the host from knowing the person left it.
            Took::Gone => {
                drop(receiver.borrow_mut().take());
                // Its conversation was emptied (a new chat): nothing of it is said any more.
                if reply.borrow().aloud.is_some() {
                    crate::aloud_shell::quiet(yantrik_aloud::queue::Quiet::NewChat);
                }
            }
        }
        // The pump's end. Its timer stops here, not when the next answer begins: this closure is
        // running out of a timer that is already let go of, and touches only its own locals below.
        let idle = mine.finish(&finished);
        crate::wire::notifications::note_answer_ended();
        // Still thinking, if something else is. The spinner belongs to the panel, not to one
        // answer, and turning it off here would hide work that is still running.
        if let Some(ui) = ui.as_ref().filter(|_| idle) {
            ui.set_is_generating(false);
            ui.set_is_thinking(false);
            ui.set_companion_status("idle".into());
        }
    });
    streams.remember(done_flag, timer);
}

/// The finished reply as its bubble draws it: its timeline first, in the order the work happened,
/// then its words, with no step left among them.
///
/// The timeline is the one the Lens followed in the Agents store, where every call is, whether a
/// harness reported it or wrote it as a trail line; the trail lines in the text are the same calls
/// told again, so they are dropped. A reply the Lens did not follow (the built-in companion keeps no
/// turn in the store) has only the calls its own text told: those are lifted out of the text to the
/// top, in the Lens's words, so the reply still says what it did before what it says.
fn with_timeline(blocks: ModelRc<ContentBlock>, entries: &[crate::wire::lens_timeline::Entry]) -> ModelRc<ContentBlock> {
    let mut all: Vec<ContentBlock> = if entries.is_empty() {
        blocks.iter().filter(|b| b.block_type == "tool").map(step_of_trail).collect()
    } else {
        crate::wire::lens_timeline::blocks(entries)
    };
    if all.is_empty() {
        return blocks;
    }
    all.extend(blocks.iter().filter(|b| b.block_type != "tool"));
    ModelRc::new(VecModel::from(all))
}

/// A call read off the reply's text, as a step of its timeline: the Lens's words for it, and what
/// it opens to.
fn step_of_trail(block: ContentBlock) -> ContentBlock {
    let args: serde_json::Value = serde_json::from_str(&block.call.arguments).unwrap_or(serde_json::Value::Null);
    let phrase = crate::wire::step_words::of_call(&block.call.name, &block.call.target, &args, "");
    let (text, state) = if block.call.status == "failed" { (phrase.failed(), "failed") } else { (phrase.done(), "done") };
    ContentBlock {
        block_type: "step".into(),
        text: text.into(),
        call: crate::ToolCallData { status: state.into(), ..block.call },
        ..Default::default()
    }
}

/// Parse message content into styled blocks for rich rendering.
fn parse_content_blocks(content: &SharedString) -> ModelRc<ContentBlock> {
    let text = content.to_string();
    if text.trim().is_empty() {
        return ModelRc::default();
    }

    let blocks = crate::markdown_blocks::content_blocks(markdown::parse_blocks(&text));
    ModelRc::new(VecModel::from(blocks))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the bubble is handed when an answer finishes: a tool call arrives as a `tool` block
    /// whose card holds the one line and the whole arguments — the exact thing the person clicks
    /// open. On the version #125 fixed, the same text reached the bubble as a prose block reading
    /// `⚙️ os_act studio.generate …` with nowhere to put the arguments.
    #[test]
    fn a_finished_answer_hands_the_bubble_each_call_with_its_arguments() {
        let blocks = parse_content_blocks(&SharedString::from(
            "On it.\n⚙️ os_act studio.generate {\"args\":{\"prompt\":\"a red kite over the sea\"}}\n\nDone.",
        ));
        let tool = blocks.row_data(1).expect("the call is the second block");
        assert_eq!(tool.block_type, "tool");
        assert_eq!(tool.call.summary, "os_act studio.generate prompt=\"a red kite over the sea\"");
        assert!(tool.call.arguments.contains("\"prompt\": \"a red kite over the sea\""));
        let prose = blocks.row_data(2).expect("the answer goes on after the call");
        assert_eq!(prose.text, "Done.");
        assert_eq!(prose.call.summary, "", "a paragraph carries no call");
    }

    /// The trail lines of a reply still arriving are steps above it, not its words; the whole text
    /// keeps them, so the finished reply can still find its calls.
    #[test]
    fn trail_lines_are_left_out_while_streaming_and_kept_for_the_fold() {
        let whole = "Saving that.\n⚙️ memory_remember {\"text\": \"tea, no sugar\"}\nDone, I\u{2019}ll remember.";
        let shown = crate::trail::without_trail(whole);
        assert_eq!(shown, "Saving that.\nDone, I\u{2019}ll remember.");
        assert!(!shown.contains('\u{2699}') && !shown.contains('{'));
        assert_eq!(crate::trail::without_trail("⚙️ os_ac"), "", "a call still arriving is not drawn either");
        assert_eq!(crate::trail::without_trail("⚙️ os_act(['app'])\n{\"app\": \"notes\"}\nOk."), "Ok.", "Hermes' arguments line goes with its call");

        let blocks = parse_content_blocks(&SharedString::from(whole));
        let tool = blocks.iter().find(|b| b.block_type == "tool").expect("the call is folded at the end");
        assert_eq!(tool.call.name, "memory_remember");
    }

    fn kinds(blocks: &ModelRc<ContentBlock>) -> Vec<(String, String)> {
        blocks.iter().map(|b| (b.block_type.to_string(), b.text.to_string())).collect()
    }

    /// A finished reply is its timeline, then its words: the calls its text told are the same
    /// ones the store has, so they are not drawn a second time in the middle of what it says.
    #[test]
    fn a_finished_reply_draws_its_timeline_first_and_its_words_with_no_step_among_them() {
        use crate::wire::lens_steps::{Step, StepState};
        use crate::wire::lens_timeline::Entry;
        let timeline = vec![
            Entry::Thinking { secs: 3, text: "tea, then".into() },
            Entry::Step { step: Step { text: "Saved it to memory".into(), state: StepState::Done, action: true }, detail: None },
        ];
        let text = "Saving that.\n⚙️ memory_remember {\"text\": \"tea, no sugar\"}\nDone, I\u{2019}ll remember.";
        let blocks = with_timeline(parse_content_blocks(&SharedString::from(text)), &timeline);
        assert_eq!(
            kinds(&blocks),
            [
                ("thinking".into(), "Thought for 3 s".into()),
                ("step".into(), "Saved it to memory".into()),
                ("text".into(), "Saving that.".into()),
                ("text".into(), "Done, I\u{2019}ll remember.".into()),
            ]
        );
    }

    /// The built-in keeps no turn in the store, so the Lens follows nothing for it: the calls its
    /// own text told are its timeline, lifted to the top and said in the Lens's words.
    #[test]
    fn a_reply_the_lens_did_not_follow_lifts_its_own_calls_to_the_top_in_plain_words() {
        let blocks = with_timeline(parse_content_blocks(&SharedString::from("On it.\n⚙️ os_apps\nDone.")), &[]);
        let kinds = kinds(&blocks);
        assert_eq!(kinds[0].0, "step");
        assert!(!kinds[0].1.contains("os_apps"), "never the call's name: {:?}", kinds[0]);
        assert_eq!(&kinds[1..], [("text".to_string(), "On it.".to_string()), ("text".into(), "Done.".into())]);
        assert_eq!(blocks.row_data(0).unwrap().call.name, "os_apps", "what it opens to is the call itself");

        let plain = parse_content_blocks(&SharedString::from("Hello."));
        assert_eq!(kinds_of_plain(&with_timeline(plain, &[])), ["text"], "talk with no work is just its words");
    }

    fn kinds_of_plain(blocks: &ModelRc<ContentBlock>) -> Vec<String> {
        blocks.iter().map(|b| b.block_type.to_string()).collect()
    }

    fn speaker(mind: &str) -> Speaker {
        Speaker { mind: mind.into(), model: String::new() }
    }

    fn asked(model: &VecModel<MessageData>, text: &str) {
        model.push(MessageData { role: "user".into(), content: text.into(), ..reply_bubble(&Speaker::default()) });
    }

    fn said(model: &VecModel<MessageData>, bubble: Bubble) -> String {
        model.row_data(bubble.row).map(|m| m.content.to_string()).unwrap_or_default()
    }

    #[test]
    fn restored_request_shows_the_prompt_then_streams_in_the_saved_minds_bubble() {
        let transcript = VecModel::<MessageData>::default();
        let bubble = append_bubbles(&transcript, Some("Is it ready?"), &speaker("Hermes Agent"));
        assert_eq!(transcript.row_count(), 2);
        assert_eq!(transcript.row_data(0).unwrap().content, "Is it ready?");
        assert_eq!(transcript.row_data(1).unwrap().mind, "Hermes Agent");
        let mut reply = Reply::new(bubble, None);
        assert_eq!(reply.take(&transcript, "READY".into()), Took::More);
        assert_eq!(reply.take(&transcript, "__DONE__".into()), Took::Done);
        reply.finish(&transcript);
        assert_eq!(said(&transcript, bubble), "READY");
        assert_eq!(transcript.row_count(), 2);
    }

    /// Two minds answering at once, their chunks interleaved: each bubble holds its own reply, and
    /// the newer one being the last row does not draw the older one's words into it.
    #[test]
    fn two_minds_answering_at_once_each_fill_only_their_own_bubble() {
        let transcript = VecModel::<MessageData>::default();
        asked(&transcript, "compare flights to Denver");
        let mut hermes = Reply::new(Bubble::open(&transcript, &speaker("Hermes Agent")), None);
        asked(&transcript, "what's on my calendar?");
        let mut mind = Reply::new(Bubble::open(&transcript, &speaker("Yantrik Mind")), None);

        assert_eq!(hermes.take(&transcript, "\u{23f3} Working \u{2014} 3 min".into()), Took::More);
        assert_eq!(mind.take(&transcript, "You have ".into()), Took::More);
        assert_eq!(hermes.take(&transcript, " \u{2014} iteration 1/500, clarify".into()), Took::More);
        assert_eq!(mind.take(&transcript, "a dentist at 10.".into()), Took::More);
        assert_eq!(mind.take(&transcript, "__DONE__".into()), Took::Done);
        assert_eq!(hermes.take(&transcript, "\n\nThe cheapest is Tuesday.".into()), Took::More);

        assert_eq!(said(&transcript, mind.bubble), "You have a dentist at 10.");
        assert_eq!(
            said(&transcript, hermes.bubble),
            "\u{23f3} Working \u{2014} 3 min \u{2014} iteration 1/500, clarify\n\nThe cheapest is Tuesday."
        );
        assert_eq!(transcript.row_data(mind.bubble.row).unwrap().mind, "Yantrik Mind");
    }

    /// VM 541: Hermes stuck mid-turn, the person switched to Yantrik Mind and started a new chat,
    /// and the Mind's reply opened in the row Hermes's pump was still writing to. The row is the
    /// same; the transcript is not, so Hermes's late words land nowhere and the Mind's bubble has
    /// only its own.
    #[test]
    fn an_answer_whose_conversation_was_emptied_never_writes_into_the_next_one() {
        let transcript = VecModel::<MessageData>::default();
        asked(&transcript, "book the flight");
        let mut hermes = Reply::new(Bubble::open(&transcript, &speaker("Hermes Agent")), None);
        assert_eq!(hermes.take(&transcript, "\u{23f3} Working \u{2014} 3 min".into()), Took::More);

        clear(&transcript);
        asked(&transcript, "what's on my calendar?");
        let mut mind = Reply::new(Bubble::open(&transcript, &speaker("Yantrik Mind")), None);
        assert_eq!(mind.bubble.row, hermes.bubble.row, "the new reply stands in the old one's row");

        assert_eq!(hermes.take(&transcript, " \u{2014} iteration 1/500, clarify".into()), Took::Gone);
        assert_eq!(mind.take(&transcript, "You have a dentist at 10.".into()), Took::More);
        assert_eq!(hermes.take(&transcript, "__REPLACE__".into()), Took::Gone);
        assert_eq!(hermes.take(&transcript, "Booked.".into()), Took::Gone);
        assert_eq!(hermes.take(&transcript, "__DONE__".into()), Took::Gone, "its end is not the new reply's end");

        assert_eq!(said(&transcript, mind.bubble), "You have a dentist at 10.");
        let bubble = transcript.row_data(mind.bubble.row).unwrap();
        assert!(bubble.is_streaming, "still the Mind's, still arriving");
        assert_eq!(bubble.mind, "Yantrik Mind");
        assert!(!hermes.bubble.here() && mind.bubble.here());
    }

    #[test]
    fn a_retry_clears_the_live_draft_before_the_first_new_word() {
        let transcript = VecModel::<MessageData>::default();
        let mut reply = Reply::new(Bubble::open(&transcript, &speaker("Pi")), None);
        reply.take(&transcript, "first 2422".into());
        reply.take(&transcript, "__REPLACE__".into());
        reply.take(&transcript, String::new());
        assert!(transcript.row_data(reply.bubble.row).unwrap().content.is_empty());
        reply.take(&transcript, "1 2".into());
        reply.take(&transcript, " 3".into());
        reply.finish(&transcript);
        assert_eq!(transcript.row_data(reply.bubble.row).unwrap().content.as_str(), "1 2 3");
    }

    /// Within one transcript a reply's run link and `__REPLACE__` still reach its own bubble.
    #[test]
    fn a_reply_keeps_its_run_link_and_replacements_in_its_own_bubble() {
        let transcript = VecModel::<MessageData>::default();
        let mut first = Reply::new(Bubble::open(&transcript, &speaker("Hermes Agent")), None);
        let second = Reply::new(Bubble::open(&transcript, &speaker("Yantrik Mind")), None);
        first.take(&transcript, "<tool_call>".into());
        first.take(&transcript, "__REPLACE__".into());
        first.take(&transcript, "Done.".into());
        first.take(&transcript, format!("{RUN_MARK}hermes:main#4"));
        let row = transcript.row_data(first.bubble.row).unwrap();
        assert_eq!((row.content.as_str(), row.run.as_str()), ("Done.", "hermes:main#4"));
        let other = transcript.row_data(second.bubble.row).unwrap();
        assert_eq!((other.content.as_str(), other.run.as_str()), ("", ""));
    }

    /// Starting an answer must not end one that is still arriving.
    ///
    /// The single slot did exactly that, and the cost was not a visual glitch: the pump's
    /// receiver died with it, the harness host saw its send fail and dropped the turn, and the
    /// mind's next twenty minutes of work had nowhere to go.
    #[test]
    fn a_new_answer_does_not_end_one_still_arriving() {
        let streams = Streams::new();
        let first = Rc::new(Cell::new(false));
        let second = Rc::new(Cell::new(false));
        streams.keep(first.clone(), Box::new(()));
        streams.keep(second.clone(), Box::new(()));
        assert_eq!(streams.active(), 2, "both answers are still arriving");

        first.set(true);
        let third = Rc::new(Cell::new(false));
        streams.keep(third, Box::new(()));
        assert_eq!(streams.active(), 2, "the finished one is gone; the live one is not");
        assert_eq!(streams.0.borrow().len(), 2, "a finished pump is dropped, not kept forever");
    }

    /// An answer that has ended costs nothing from then on. Its timer used to be dropped only by
    /// the next answer starting, so one question left the shell waking 58 times a second at rest.
    #[test]
    fn a_finished_answer_lets_go_of_its_timer_at_once() {
        struct Driver(Rc<Cell<bool>>);
        impl Drop for Driver {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let streams = Streams::new();
        let (ended, arriving) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        let (ended_dropped, arriving_dropped) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        streams.keep(ended.clone(), Box::new(Driver(ended_dropped.clone())));
        streams.keep(arriving.clone(), Box::new(Driver(arriving_dropped.clone())));

        streams.let_go();
        assert!(!ended_dropped.get() && !arriving_dropped.get(), "an answer still arriving keeps its timer");

        ended.set(true);
        streams.let_go();
        assert!(ended_dropped.get(), "the answer that ended has let go of its timer, with no new question asked");
        assert!(!arriving_dropped.get(), "the other answer is still being listened to");
        assert_eq!(streams.0.borrow().len(), 1);

        arriving.set(true);
        streams.let_go();
        assert!(arriving_dropped.get());
        assert!(streams.0.borrow().is_empty(), "at rest the shell holds no answer timer at all");
    }

    /// The pump's end, as the pump calls it: with two answers arriving, the first to end stops its
    /// own timer and nobody else's, and the panel goes on thinking until the last one ends.
    #[test]
    fn a_pump_that_ends_stops_its_own_timer_and_the_panel_thinks_until_the_last() {
        struct Driver(Rc<Cell<bool>>);
        impl Drop for Driver {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let streams = Streams::new();
        let (first, second) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        let (first_dropped, second_dropped) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        streams.keep(first.clone(), Box::new(Driver(first_dropped.clone())));
        streams.keep(second.clone(), Box::new(Driver(second_dropped.clone())));

        assert!(!first.get(), "not ended until its pump says so");
        assert!(!streams.finish(&first), "another answer is still arriving: the panel is not idle");
        assert!(first.get());
        assert!(first_dropped.get(), "the pump that ended has let go of its own timer");
        assert!(!second_dropped.get(), "and of nobody else's");

        assert!(streams.finish(&second), "the last answer has ended: now the panel is idle");
        assert!(second_dropped.get());
        assert!(streams.0.borrow().is_empty());
    }

    /// A harness whose channel is dropped mid-answer never says `__DONE__`. That is the end of the
    /// answer, not "nothing yet": the pump used to poll such a channel every 16 ms for ever.
    #[test]
    fn a_sender_that_is_gone_ends_the_answer() {
        let (tx, rx) = crossbeam_channel::unbounded::<String>();
        assert!(drain(&rx, |_| Took::More) == Took::More, "nothing has arrived, and the sender is still there");

        tx.send("2 plus 2".into()).unwrap();
        tx.send(" is 4.".into()).unwrap();
        let mut heard = String::new();
        assert!(drain(&rx, |t| { heard.push_str(&t); Took::More }) == Took::More, "words, and more may come");
        assert_eq!(heard, "2 plus 2 is 4.");

        tx.send(" Really.".into()).unwrap();
        drop(tx);
        let took = drain(&rx, |t| { heard.push_str(&t); Took::More });
        assert_eq!(heard, "2 plus 2 is 4. Really.", "what was sent before the sender went is still drawn");
        assert!(took == Took::Done, "and then the answer is over");
    }

    /// `__DONE__` ends the answer where it stands: nothing after it is taken in that tick.
    #[test]
    fn the_end_mark_stops_the_drain() {
        let (tx, rx) = crossbeam_channel::unbounded::<String>();
        for t in ["a", "__DONE__", "late"] {
            tx.send(t.into()).unwrap();
        }
        let mut seen = Vec::new();
        let took = drain(&rx, |t| {
            seen.push(t.clone());
            if t == "__DONE__" { Took::Done } else { Took::More }
        });
        assert!(took == Took::Done);
        assert_eq!(seen, ["a", "__DONE__"]);
    }

    /// A command of the person's done while a mind answers has a wait of its own. The answer that ends first ends the thinking.
    #[test]
    fn a_wait_of_the_shells_own_does_not_keep_the_panel_thinking() {
        let streams = Streams::new();
        let (answer, wait) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        streams.keep(answer.clone(), Box::new(()));
        streams.hold(wait.clone(), Box::new(()), false);
        assert_eq!(streams.active(), 1);
        assert!(streams.finish(&answer), "the last answer has ended, whatever the shell still waits for");
        assert_eq!(streams.0.borrow().len(), 1, "the wait goes on");
        streams.finish(&wait);
        assert!(streams.0.borrow().is_empty());
    }

    /// The spinner belongs to the panel: it stops when nothing is arriving, not when any one
    /// answer finishes.
    #[test]
    fn the_panel_is_still_thinking_while_anything_is_arriving() {
        let streams = Streams::new();
        let slow = Rc::new(Cell::new(false));
        let quick = Rc::new(Cell::new(false));
        streams.keep(slow.clone(), Box::new(()));
        streams.keep(quick.clone(), Box::new(()));
        quick.set(true);
        assert_eq!(streams.active(), 1);
        slow.set(true);
        assert_eq!(streams.active(), 0);
    }
}
