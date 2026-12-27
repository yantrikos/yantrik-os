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

use crate::{day_words, Answer, Step, World};

/// What the person sees small beside the line.
pub const NO_AI_USED: &str = "No AI used";

/// How long reading the machine may take before the sentence goes to the mind. Nothing has been
/// done by then: reading does not act.
pub const READING_BUDGET: Duration = Duration::from_millis(300);

/// Where the words came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The person typed them in the Lens's composer and pressed Enter.
    Typed,
    /// Speech that is not a sure, whole utterance from a press of the push-to-talk key: follow mode, barge-in,
    /// a wake word, a phone, sound played into the microphone, or a transcript the engine is unsure of.
    Spoken,
    /// Speech from a press of the push-to-talk key: one whole utterance the engine is sure of. The proof
    /// can be made only by [`crate::heard::judge`].
    Pressed(crate::heard::Sure),
    /// A suggestion card, the empty chat's starters, the launcher's ask, Retry, and anything else the
    /// desktop sent in the person's name.
    Tapped,
    /// A program on the socket, a mind, a schedule or a mail.
    Program,
    /// A message that waited in the queue while a mind worked and is being sent now.
    Queued,
}

/// Where a sentence came from, and what the person has switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub origin: Origin,
    /// Settings: "Plain commands without AI".
    pub switch_on: bool,
    /// Files handed over with it.
    pub attachments: bool,
    /// A window picked with it.
    pub picked_window: bool,
    /// A mind spoke last and asked something these words may answer (see [`mind_is_asking`]).
    pub mind_asked: bool,
}

/// Whether the crate is asked about this sentence at all. Private mode is not a reason: no mind is
/// asked. (What a mind is told afterwards is nothing: the line is shown, and told to nobody.)
pub fn may_ask(s: &Source, said: &str) -> bool {
    matches!(s.origin, Origin::Typed | Origin::Pressed(_))
        && s.switch_on
        && !s.attachments
        && !s.picked_window
        && !s.mind_asked
        // Pasted text of more than one line is a message, not a command.
        && !said.contains(['\n', '\r'])
}

/// The words the lane reads: what was typed, or the transcript of a sure press of the key made into the typed
/// shape. `None` for every other origin, and for a transcript that is not one sentence.
pub fn reads(origin: Origin, said: &str) -> Option<String> {
    match origin {
        Origin::Typed => Some(said.to_string()),
        Origin::Pressed(_) => crate::heard::clean(said),
        _ => None,
    }
}

/// The plan for a transcript: an added line says what was heard (the words may be misheard, and the person
/// reads them to see so), with its Undo; any other plan has one fixed meaning and says what it says.
pub fn spoken_plan(mut plan: Plan, transcript: &str) -> Plan {
    if plan.steps.iter().any(|s| (s.app, s.action) == ("notes", "append")) {
        plan.done = crate::heard::heard_line(transcript, &plan.done);
    }
    plan
}

/// Whether `said` may be the answer to a mind: the last message in the conversation is a mind's and one of its questions
/// **anywhere** in it (what follows the question may be an offer or a list of the choices) may be meant, or a question card is open.
///
/// Many answers end in "Want me to open it?" or "Anything else?". Taking each for a question that waits sent the next "volume 40"
/// to a model: 0.6 s became fourteen (27 December). So [`may_answer`] looks at the question and at the words.
pub fn mind_is_asking(last_is_a_minds: bool, last_text: &str, question_card_open: bool, said: &str) -> bool {
    question_card_open || (last_is_a_minds && may_answer(last_text, said))
}

/// How a question begins that is answered with yes or no.
const YES_OR_NO: &str = "want would shall should do does did is are were can could may will have has need anything something ready sound sounds \
    like care wanna got sure done ok okay right";
