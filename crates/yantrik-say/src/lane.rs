//! The direct lane as the shell uses it (#1931): every decision that is not reading the screen or
//! pressing a button, as a function that can be tested without the shell.
//!
//! The shell (`crates/yantrik-ui`, `say_lane.rs` and `wire/chat.rs`) reads the machine for a
//! [`World`], does the [`Step`]s through a [`Doer`], and puts the line where the person's words are.
//! What it may ask, when it gives up, what it says and what it undoes is decided here.
//!
//! **Silence before a wrong act.** Anything not plainly this crate's goes to the mind untouched, and
//! once a step has started the sentence is never also sent to a mind.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use crate::{answer, day_words, Answer, Step, World};

/// What the person sees small beside the line.
pub const NO_AI_USED: &str = "No AI used";

/// How long reading the machine may take before the sentence goes to the mind. Nothing has been
/// done by then: reading does not act.
pub const READING_BUDGET: Duration = Duration::from_millis(300);

/// Where a sentence came from, and what the person has switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// The person typed it at the desktop: not a program on the socket, a queued message that was
    /// not typed, a mind, a schedule or a mail.
    pub typed: bool,
    /// Settings: "Plain commands without AI".
    pub switch_on: bool,
    /// Files handed over with it.
    pub attachments: bool,
    /// A window picked with it.
    pub picked_window: bool,
}

/// Whether the crate is asked about this sentence at all. Private mode is not a reason: no mind is
/// asked. (What a mind is told afterwards is [`told_to_minds`].)
pub fn may_ask(s: &Source) -> bool {
    s.typed && s.switch_on && !s.attachments && !s.picked_window
}

/// Whether the sentence has the shape of any command at all, found without reading the machine: the
/// shell asks this on the UI thread, so an ordinary message to a mind is not delayed by a hop.
/// `true` is only "worth reading the machine for".
pub fn could_be(said: &str, now: chrono::NaiveDateTime) -> bool {
    let Some(words) = crate::words::split(said) else { return false };
    crate::PHRASES.iter().any(|(_, patterns)| patterns.iter().any(|p| !crate::pattern::fits(p, &words, now).is_empty()))
}

/// What a person calls an app whose id is `notes` or `system-monitor`.
pub fn app_label(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Who holds a sentence while the machine is being read: the lane, once it starts to show or do
/// anything, or the mind, once the shell has given up waiting. Never both.
pub struct Claim(AtomicU8);

const OPEN: u8 = 0;
const LANE: u8 = 1;
const MIND: u8 = 2;

impl Claim {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU8::new(OPEN)))
    }
    /// The lane takes the sentence. `false` if the mind has it already: then nothing is done.
    pub fn act(&self) -> bool {
        matches!(self.0.compare_exchange(OPEN, LANE, Ordering::SeqCst, Ordering::SeqCst), Ok(_) | Err(LANE))
    }
    /// The mind takes the sentence. `false` if the lane has started: then it is not sent.
    pub fn mind(&self) -> bool {
        matches!(self.0.compare_exchange(OPEN, MIND, Ordering::SeqCst, Ordering::SeqCst), Ok(_) | Err(MIND))
    }
}

/// What the lane decided.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// For the mind, exactly as if the lane did not exist.
    ToMind,
    /// A question, and nothing was done.
    Ask(String),
    /// A reading (a day of the calendar), and nothing was done.
    Say(String),
    /// Do this.
    Do(Plan),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub done: String,
    pub undo: Option<Step>,
}

/// Read the sentence against the machine within `budget`. Reading is done on a thread of its own:
/// if it is not back in time the answer is [`Verdict::ToMind`], and what it finds later is dropped.
pub fn read(said: &str, world: Arc<dyn World + Send + Sync>, budget: Duration) -> Verdict {
    let (tx, rx) = mpsc::channel();
    let said = said.to_string();
    let spawned = std::thread::Builder::new().name("say-read".into()).spawn(move || {
        let verdict = match answer(&said, world.as_ref()) {
            Answer::NotMine => Verdict::ToMind,
            Answer::Ask(q) => Verdict::Ask(q),
            Answer::Do { steps, done, undo } => {
                // One step with no road and nothing is started: the whole sentence is the mind's.
                if steps.iter().any(|s| route(s) == Road::None) {
                    Verdict::ToMind
                } else {
                    let undo = undo.filter(|u| route(u) != Road::None);
                    Verdict::Do(Plan { steps, done, undo })
                }
            }
            Answer::Day(date) => match world.events() {
                Some(events) => Verdict::Say(day_words(date, world.now(), &events)),
                None => Verdict::ToMind,
            },
        };
        let _ = tx.send(verdict);
    });
    if spawned.is_err() {
        return Verdict::ToMind;
    }
    rx.recv_timeout(budget).unwrap_or(Verdict::ToMind)
}

