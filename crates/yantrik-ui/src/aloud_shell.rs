//! The shell's side of "answered aloud" (#2111, 1a): the one speaker, what it asks before it says anything, and the
//! marks a turn has read. What is said and when is decided in `yantrik-aloud`; this file only gives it the voice, the
//! lock, Private mode and the setting, and tells it which turn began how.
//!
//! A turn is known to be spoken by `turn_source::source() == Spoken`, set by the voice key or the microphone in the chat
//! around the send (`voice.rs`, `send_spoken`), never from the words. What the chat has read comes from `taint_scope`, the
//! marks the shell wrote where the read happened: the chat counts, not the turn, so every answer of a chat that holds a
//! read of mail, the vault or a name nobody has named (`yantrik_aloud::marks`) stays on the screen until New chat; the ordinary reads keep
//! the answer of their own turn there and no more (#2179). A mind is read aloud only if it said
//! when it attached that it marks what it recalls (`Attach::marks_recall`).
//!
//! The desktop's own note in front of a spoken turn (it names promises and notes) is no part of this: if an answer uses it, it may be
//! spoken, as the person asked for it.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use yantrik_aloud::{Aloud, Gate, Origin, Turn};

use crate::turn_source::Source;

/// The setting under Voice, "Answer aloud when I ask aloud": kept with the other settings of the shell (`wire::settings`), on unless
/// the person turned it off. Settings that cannot be read count as off.
pub fn enabled() -> bool {
    crate::wire::settings::answer_aloud()
}

/// The switch in Settings, "Answer aloud when I ask aloud". Where the setting could not be saved, it is what it was.
pub fn set_enabled(on: bool) -> Result<(), String> {
    if !on {
        quiet();
    }
    crate::wire::settings::set_answer_aloud(on)
}

/// The person presses to speak (the key or the microphone): the natural voice is loaded now, beside the ears. Only where answering
/// aloud is on and nothing keeps it quiet; the keeper asks the rest (the files, the memory, the lock, Private mode).
pub fn prepare_voice() {
    if enabled() {
        crate::aloud_voice::prepare();
    }
}

/// "Try it" in Settings: one sentence, said in the same queue and by the voice that the row names. Where the speaker cannot say it (the
/// setting is off, no voice, no sound output, a lock, Private mode) nothing is said, and the note in the row says why.
pub fn try_it() {
    if why_silent().is_some() {
        return;
    }
    quiet(); // what is read stops first, and the sample is not queued behind it
    crate::aloud_voice::try_it();
    let _ = speaker().line("This is how I sound when I answer aloud.");
}

/// Why it is silent, in words for Settings, or `None` when it would speak.
pub fn why_silent() -> Option<&'static str> {
    if !enabled() {
        Some("Answering aloud is turned off.")
    } else {
        crate::aloud_voice::unavailable()
    }
}

struct ShellGate;
impl Gate for ShellGate {
    /// Nothing on a locked screen (a lock that is asked for and not yet up counts) or in Private mode, nothing with the setting
    /// off or with no voice or sound output.
    fn may_speak(&self) -> bool {
        !crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on() && why_silent().is_none()
    }

    /// While the microphone is open no answer begins to speak.
    fn hold(&self) -> bool {
        crate::voice::mic_open()
    }
}

static ALOUD: OnceLock<Aloud> = OnceLock::new();

fn speaker() -> &'static Aloud {
    ALOUD.get_or_init(|| Aloud::new(crate::aloud_voice::voice(), Arc::new(ShellGate)))
}

/// Quiet at once. Cheap, and safe to call from any thread and at any time (what is not there is not started to be quieted).
pub fn quiet() {
    if let Some(aloud) = ALOUD.get() {
        aloud.quiet();
    }
}

/// Whether the desktop is speaking now: the microphone does not listen while it is.
pub fn speaking() -> bool {
    ALOUD.get().is_some_and(Aloud::speaking)
}

/// Esc: quiet first. True when something was being said (Esc has done its work and the chat stays open); false when nothing
/// was, and Esc closes the chat as it always did.
pub fn escape() -> bool {
    let Some(aloud) = ALOUD.get().filter(|a| a.speaking()) else { return false };
    aloud.quiet();
    true
}

/// A short line of a plain command ("Volume is at 40 percent."), said in the same queue as an answer, so that two voices
/// never overlap. Where the speaker cannot say it (setting off, no voice, no sound output) the line is said as it always was.
pub fn say_line(words: String) {
    if !speaker().line(&words) && why_silent().is_some() {
        crate::wire::onboarding::speak(words);
    }
}

/// The shell ends: so does the sound, and the programs that make and play it are ended and waited for (off the thread that draws).
pub fn shutdown() {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    crate::voice::begin_shutdown();
    quiet();
    // Both voices and both workers together, within the one common deadline.
    crate::aloud_voice::voice().end_all(until.saturating_duration_since(std::time::Instant::now()));
    crate::voice::wait_until(until);
}