/// Words that may stand before it.
const FIRST: &str = "and also then but so well";
/// A question with one of these asks for a choice or for words, however it begins ("Can you tell me how it should be called?").
const ASKS_FOR_WORDS: &str = "or which what how when where who whom whose why name title heading call called word words";
/// Questions that close the subject begin so, and go on with nothing but [`FAREWELL`]: nothing said before them is meant. "Anything
/// else you want in it?" does not.
const CLOSES: [&str; 11] = [
    "anything else", "something else", "need anything else", "is there anything else", "do you need anything else", "what else can i", "what can i", "how can i",
    "how else can i", "how may i", "what may i",
];
const FAREWELL: &str = "help assist do for you need want would like me to with today now right i can d";
/// One thing under its names: a command that has a word of a group names the thing when the message has any word of it.
const SAME: [&str; 3] = [
    "volume sound sounds loud louder quiet quieter mute muted unmute noise tv speaker speakers music",
    "brightness bright brighter dim dims dimmed dimmer screen light lights lighter dark darker theme mode",
    "disturb dnd notification notifications quiet silence silent",
];
/// Words that say nothing about what is meant.
const SMALL: &str = "a an the my your me you i it its this that to of in on at for from with and please up down off is be do not can could would want \
    now all any percent s t ll d open show turn set put make go";

/// May `said` answer one of the questions in `text`? Yes, when in doubt. No only where every question is one of yes or no that asks
/// for no words and offers no choice, and `said` is more than a word and names nothing the message names: "Want me to open them?",
/// "volume 40". The whole message counts, because "Does that look right?" is about all that was said before it.
pub fn may_answer(text: &str, said: &str) -> bool {
    let words = |s: &str| -> Vec<String> { s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect() };
    let of = |list: &str, w: &str| list.split_whitespace().any(|l| l == w);
    let begins = |q: &[String]| q.iter().find(|w| !of(FIRST, w)).is_some_and(|w| of(YES_OR_NO, w));
    let said = words(said);
    let whole = words(text);
    let mut rest = text;
    while let Some(at) = rest.find(['?', '\u{ff1f}']) {
        let (head, after) = (&rest[..at], rest[at..].trim_start_matches(['?', '\u{ff1f}']));
        // The sentence the mark ends. A dash, a colon or a bracket can stand before it: "Notes is open - want me to show one?"
        let cut = |c: char| matches!(c, '.' | '!' | '\n' | ':' | ';' | '(' | '[' | '\u{2014}' | '\u{2013}' | '\u{2026}');
        let full = head.rsplit(cut).next().unwrap_or(head);
        // "The note is saved, want me to open it?"
        let sentence = full.rsplit(',').next().filter(|last| begins(&words(last))).unwrap_or(full);
        let question = words(sentence);
        let asked: Vec<&str> = question.iter().map(String::as_str).skip_while(|w| of(FIRST, w)).collect();
        // What follows the longest beginning of a goodbye, if it begins like one.
        let more = CLOSES.iter().map(|c| c.split(' ').collect::<Vec<_>>()).filter(|c| asked.starts_with(c)).map(|c| &asked[c.len()..]).min_by_key(|m| m.len());
        let closes = more.is_some_and(|m| m.iter().all(|w| of(FAREWELL, w)));
        // The whole sentence: "How loud, would you say?" asks how loud.
        let plain = closes || (more.is_none() && begins(&question) && !words(full).iter().any(|w| of(ASKS_FOR_WORDS, w)));
        // The choices can stand in a list after the question.
        let listed = after.lines().map(str::trim_start).find(|l| !l.is_empty() && !l.chars().all(|c| "*_)\"'".contains(c)));
        let listed = after.contains('\n') && listed.is_some_and(|l| l.starts_with(['-', '*', '\u{2022}']) || l.split(['.', ')']).next().is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())));
        let about = if closes { &question } else { &whole };
        let same = |w: &str| SAME.iter().any(|g| of(g, w) && about.iter().any(|m| of(g, m)));
        let named = said.iter().any(|w| !of(SMALL, w) && (about.contains(w) || same(w)));
        if !plain || listed || named || said.len() < 2 {
            return true;
        }
        rest = after;
    }
    false
}

/// One row of the conversation, as far as the question rule reads it.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    /// "assistant" is a mind's, "user" the person's, "desktop" the desktop's own.
    pub role: &'a str,
    pub content: &'a str,
    pub streaming: bool,
}