/// The shell's way of doing one step as the person's own press does it. `Ok` only when the step has
/// settled; the text is anything to show after the line (the files a search found).
pub trait Doer {
    fn step(&self, step: &Step) -> Result<String, String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done { said: String },
    Stopped { done_steps: usize, of: usize, why: String },
}

/// Do the steps in order. The first failure stops the rest. `Done` only after every step settled.
pub fn run(plan: &Plan, doer: &dyn Doer) -> Outcome {
    let mut shown: Vec<String> = Vec::new();
    for (i, step) in plan.steps.iter().enumerate() {
        match doer.step(step) {
            Ok(more) if !more.is_empty() => shown.push(more),
            Ok(_) => {}
            Err(why) => return Outcome::Stopped { done_steps: i, of: plan.steps.len(), why },
        }
    }
    let mut said = plan.done.clone();
    for more in shown {
        said.push('\n');
        said.push_str(&more);
    }
    Outcome::Done { said }
}

/// The words under the person's own, with what was done and, small, that no AI was used.
pub fn line(outcome: &Outcome) -> String {
    let body = match outcome {
        Outcome::Done { said } => said.clone(),
        Outcome::Stopped { done_steps: 0, why, .. } => format!("Not done: {}.", why.trim().trim_end_matches('.')),
        Outcome::Stopped { done_steps, of, why } => {
            format!("Not done: {}. I did {done_steps} of {of} steps before it stopped.", why.trim().trim_end_matches('.'))
        }
    };
    if body.contains('\n') {
        format!("{body}\n\n{NO_AI_USED}")
    } else {
        format!("{body} \u{00b7} {NO_AI_USED}")
    }
}

/// The undo the line carries: only for an act that went through whole.
pub fn undo_for(plan: &Plan, outcome: &Outcome) -> Option<Step> {
    matches!(outcome, Outcome::Done { .. }).then(|| plan.undo.clone()).flatten()
}

/// Which line may be undone: the last one, and once.
#[derive(Default)]
pub struct LastLine {
    id: Option<u64>,
    undo: Option<Step>,
}

impl LastLine {
    /// A line was put in the conversation (any line: the lane's, a mind's, the person's).
    pub fn line_added(&mut self, id: u64, undo: Option<Step>) {
        self.id = Some(id);
        self.undo = undo;
    }
    pub fn undo(&self, id: u64) -> Option<Step> {
        if self.id == Some(id) { self.undo.clone() } else { None }
    }
    /// The undo, for pressing it: it is used up.
    pub fn take(&mut self, id: u64) -> Option<Step> {
        if self.id == Some(id) { self.undo.take() } else { None }
    }
}

/// How the shell does a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Road {
    /// The dock's own launch.
    Dock,
    /// The shell's own state, as its own control surface does it.
    Shell,
    /// Settings' own toggle (Do Not Disturb, dark): its own function, never `app.act` and so never
    /// a card or a grade.
    SettingsToggle,
    /// `app.act` to the app, as the shell.
    AppAct,
    /// Not a road: the step is refused, and a sentence that holds one is the mind's, whole. The move of
    /// an event and the two Files steps are here in this step.
    None,
}

/// The road for a step, or [`Road::None`]. The list is the whole of what this step may do: an
/// action the crate gains later has no road until it is added here on purpose.
pub fn route(step: &Step) -> Road {
    match (step.app, step.action) {
        ("shell", "open_app") => Road::Dock,
        ("shell", "set_do_not_disturb" | "set_dark_style") => Road::SettingsToggle,
        ("shell", "set_volume" | "set_mute" | "set_brightness" | "lock" | "close_window" | "focus_window" | "minimise_window" | "maximise_window") => Road::Shell,
        ("notes", "open_note" | "append" | "new_note") | ("calendar", "add_event") => Road::AppAct,
        _ => Road::None,
    }
}

#[cfg(test)]
use crate::{Event, NaiveDate, NaiveDateTime};

#[cfg(test)]
mod tests {
    include!("lane_tests.rs");
}