thread_local! {
    /// The words of the person that are being sent on this thread, for as long as `Asking` lives.
    static QUESTION: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The person's words are being sent: the turn that begins before this ends is the answer to them.
pub struct Asking;

impl Drop for Asking {
    fn drop(&mut self) {
        QUESTION.with(|q| q.borrow_mut().take());
    }
}

thread_local! {
    /// The turn begun on this thread is answered by the built-in companion, whichever mind is chosen (a word to a recipe).
    static COMPANION: Cell<bool> = const { Cell::new(false) };
}

/// The turn that begins before this ends is answered by the built-in companion: it stays on the screen, as the companion does in 1a.
pub struct ByCompanion;

impl Drop for ByCompanion {
    fn drop(&mut self) {
        COMPANION.with(|c| c.set(false));
    }
}

pub fn by_companion() -> ByCompanion {
    COMPANION.with(|c| c.set(true));
    ByCompanion
}

pub fn asking(words: &str) -> Asking {
    QUESTION.with(|q| *q.borrow_mut() = Some(words.to_string()));
    Asking
}

/// The id of the chat of the mind that answers and everything that chat has read, by name. An app entry of the safe list counts for any
/// app that calls itself so: the shell does not check whether an app is ours, and a "calendar" that is not ours counts as one.
fn chat(mind: &str) -> crate::taint_scope::Scope {
    crate::taint_scope::current(mind)
}

/// The chats that were told, once each, why they are on the screen (`yantrik_aloud::Why::notice`), however the person goes back and forth:
/// kept by their ids, 256 at most (past it the oldest is forgotten, and may be told once more).
#[derive(Debug, Default)]
struct Told(Vec<String>);

impl Told {
    const MOST: usize = 256;

    const fn new() -> Told {
        Told(Vec::new())
    }

    fn has(&self, chat: &str) -> bool {
        self.0.iter().any(|c| c == chat)
    }

    fn add(&mut self, chat: &str) {
        if !self.has(chat) {
            if self.0.len() >= Self::MOST {
                self.0.remove(0);
            }
            self.0.push(chat.to_string());
        }
    }
}

static TOLD: Mutex<Told> = Mutex::new(Told::new());

/// How many spoken turns are being answered now: the speaker sign is watched while there is one, or while it speaks.
static LISTENING: AtomicUsize = AtomicUsize::new(0);

/// A turn begun now (a message was just sent, on this thread): the spoken ones are read aloud, and any new message ends what was said.
pub fn begin(source: Source) -> Option<Listening> {
    let origin = match source {
        Source::Spoken => Origin::Spoken,
        Source::Typed => Origin::Typed,
        Source::Program => Origin::Program,
    };
    let turn = speaker().begin_turn(origin);
    clear_note();
    // The mind that answers, from the start of the turn and for all of it (a new choice of mind is for the next turn).
    let host = crate::wire::harness::host();
    let mind = host.as_ref().map(|host| host.active_id());
    // A mind that does not say it marks what it recalls answers in this chat, a typed turn too: the chat is noted, in its scope. Not for a
    // mind that is away for a moment (the start of the desktop, an update): the chat would be silent for good.
    if origin != Origin::Program {
        if let (Some(host), Some(mind)) = (host.as_ref(), mind.clone()) {
            if host.recalls_without_a_mark(&mind) {
                crate::taint_scope::note_unmarked(&mind);
            }
        }
    }
    // The turn is counted for the chat, whoever began it: a read is stamped with the turn it was made in (`voice_turns`, #2179).
    let number = mind.as_deref().map_or(0, crate::voice_turns::begin);
    (origin == Origin::Spoken).then(|| {
        if let Some(mind) = mind.as_deref() {
            crate::voice_turns::spoken(mind);
        }
        // Is there a sound output? Asked again at the start of every spoken answer.
        crate::aloud_voice::look_again();
        LISTENING.fetch_add(1, Ordering::SeqCst);
        // The mind is trusted to mark what it recalls by what it said when it attached (`Attach::marks_recall`), not by its name: the old
        // engine attaches as `mind` too, and says nothing. A mind that does not say so is treated as the built-in companion is: on the
        // screen, with no sentence about it. So is the companion's own word to a recipe (`by_companion`).
        let marks_recall = host.is_some_and(|host| mind.as_deref().is_some_and(|id| host.marks_recall(id)));
        let mut listening = Listening { turn, mind, number, chat: String::new(), marks_recall };
        if COMPANION.with(Cell::get) || !marks_recall {
            listening.turn.unmarked();
        }
        if let Some(question) = QUESTION.with(|q| q.borrow().clone()) {
            listening.turn.question(&question);
        }
        // The marks are read when the answer begins (its first piece), not now: a mind that still owes a new chat has not yet cleared them.
        listening
    })
}

/// The quiet line under an answer that was asked for aloud and not read, and whether a New chat press stands beside it.
fn set_note(line: &str, new_chat: bool) {
    let (line, weak) = (line.to_string(), NOTE_UI.lock().unwrap_or_else(|e| e.into_inner()).clone());
    let Some(weak) = weak else { return };
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        use slint::ComponentHandle;
        if let Some(ui) = weak.upgrade() {
            let actions = ui.global::<crate::ReplyActions>();
            actions.set_aloud_note(line.into());
            actions.set_aloud_note_new_chat(new_chat);
        }
    });
}