/// The question rule over the whole conversation: it looks back past every row that is not a mind's (the desktop's
/// own lines, the person's words, rows queued or withdrawn) to the mind's last message. That one asks if `said` may
/// answer it; or a question card is open. One still being written asks what it shows so far: nobody answers a question
/// they have not seen, and a mind can work for minutes without a word ("volume 29" waited 22 s for it, 27 December).
pub fn mind_is_asking_in(rows: &[Row<'_>], question_card_open: bool, said: &str) -> bool {
    let minds_last = rows.iter().rev().find(|r| r.role == "assistant");
    question_card_open || minds_last.is_some_and(|r| mind_is_asking(true, r.content, false, said))
}

/// What the shell keeps of the last volume line it put in a conversation: where it is, and what it says. A row number alone is
/// not a line: New chat empties the conversation and the next rows count from none again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLine {
    pub row: u64,
    pub text: String,
}

/// Whether the last row of the conversation is the volume line that was kept.
pub fn volume_line_is_last(kept: Option<&KeptLine>, rows: &[Row<'_>]) -> bool {
    let (Some(kept), Some(last)) = (kept, rows.last()) else { return false };
    // The row number says where; the role and the words say that it is the same line (New chat, "hi" and an answer land on the
    // same number), and one still being written is not a line of the desktop's.
    kept.row + 1 == rows.len() as u64 && last.role == "desktop" && !last.streaming && last.content == kept.text
}

/// The same words typed again while the first are still being done.
#[derive(Default)]
pub struct Running(Vec<String>);

impl Running {
    /// `false` when these words are already being done: pressing Enter again does not do it twice.
    pub fn begin(&mut self, said: &str) -> bool {
        let key = crate::words::key(said);
        if self.0.contains(&key) {
            return false;
        }
        self.0.push(key);
        true
    }
    pub fn end(&mut self, said: &str) {
        let key = crate::words::key(said);
        if let Some(i) = self.0.iter().position(|k| *k == key) {
            self.0.remove(i);
        }
    }
}

/// Whether the sentence has the shape of any command at all, found without reading the machine: the
/// shell asks this on the UI thread, so an ordinary message to a mind is not delayed by a hop.
/// `true` is only "worth reading the machine for".
pub fn could_be(said: &str, now: chrono::NaiveDateTime) -> bool {
    let Some(words) = crate::words::split(said) else { return false };
    // A question mark ends a question about the week (and a folder), and is looked past for those alone.
    let plain = crate::words::without_question(&words);
    crate::remind::shape(&words)
        || crate::jot::shape(&words, now)
        || crate::folder::shape(&words, now)
        || yantrik_trip::phrase_name(said).is_some()
        || crate::every_pattern().any(|p| !crate::pattern::fits(p, &words, now).is_empty() || plain.as_ref().is_some_and(|w| !crate::pattern::fits(p, w, now).is_empty()))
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
#[derive(Clone, PartialEq)]
pub enum Verdict {
    /// For the mind, exactly as if the lane did not exist.
    ToMind,
    /// A question, and nothing was done.
    Ask(String),
    /// A reading (a day of the calendar), and nothing was done.
    Say(String),
    /// Show this line first, with Add; nothing is written until the person presses it (#1971).
    Confirm(Offer),
    /// A trip, said (#1985): Resident opens at it, with the person's own words on its pipe and nothing sent to a mind. `line` is
    /// what the panel says ("Here is Bangalore."). Typed words and a sure held key only.
    Trip { said: String, line: String },
    /// Do this.
    Do(Plan),
}

/// A trip is said in the person's own words and called by a name of their calendar: `Debug` says that a trip was said, and neither.
impl std::fmt::Debug for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Verdict::ToMind => f.write_str("ToMind"),
            Verdict::Ask(q) => f.debug_tuple("Ask").field(q).finish(),
            Verdict::Say(t) => f.debug_tuple("Say").field(t).finish(),
            Verdict::Confirm(o) => f.debug_tuple("Confirm").field(o).finish(),
            Verdict::Trip { .. } => f.debug_struct("Trip").finish_non_exhaustive(),
            Verdict::Do(p) => f.debug_tuple("Do").field(p).finish(),
        }
    }
}

/// A line shown first and written on Add (#1971): what it shows, what it will do, and the plan Add does.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub shown: String,
    pub detail: String,
    pub plan: Plan,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub done: String,
    /// What puts back exactly what the steps changed, in order; empty when nothing changed or nothing can.
    pub undo: Vec<Step>,
}

