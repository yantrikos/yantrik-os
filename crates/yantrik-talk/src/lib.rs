//! Half-duplex conversation after a local press (#2112). No audio or text is
//! stored in the state. The caller supplies absolute, suspend-inclusive time.
//!
//! Serialize events and apply commands in order. The shell owns the physical
//! resources. It must check a permit again at the point of use, cancel pending
//! opens on Close, and route every late completion by its original Device.
//! Timers must run independently of audio callbacks. See the crate README.
#![forbid(unsafe_code)]

mod machine;
pub use machine::{reduce, State};

pub type Millis = u64;
/// Strictly increasing local press generation for the lifetime of the reducer.
/// Never restore one from chat history, a queue or the spoken flag.
pub type Session = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub seat: u64,
    pub user: u64,
    pub chat: u64,
    pub mind: u64,
    /// Changes on either an input or output route change.
    pub route: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Private,
    Bypass,
    Unknown,
}

/// The shell alone witnesses a deliberate microphone press or typed submission.
/// Missing provenance, including on a restored request, counts as heard.
/// Written from the loosest to the strictest: `inherit` keeps the later one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    Pressed,
    /// A program, a recipe or the desktop itself: no press, and no voice.
    Program,
    #[default]
    Heard,
    /// Asked from the person's phone: a mind may only read for it.
    Phone,
}

/// Classify by the verified operation at dispatch. An unknown operation cannot
/// be assumed to be a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Show,
    Answer,
    Send,
    Delete,
    Change,
    Unknown,
}

impl Origin {
    /// Combine the parent and the local mark at every helper or later step.
    #[must_use]
    pub fn inherit(self, local: Self) -> Self {
        self.max(local)
    }

    /// The word one process tells another.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pressed => "pressed",
            Self::Program => "program",
            Self::Heard => "heard",
            Self::Phone => "phone",
        }
    }

    /// `None` for a word this desktop does not know. The caller takes the default.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Pressed, Self::Program, Self::Heard, Self::Phone]
            .into_iter()
            .find(|o| o.as_str() == word)
    }

    /// An additional physical, single-use approval, even in Bypass. A false
    /// result never grants authority or replaces the ordinary mode checks.
    pub fn requires_press(self, effect: Effect) -> bool {
        self >= Self::Heard && !matches!(effect, Effect::Read | Effect::Show | Effect::Answer)
    }
}

/// A fresh snapshot on *every* event. A positive flag means the shell has
/// established the condition. Unknown values never count as affirmative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gates {
    pub scope: Scope,
    pub mode: Mode,
    pub enabled: bool,
    pub chat_in_front: bool,
    pub unlocked_and_no_lock_pending: bool,
    pub input_unmuted: bool,
    pub output_audible: bool,
    pub parakeet_ready: bool,
    pub recently_active: bool,
    pub no_card_or_prompt: bool,
    pub queue_empty: bool,
    pub no_control_request: bool,
}

impl Gates {
    fn allow(self, scope: Scope) -> bool {
        self.scope == scope
            && matches!(self.mode, Mode::Normal | Mode::Bypass)
            && self.enabled
            && self.chat_in_front
            && self.unlocked_and_no_lock_pending
            && self.input_unmuted
            && self.output_audible
            && self.parakeet_ready
            && self.recently_active
            && self.no_card_or_prompt
            && self.queue_empty
            && self.no_control_request
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    VoiceKey,
    ChatMic,
    /// Includes queued, replayed, remote, wake-word and synthetic input.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ears {
    Parakeet,
    Fallback,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Card,
    Queue,
    Control,
    Typing,
    OtherWindow,
    LockRequested,
    Locked,
    Muted,
    Private,
    Escape,
    Stop,
    Disabled,
    NewChat,
    OtherMind,
    ChatClosed,
    Sleep,
    RouteChanged,
    OtherUser,
    Bypass,
    RecogniserLost,
    ModeChanged,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Complete,
    Cancelled,
    Failed,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    /// Audible, nonempty, normal final drain. Never a sentence boundary.
    Drained,
    Empty,
    Cancelled,
    Failed,
    Skipped,
    PlayerExited,
    Muted,
}

/// The shell reserves a unique final-playback token when accepting the
/// turn. Sequence numbers increase within a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub sequence: u64,
    pub playback: u64,
}

/// Logical stream identity, never an OS handle that can be recycled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub session: Session,
    pub turn: Turn,
    pub attempt: u8,
}

/// One open request. Move it to the worker, do not copy it for retries.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Permit {
    pub device: Device,
    pub before: Millis,
}

pub struct Event<'a> {
    pub at: Millis,
    pub session: Session,
    pub gates: Gates,
    pub input: Input<'a>,
}

pub enum Input<'a> {
    Press(Source),
    /// None only for the first pressed turn. For a continuation echo the
    /// Device in GiveWords, never the source of an arbitrary spoken turn.
    Accepted {
        turn: Turn,
        after: Option<Device>,
        ears: Ears,
    },
    AnswerEnded(Turn, Answer),
    PlaybackEnded(Turn, Playback),
    ToneEnded(Turn, Playback),
    Opened(Device),
    /// Exclusive cumulative sample count from zero in this stream. The
    /// first frame can already contain speech at sample zero.
    Frame {
        device: Device,
        samples: u64,
        speech: bool,
    },
    SpeechBegan(Device),
    SpeechEnded(Device),
    Lost(Device),
    Words {
        device: Device,
        ears: Ears,
        clear_ms: Millis,
        text: &'a str,
    },
    /// Whole-utterance dismissal classified externally by yantrik-say.
    PersonClosed(Device),
    End(Reason),
    /// Echo the absolute deadline in Arm. The session is on Event.
    Timer(Millis),
    /// A fresh gates snapshot without an audio or turn transition.
    Check,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Waiting,
    Answering,
    Settling,
    Tone,
    Opening,
    Listening { until: Millis },
    Hearing,
    Decoding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Discard,
    /// Close first. Decode exactly [0, samples) with Parakeet, then
    /// return Words or PersonClosed for this stream.
    Decode {
        samples: u64,
    },
}

/// Apply immediately in this session. Show always includes a Stop action.
/// Arm replaces the previous absolute alarm. Hide disarms it.
#[derive(PartialEq, Eq)]
pub enum Command<'a> {
    Show(Sign),
    Hide,
    Arm(Millis),
    ToneUp(Turn),
    ToneDown,
    Open(Permit),
    Close(Device, Finish),
    Wipe(Device),
    /// Only an ordinary, unconfirmed spoken turn to this mind. No command,
    /// approval, prompt reply, attachment, or queued-send authority.
    GiveWords {
        origin: Origin,
        from: Device,
        text: &'a str,
    },
}