/// A new turn begins: the line of the one before goes.
fn clear_note() {
    set_note("", false);
}

/// The window the note is put in, kept when the speaker sign is first watched (on the UI thread).
static NOTE_UI: Mutex<Option<slint::Weak<crate::App>>> = Mutex::new(None);

/// A spoken turn as the answer arrives.
pub struct Listening {
    turn: Turn,
    /// The mind that answers, as it was when the turn began (`None`: no mind can be told).
    mind: Option<String>,
    /// The number of this turn in that chat (`voice_turns`).
    number: u64,
    /// The chat it answers in, by the id of its taint scope.
    chat: String,
    /// The mind said when it attached that it marks what it recalls.
    marks_recall: bool,
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(mind) = self.mind.as_deref() {
            crate::voice_turns::end(mind, self.number);
        }
        LISTENING.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Listening {
    /// What the chat of that mind has read, all of it: asked again with every piece, so that a read made while the answer is coming counts.
    fn marks(&mut self) {
        let Some(mind) = self.mind.as_deref().filter(|_| self.marks_recall) else { return };
        let scope = chat(mind);
        // A chat in which a mind that marks nothing answered stays on the screen, with no word about it, until New chat.
        if scope.unmarked {
            self.turn.unmarked();
            return;
        }
        let told = TOLD.lock().unwrap_or_else(|e| e.into_inner()).has(&scope.id);
        self.turn.announce_private(!told);
        // What the chat read, with the kind of each read and the turn it was made in: what this turn read keeps this answer on the screen, and
        // mail, passwords and what nobody has named keep every answer of the chat there (#2179).
        self.turn.chat_heard(&crate::voice_marks::records(&scope), self.number, scope.read.len() >= crate::taint_scope::READS_KEPT);
        self.chat = scope.id;
    }

    pub fn push(&mut self, piece: &str) {
        self.marks();
        self.turn.push(piece);
    }

    /// A mind took back what it had streamed, and wrote this instead.
    pub fn replace(&mut self, whole: &str) {
        self.marks();
        self.turn.replace(whole);
    }

    pub fn finish(&mut self) {
        self.marks();
        if self.turn.finish() {
            TOLD.lock().unwrap_or_else(|e| e.into_inner()).add(&self.chat);
        }
        // A question asked aloud and not read: one quiet line under the answer with the reason (not for a typed question: it has no listening).
        if let Some(note) = self.turn.screen_note() {
            set_note(&note.line, note.whole_chat);
        }
    }
}

thread_local! {
    static SIGN: std::cell::RefCell<Option<crate::at_rest::Ticker>> = const { std::cell::RefCell::new(None) };
}

/// Show the speaker sign beside the answer while that answer is being read: watched while a spoken turn is answered and while the
/// speaker speaks, and not otherwise. On the UI thread.
pub fn watch(ui: &slint::Weak<crate::App>) {
    use slint::ComponentHandle;
    NOTE_UI.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| ui.clone());
    SIGN.with(|sign| {
        let ticker = sign
            .borrow_mut()
            .get_or_insert_with(|| {
                let ui = ui.clone();
                crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), std::time::Duration::from_millis(200), move || {
                    // Beside the answer only while a sentence of the answer is read: not for a notice, not for a plain command's line.
                    let on = ALOUD.get().is_some_and(Aloud::speaking_answer);
                    if let Some(ui) = ui.upgrade() {
                        ui.global::<crate::ReplyActions>().set_aloud_speaking(on);
                    }
                    on || speaking() || LISTENING.load(Ordering::SeqCst) > 0
                })
            })
            .clone();
        ticker.wake();
    });
}

/// The note in the Settings row when it cannot speak: no voice, no sound output. Found off the UI thread (the voice is loaded to
/// know, the sound output is asked again), and put in the row when it is known.
pub fn say_why_in_settings(ui: slint::Weak<crate::App>) {
    let _ = std::thread::Builder::new().name("yos-aloud-note".into()).spawn(move || {
        crate::aloud_voice::look_now();
        let note = crate::aloud_voice::unavailable().unwrap_or_default().to_string();
        let name = crate::aloud_voice::voice_name().to_string();
        let voice_note = crate::aloud_voice::voice_note().to_string();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_answer_aloud_note(note.into());
                ui.set_aloud_voice_name(name.into());
                ui.set_aloud_voice_note(voice_note.into());
            }
        });
    });
}