impl Plan {
    /// Whether it may be done while a mind works or a card waits. Not when it opens or makes a note: that changes which note is
    /// open in Notes, and a mind's next `set_content`, `append` or `trash` goes to the open one, whichever it is by then; an Allow
    /// too would fall on another note than the one the person read. Then the words wait for the mind, as they always did.
    pub fn may_run_beside_a_mind(&self) -> bool {
        self.steps.iter().all(|s| s.app != "notes")
    }
}

/// Read the sentence against the machine within `budget`. Reading is done on a thread of its own:
/// if it is not back in time the answer is [`Verdict::ToMind`], and what it finds later is dropped.
pub fn read(said: &str, world: Arc<dyn World + Send + Sync>, budget: Duration) -> Verdict {
    read_with(said, world, budget, false, true, false)
}

/// [`read`], for words that came from `origin`: a line to confirm (#1971) is for what was **typed** only. Spoken
/// words, a tapped card, a program and the queue never get one: those sentences are the mind's, as they were.
pub fn read_for(origin: Origin, said: &str, world: Arc<dyn World + Send + Sync>, budget: Duration) -> Verdict {
    // A trip said is the person's own typed words or a sure held-key utterance: never a mind's, a program's, a card's or the queue's.
    let trip = matches!(origin, Origin::Typed | Origin::Pressed(_));
    read_with(said, world, budget, matches!(origin, Origin::Typed), matches!(origin, Origin::Typed), trip)
}

