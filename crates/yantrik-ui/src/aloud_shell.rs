//! The shell's side of "answered aloud" (#2111, 1a): the one speaker, what it asks before it says anything, and the
//! marks a turn has read. What is said and when is decided in `yantrik-aloud`; this file only gives it the voice, the
//! lock, Private mode and the setting, and tells it which turn began how.
//!
//! A turn is known to be spoken by `turn_source::source() == Spoken`, set by the voice key or the microphone in the chat
//! around the send (`voice.rs`, `send_spoken`), never from the words. What a turn read comes from `taint_scope`, the
//! marks the shell wrote where the read happened.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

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

// Settings, Voice ("Answer aloud when I ask aloud", "Try it") is not on the screen yet: these are what it will press.
#[allow(dead_code)]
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
#[allow(dead_code)]
pub fn why_silent() -> Option<&'static str> {
    if !enabled() {
        Some("Answering aloud is turned off.")
    } else {
        crate::aloud_voice::unavailable()
    }
}

struct ShellGate;
impl Gate for ShellGate {
    /// Nothing on a locked screen or in Private mode, nothing with the setting off or with no voice or sound output.
    fn may_speak(&self) -> bool {
        !crate::session_lock::is_locked() && !crate::private_mode::is_on() && why_silent().is_none()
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

/// Whether the desktop is speaking now: the microphone does not listen while it is.
#[allow(dead_code)]
pub fn speaking() -> bool {
    speaker().speaking()
}

/// "Try it": a sentence with the installed voice, whatever the turn. Refused on a locked screen and in Private mode.
#[allow(dead_code)]
pub fn try_it() -> bool {
    speaker().quiet(Quiet::NewMessage);
    speaker().instruction("This is how I sound.")
}

/// A turn begun now (a message was just sent, on this thread): the spoken ones are read aloud, and any new message ends what was said.
pub fn begin(source: Source) -> Option<Listening> {
    let origin = match source {
        Source::Spoken => Origin::Spoken,
        Source::Typed => Origin::Typed,
        Source::Program => Origin::Program,
    };
    let turn = speaker().begin_turn(origin);
    (origin == Origin::Spoken).then(|| Listening { turn, seen: reads().into_iter().collect() })
}

/// What every conversation has read of the person's private state, by name.
fn reads() -> Vec<String> {
    crate::taint_scope::all_reads()
}

/// A spoken turn as the answer arrives.
pub struct Listening {
    turn: Turn,
    /// The reads there were when the turn began: only what is read after that is this turn's.
    seen: HashSet<String>,
}

impl Listening {
    fn marks(&mut self) {
        for read in reads() {
            if self.seen.insert(read.clone()) {
                self.turn.note_read(&read);
            }
        }
    }

    pub fn push(&mut self, piece: &str) {
        self.marks();
        self.turn.push(piece);
    }

    pub fn finish(&mut self) {
        self.marks();
        self.turn.finish();
    }
}
