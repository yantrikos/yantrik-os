//! The shell's side of "answered aloud" (#2111, 1a): the one speaker, what it asks before it says anything, and the
//! marks a turn has read. What is said and when is decided in `yantrik-aloud`; this file only gives it the voice, the
//! lock, Private mode and the setting, and tells it which turn began how.
//!
//! A turn is known to be spoken by `turn_source::source() == Spoken`, set by the voice key or the microphone in the chat
//! around the send (`voice.rs`, `send_spoken`), never from the words. What the chat has read comes from `taint_scope`, the
//! marks the shell wrote where the read happened: the chat counts, not the turn, so every answer of a chat that holds a
//! read that is not on the safe list (`yantrik_aloud::marks`) stays on the screen until New chat.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use yantrik_aloud::queue::Quiet;
use yantrik_aloud::{marks, Aloud, Gate, Origin, Turn};

use crate::turn_source::Source;

/// The setting under Voice, "Answer aloud when I ask aloud": kept with the other settings of the shell (`wire::settings`), on unless
/// the person turned it off. Settings that cannot be read count as off.
pub fn enabled() -> bool {
    crate::wire::settings::answer_aloud()
}

/// The switch in Settings, "Answer aloud when I ask aloud". Where the setting could not be saved, it is what it was.
pub fn set_enabled(on: bool) -> Result<(), String> {
    if !on {
        quiet(Quiet::Stop);
    }
    crate::wire::settings::set_answer_aloud(on)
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
pub fn quiet(why: Quiet) {
    if let Some(aloud) = ALOUD.get() {
        aloud.quiet(why);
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
    aloud.quiet(Quiet::Esc);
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
    quiet(Quiet::ChatClosed);
    crate::aloud_voice::voice().end_all(std::time::Duration::from_secs(1));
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

pub fn asking(words: &str) -> Asking {
    QUESTION.with(|q| *q.borrow_mut() = Some(words.to_string()));
    Asking
}

/// The id of the chat of the mind that answers and everything that chat has read, by name. Where no mind can be told, every chat's
/// reads count. An app entry of the safe list counts only for an app that this desktop ships.
fn chat(mind: Option<&str>) -> (String, Vec<String>) {
    let (id, reads) = match mind {
        Some(mind) => {
            let scope = crate::taint_scope::current(mind);
            (scope.id, scope.read)
        }
        None => (String::new(), crate::taint_scope::all_reads()),
    };
    (id, marks::ours_only(&reads, ships))
}

/// Whether an app of this name is one that this desktop ships. The shell knows its apps by `APP_NAMES`; the clock is no window but a
/// surface of the shell's own (`control.rs`, the `clock` of describe).
fn ships(app: &str) -> bool {
    app == "clock" || yantrik_ui_kit::app_names::APP_NAMES.iter().any(|(id, _)| *id == app)
}

/// The chat that was told, once, that it is private (`yantrik_aloud::PRIVATE_CHAT`).
static TOLD: Mutex<Option<String>> = Mutex::new(None);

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
    (origin == Origin::Spoken).then(|| {
        // Is there a sound output? Asked again at the start of every spoken answer.
        crate::aloud_voice::look_again();
        LISTENING.fetch_add(1, Ordering::SeqCst);
        // The mind that answers, from the start of the turn and for all of it (a new choice of mind is for the next turn).
        let mind = crate::wire::harness::host().map(|host| host.active_id());
        let mut listening = Listening { turn, mind, chat: String::new() };
        if listening.mind.as_deref().is_none_or(|m| m == crate::wire::harness::BUILTIN_ID) {
            // The built-in companion writes no marks, so nothing can judge what it did: its answers stay on the screen in 1a.
            listening.turn.built_in();
        }
        if let Some(question) = QUESTION.with(|q| q.borrow().clone()) {
            listening.turn.question(&question);
        }
        listening.marks();
        listening
    })
}

/// A spoken turn as the answer arrives.
pub struct Listening {
    turn: Turn,
    /// The mind that answers, as it was when the turn began (`None`: no mind can be told).
    mind: Option<String>,
    /// The chat it answers in, by the id of its taint scope.
    chat: String,
}

impl Drop for Listening {
    fn drop(&mut self) {
        LISTENING.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Listening {
    /// What the chat of that mind has read, all of it: asked again with every piece, so that a read made while the answer is coming counts.
    fn marks(&mut self) {
        let (id, reads) = chat(self.mind.as_deref());
        let told = TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(id.as_str());
        self.turn.announce_private(!told);
        self.turn.chat_reads(&reads, crate::taint_scope::READS_KEPT);
        self.chat = id;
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
            *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.chat.clone());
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
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_answer_aloud_note(note.into());
            }
        });
    });
}