fn read_with(said: &str, world: Arc<dyn World + Send + Sync>, budget: Duration, may_confirm: bool, more: bool, trip: bool) -> Verdict {
    let (tx, rx) = mpsc::channel();
    let said = said.to_string();
    let spawned = std::thread::Builder::new().name("say-read".into()).spawn(move || {
        let verdict = match crate::answer_with(&said, world.as_ref(), more) {
            // Any other lane's sentence has been read first: a trip is only what nothing else claims.
            Answer::NotMine => match trip.then(|| crate::trip::read(&said, world.as_ref())).flatten() {
                Some(p) => Verdict::Trip { said: said.trim().to_string(), line: p.line },
                None => Verdict::ToMind,
            },
            // Shown first, for typed words only; nothing is done until the person presses Add.
            Answer::Confirm { .. } if !may_confirm => Verdict::ToMind,
            Answer::Confirm { shown, detail, steps, done, undo } => {
                if steps.iter().any(|s| route(s) == Road::None) {
                    Verdict::ToMind
                } else {
                    let undo = if undo.iter().any(|u| route(u) == Road::None) { Vec::new() } else { undo };
                    Verdict::Confirm(Offer { shown, detail, plan: Plan { steps, done, undo } })
                }
            }
            Answer::Ask(q) => Verdict::Ask(q),
            Answer::Tell(text) => Verdict::Say(text),
            Answer::Do { steps, done, undo } => {
                // One step with no road and nothing is started: the whole sentence is the mind's. An undo
                // with a step that has no road is no undo at all: a half of one would put back half.
                if steps.iter().any(|s| route(s) == Road::None) {
                    Verdict::ToMind
                } else {
                    let undo = if undo.iter().any(|u| route(u) == Road::None) { Vec::new() } else { undo };
                    Verdict::Do(Plan { steps, done, undo })
                }
            }
            Answer::Day(date) => match world.events() {
                Some(events) => day_words(date, world.now(), &events, crate::whole_state(&*world, date, date)).map_or(Verdict::ToMind, Verdict::Say),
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

/// Whether a step that went through is also saved: an append or a new note is "done" only when Notes answers `matches_disk: true`
/// (the file holds the text). Any other step has nothing to say about it.
pub fn saved(step: &Step, reply: &serde_json::Value) -> bool {
    // An append is "added", and a new note "made", only when the file holds it.
    if !matches!((step.app, step.action), ("notes", "append" | "new_note")) {
        return true;
    }
    let answer = reply.get("result").filter(|r| r.is_object()).unwrap_or(reply);
    answer["matches_disk"] == true
}

/// What a step left behind once it settled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settled {
    /// Anything to show after the line.
    pub shown: String,
    /// What the step answered that an undo is made from: the take-back Notes made for the line it added
    /// (see [`made_take_back`]).
    pub made: Option<serde_json::Value>,
}

/// The shell's way of doing one step as the person's own press does it. `Ok` only when the step has
/// settled.
pub trait Doer {
    fn step(&self, step: &Step) -> Result<Settled, String>;
}

/// The title of the note a plan makes, for the line's "Open": only a plan whose first step is `notes.new_note`.
pub fn made_note_title(plan: &Plan) -> Option<&str> {
    plan.steps.first().filter(|s| (s.app, s.action) == ("notes", "new_note")).and_then(|s| s.args["title"].as_str())
}

/// The press that takes back what a step did, from the app's own answer to it: only an `append` to a note has
/// one, and only the press `take_back_line` with the note's file name, the key Notes made and exactly the text
/// it added. Anything else the app says is not a take-back this lane presses.
pub fn made_take_back(step: &Step, reply: &serde_json::Value) -> Option<serde_json::Value> {
    if step.app == "calendar" {
        return crate::confirm::made_event(step, reply);
    }
    // `app.act` answers `{ accepted, settled, result: <the action's own answer> }`; the action's own answer
    // is read as it is when there is no `result`, as the shell's receipts read it.
    let answer = reply.get("result").filter(|r| r.get("take_back").is_some()).unwrap_or(reply);
    if step.app == "notes" && step.action == "new_note" {
        return made_note(answer);
    }
    if (step.app, step.action) != ("notes", "append") || answer["take_back"]["action"] != "take_back_line" {
        return None;
    }
    let args = answer["take_back"]["args"].as_object()?;
    let text = |k: &str| args.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty());
    let (id, key, added) = (text("id")?, text("key")?, text("added")?);
    // The key is hex, as Notes makes it: nothing else is ever sent back as one. The text is what this step added, after the break Notes put before it.
    let sent = step.args["text"].as_str()?;
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) && added.ends_with(sent))
        .then(|| serde_json::json!({ "id": id, "key": key, "added": added }))
}

/// What Notes answered `new_note` with that takes back exactly that note: its file name (a name, never a path) and the key
/// Notes made, which is hex and 64 long. Nothing else is ever sent back as one.
fn made_note(answer: &serde_json::Value) -> Option<serde_json::Value> {
    if answer["take_back"]["action"] != "take_back_note" {
        return None;
    }
    let args = answer["take_back"]["args"].as_object()?;
    let text = |k: &str| args.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty());
    let (id, key) = (text("id")?, text("key")?);
    let a_name = id.len() <= 200 && !id.contains(['/', '\\']) && !id.starts_with('.');
    (a_name && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then(|| serde_json::json!({ "id": id, "key": key }))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done { said: String, made: Option<serde_json::Value> },
    Stopped { done_steps: usize, of: usize, why: String },
}

/// Do the steps in order. The first failure stops the rest. `Done` only after every step settled.
pub fn run(plan: &Plan, doer: &dyn Doer) -> Outcome {
    let mut shown: Vec<String> = Vec::new();
    let mut made = None;
    for (i, step) in plan.steps.iter().enumerate() {
        match doer.step(step) {
            Ok(settled) => {
                if !settled.shown.is_empty() {
                    shown.push(settled.shown);
                }
                made = made.or(settled.made);
            }
            // What the person reads is the lane's own sentence for the failure; the detail is the doer's to log.
            Err(why) => return Outcome::Stopped { done_steps: i, of: plan.steps.len(), why: crate::failure::plain(step, &why) },
        }
    }
    let mut said = plan.done.clone();
    for more in shown {
        said.push('\n');
        said.push_str(&more);
    }
    Outcome::Done { said, made }
}

/// The words under the person's own, with what was done and, small, that no AI was used.
pub fn line(outcome: &Outcome) -> String {
    let body = match outcome {
        Outcome::Done { said, .. } => said.clone(),
        Outcome::Stopped { done_steps: 0, why, .. } => why.clone(),
        Outcome::Stopped { done_steps, of, why } => format!("{why} I did {done_steps} of {of} steps before it stopped."),
    };
    if body.contains('\n') {
        format!("{body}\n\n{NO_AI_USED}")
    } else {
        format!("{body} \u{00b7} {NO_AI_USED}")
    }
}

/// The undo the line carries: only for an act that went through whole, and only what puts back exactly
/// what the act changed. A step that is the app's own take-back (`MADE`) has what the app answered with;
/// if it answered with none, there is no undo at all.
pub fn undo_for(plan: &Plan, outcome: &Outcome) -> Vec<Step> {
    let Outcome::Done { made, .. } = outcome else { return Vec::new() };
    let mut steps = Vec::new();
    for undo in &plan.undo {
        let mut undo = undo.clone();
        if undo.args == serde_json::json!({ "from": crate::MADE }) {
            let Some(made) = made.clone() else { return Vec::new() };
            undo.args = made;
        }
        steps.push(undo);
    }
    steps
}

/// Which line may be undone: the last one, and once.
#[derive(Default)]
pub struct LastLine {
    id: Option<u64>,
    undo: Vec<Step>,
}

impl LastLine {
    /// A line was put in the conversation (any line: the lane's, a mind's, the person's).
    pub fn line_added(&mut self, id: u64, undo: Vec<Step>) {
        self.id = Some(id);
        self.undo = undo;
    }
    /// Whether anything has been put in the conversation after the line `id`: then its Undo is gone.
    pub fn is_last(&self, id: u64, rows: u64) -> bool {
        self.id == Some(id) && rows == id + 1
    }
    pub fn undo(&self, id: u64) -> Vec<Step> {
        if self.id == Some(id) { self.undo.clone() } else { Vec::new() }
    }
    /// The undo, for pressing it: it is used up.
    pub fn take(&mut self, id: u64) -> Vec<Step> {
        if self.id == Some(id) { std::mem::take(&mut self.undo) } else { Vec::new() }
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
    /// The app's own take-back of the line it added, pressed as the shell's own press is (never `app.act`,
    /// which refuses it to every caller). Only the undo of an added line has it.
    TakeBackLine,
    /// The app's own take-back of the note this lane made (#1989): Notes' `take_back_note`, with the note's file name and
    /// the key Notes made for exactly that note, pressed as the shell's own press is (never `app.act`). Only the undo of a
    /// note made has it.
    TakeBackNote,
    /// Files, opened at one of the person's own folders (#1989): the shell's own screen, as a press on the folder does it.
    FilesGo,
    /// The calendar's `add_event`, as the person's own press on Add does it (#1971): `app.act` to the calendar, as
    /// the shell. (That is `AppAct`; the Undo of it is this.)
    /// Delete the one event the line made, if it is still as it was made (`confirm::check_undo`), pressed as the
    /// shell's own press and never `app.act`.
    DeleteMadeEvent,
    /// Not a road: the step is refused, and a sentence that holds one is the mind's, whole.
    None,
}

/// The road for a step, or [`Road::None`]. The list is the whole of what the lane may do: an action
/// the crate gains later has no road until it is added here on purpose. Windows only ever put away, no file, no move
/// of an event (#1931).
pub fn route(step: &Step) -> Road {
    match (step.app, step.action) {
        ("shell", "open_app") => Road::Dock,
        ("shell", "set_do_not_disturb" | "set_dark_style") => Road::SettingsToggle,
        ("shell", "set_volume" | "set_mute" | "set_brightness" | "lock" | "show_desktop") => Road::Shell,
        ("notes", "open_note" | "append") => Road::AppAct,
        ("notes", "take_back_line") => Road::TakeBackLine,
        // A note made, and only taking back the one that was made (#1989). No other new note, no other trash.
        ("notes", "new_note") => Road::AppAct,
        ("notes", "take_back_note") => Road::TakeBackNote,
        // Files, at one of the person's own folders: the shell's screen, as a press on the folder does it.
        ("files", "go") => Road::FilesGo,
        // Only a new event, and only taking back the one that was made. No change to an event, no other delete.
        ("calendar", "add_event") => Road::AppAct,
        ("calendar", "delete_made_event") => Road::DeleteMadeEvent,
        _ => Road::None,
    }
}

#[cfg(test)]
use crate::{Event, NaiveDate, NaiveDateTime};

#[cfg(test)]
mod tests {
    include!("lane_tests.rs");
}
