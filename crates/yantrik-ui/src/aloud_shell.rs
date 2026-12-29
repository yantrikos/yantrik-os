//! The shell's side of "answered aloud" (#2111, 1a): the one speaker, what it asks before it says anything, and the
//! marks a turn has read. What is said and when is decided in `yantrik-aloud`; this file only gives it the voice, the
//! lock, Private mode and the setting, and tells it which turn began how.
//!
//! A turn is known to be spoken by `turn_source::source() == Spoken`, set by the voice key or the microphone in the chat
//! around the send (`voice.rs`, `send_spoken`), never from the words. What the chat has read comes from `taint_scope`, the
//! marks the shell wrote where the read happened: the chat counts, not the turn, so every answer of a chat that holds a
//! read that is not on the safe list (`yantrik_aloud::marks`) stays on the screen until New chat.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use yantrik_aloud::queue::Quiet;
use yantrik_aloud::{Aloud, Gate, Origin, Turn};

use crate::turn_source::Source;

/// The setting under Voice, "Answer aloud when I ask aloud": on unless this file exists beside the shell's data.
const OFF_FILE: &str = "aloud-off";

fn setting_path() -> std::path::PathBuf {
    crate::taint_scope::beside(OFF_FILE)
}

pub fn enabled() -> bool {
    !setting_path().exists()
}

/// The switch in Settings, "Answer aloud when I ask aloud".
pub fn set_enabled(on: bool) -> std::io::Result<()> {
    if !on {
        quiet(Quiet::Stop);
    }
    if on {
        match std::fs::remove_file(setting_path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        std::fs::write(setting_path(), b"")
    }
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
}

fn speaker() -> &'static Aloud {
    static ALOUD: OnceLock<Aloud> = OnceLock::new();
    ALOUD.get_or_init(|| Aloud::new(Arc::new(crate::aloud_voice::PiperVoice::default()), Arc::new(ShellGate)))
}

/// Quiet at once. Cheap, and safe to call from any thread and at any time (the speaker starts on the first call).
pub fn quiet(why: Quiet) {
    speaker().quiet(why);
}

/// Whether the desktop is speaking now: the speaker sign shows, and the microphone does not listen while it is.
pub fn speaking() -> bool {
    speaker().speaking()
}

/// Esc: quiet first. True when something was being said (Esc has done its work and the chat stays open); false when nothing
/// was, and Esc closes the chat as it always did.
pub fn escape() -> bool {
    if !speaker().speaking() {
        return false;
    }
    speaker().quiet(Quiet::Esc);
    true
}

/// A short line of a plain command ("Volume is at 40 percent."), said in the same queue as an answer, so that two voices
/// never overlap. Where the speaker cannot say it (setting off, no voice, no sound output) the line is said as it always was.
pub fn say_line(words: String) {
    if !speaker().line(&words) && why_silent().is_some() {
        crate::wire::onboarding::speak(words);
    }
}

/// The shell ends: so does the sound.
pub fn shutdown() {
    quiet(Quiet::ChatClosed);
}

/// The chat of the mind that answers: its id (a new chat is a new id) and everything it has read, by name. Where no mind can be
/// told, every chat's reads count.
fn chat() -> (String, Vec<String>) {
    match crate::wire::harness::host() {
        Some(host) => {
            let scope = crate::taint_scope::current(&host.active_id());
            (scope.id, scope.read)
        }
        None => (String::new(), crate::taint_scope::all_reads()),
    }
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
        LISTENING.fetch_add(1, Ordering::SeqCst);
        let mut listening = Listening { turn, chat: String::new() };
        listening.marks();
        listening
    })
}

/// A spoken turn as the answer arrives.
pub struct Listening {
    turn: Turn,
    /// The chat it answers in, by the id of its taint scope.
    chat: String,
}

impl Drop for Listening {
    fn drop(&mut self) {
        LISTENING.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Listening {
    /// What the chat has read, all of it: asked again with every piece, so that a read made while the answer is coming counts.
    fn marks(&mut self) {
        let (id, reads) = chat();
        let told = TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(id.as_str());
        self.turn.announce_private(!told);
        self.turn.chat_reads(&reads);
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

/// Show the speaker sign beside the answer while it is being read: watched while a spoken turn is answered and while the
/// speaker speaks, and not otherwise. On the UI thread.
pub fn watch(ui: &slint::Weak<crate::App>) {
    use slint::ComponentHandle;
    SIGN.with(|sign| {
        let ticker = sign
            .borrow_mut()
            .get_or_insert_with(|| {
                let ui = ui.clone();
                crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), std::time::Duration::from_millis(200), move || {
                    let on = speaker().speaking();
                    if let Some(ui) = ui.upgrade() {
                        ui.global::<crate::ReplyActions>().set_aloud_speaking(on);
                    }
                    on || LISTENING.load(Ordering::SeqCst) > 0
                })
            })
            .clone();
        ticker.wake();
    });
}

/// The note in the Settings row when it cannot speak: no voice, no sound output. Found off the UI thread (the voice is loaded to
/// know), and put in the row when it is known.
pub fn say_why_in_settings(ui: slint::Weak<crate::App>) {
    let _ = std::thread::Builder::new().name("yos-aloud-note".into()).spawn(move || {
        let note = crate::aloud_voice::unavailable().unwrap_or_default().to_string();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_answer_aloud_note(note.into());
            }
        });
    });
}
