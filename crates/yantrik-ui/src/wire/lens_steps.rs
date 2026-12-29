//! The steps a mind is taking, live in its Lens bubble while it answers: "✓ Checked what I
//! remember", then "Looking at your calendar… · 24 s".
//!
//! On VM 541 a calendar question sat 72 s behind an empty bubble, a note 288 s, a search 147 s,
//! while every step the mind took was already in the Agents store. The Lens showed none of it
//! until the whole answer landed, and a mind at work looked like a mind that had hung.
//!
//! This follows the Lens's open turn in the store: the calls it made (cards), the questions it
//! asked, its thinking, and the mind's own status lines, which the store keeps only as the latest
//! one, so the steps they named are remembered here in the order they were first seen. Words come
//! from `step_words` and nothing else. `lens_timeline` makes the reply's one timeline of them,
//! which is how a mind that writes no trail lines (the Mind) still says what it did.

use crate::agents::model::{Agent, ApprovalOutcome, CallState, Card, Item, Turn};
use crate::agents::progress;

use super::step_words::{self, Phrase};

/// From this long into a turn, the current line says how long it has been.
const SHOW_ELAPSED_SECS: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Running,
    Done,
    Failed,
    Waiting,
}

impl StepState {
    /// As `describe shell` and the Slint side spell it.
    pub fn word(self) -> &'static str {
        match self {
            StepState::Running => "running",
            StepState::Done => "done",
            StepState::Failed => "failed",
            StepState::Waiting => "waiting",
        }
    }
}

/// One step, as said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub state: StepState,
    /// Something done, not the mind thinking between steps; only these are folded.
    pub action: bool,
}

/// Something the turn did, in the order it was first seen.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// A call, by the harness's id for it; read back from the store each time, so it settles.
    Card(String),
    /// A step the mind's status line named.
    Status(Phrase),
    /// A question the mind asked the person, by its request id; read back too, so it folds.
    Question(String),
    /// The mind's thinking, all of it in one place: where it first showed.
    Thinking,
}

/// The one turn being followed, and what has been seen of it.
#[derive(Debug, Default)]
pub struct Tracker {
    turn: Option<(crate::agents::AgentId, u64)>,
    seen: Vec<Seen>,
    /// How much thinking there was at the last look, and when it last grew: "Thought for N s" is
    /// from the turn's start to then. The store keeps no time on thinking, so it is watched here.
    thinking_bytes: u64,
    thought_until: u64,
}

impl Tracker {
    /// Note what is new in `t` of `a` at `now`, in the order the turn has it. A different turn
    /// starts over.
    pub fn observe(&mut self, a: &Agent, t: &Turn, now: u64) {
        let key = (a.meta.id.clone(), t.n);
        if self.turn.as_ref() != Some(&key) {
            *self = Tracker { turn: Some(key), ..Tracker::default() };
        }
        let mut thinking = 0;
        for item in &t.items {
            let seen = match item {
                Item::Card(card) => Seen::Card(card.call.clone()),
                Item::Question(q) => Seen::Question(q.request.clone()),
                Item::Thinking(text) => {
                    thinking += text.total();
                    Seen::Thinking
                }
                _ => continue,
            };
            if !self.seen.contains(&seen) {
                self.seen.push(seen);
            }
        }
        if thinking > self.thinking_bytes {
            self.thinking_bytes = thinking;
            self.thought_until = now;
        }
        if t.open() {
            if let Some(phrase) = step_words::of_status(&a.status) {
                // A heartbeat repeats the line it last sent; only a new step is a step, even with a
                // question or a call seen since.
                let latest = self.seen.iter().rev().find(|s| matches!(s, Seen::Status(_)));
                if latest != Some(&Seen::Status(phrase.clone())) {
                    self.seen.push(Seen::Status(phrase));
                }
            }
        }
    }

    /// The turn being followed: its agent and number.
    pub fn turn(&self) -> Option<&(crate::agents::AgentId, u64)> {
        self.turn.as_ref()
    }

    /// Everything seen, oldest first.
    pub fn seen(&self) -> &[Seen] {
        &self.seen
    }

    /// How long the mind thought, in whole seconds from the start of `t`: at least one, so a
    /// thought that came and went inside one look is not "0 s".
    pub fn thought_for(&self, t: &Turn) -> u64 {
        self.thought_until.saturating_sub(t.started).max(1)
    }

    /// Follow `t` of `a` at `now`, and give every step it has taken, oldest first.
    pub fn follow(&mut self, a: &Agent, t: &Turn, now: u64) -> Vec<Step> {
        self.observe(a, t, now);
        self.steps(a, t).into_iter().map(|(_, step)| step).collect()
    }

    /// The steps among what was seen, each with where it is in `seen`.
    pub fn steps(&self, a: &Agent, t: &Turn) -> Vec<(usize, Step)> {
        let open = t.open();
        let running_card = t.cards().any(Card::running);
        // The newest step, not counting a question or thinking seen after it.
        let last = self.seen.iter().rposition(|s| matches!(s, Seen::Card(_) | Seen::Status(_))).unwrap_or(0);
        self.seen
            .iter()
            .enumerate()
            .filter_map(|(i, seen)| match seen {
                Seen::Card(id) => {
                    // As shown: a call holding words the person erased reads with the marker.
                    let card = t.cards().find(|c| c.call == *id)?;
                    let card = card.shown();
                    let phrase = step_words::of_call(&card.name, &card.target, &card.args, &card.preview);
                    let state = match card.state {
                        CallState::Running if open => StepState::Running,
                        CallState::Failed | CallState::Interrupted => StepState::Failed,
                        // A call told only by its trail line is running while it is the newest.
                        CallState::Untold if open && i == last => StepState::Running,
                        _ => StepState::Done,
                    };
                    Some((i, said(&phrase, state)))
                }
                Seen::Status(phrase) => {
                    let current = open && i == last && !running_card && !a.status.trim().is_empty();
                    Some((i, said(phrase, if current { StepState::Running } else { StepState::Done })))
                }
                Seen::Question(_) | Seen::Thinking => None,
            })
            .collect()
    }
}

fn said(phrase: &Phrase, state: StepState) -> Step {
    let text = match state {
        StepState::Running | StepState::Waiting => phrase.running(),
        StepState::Done => phrase.done(),
        StepState::Failed => phrase.failed(),
    };
    Step { text, state, action: phrase.is_action() }
}

/// What else the current line has to say: whether the person is waited on, whether it looks
/// stuck, how long the turn has run, and whether the answer has started arriving.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub waiting: Option<String>,
    pub stuck: Option<String>,
    pub elapsed_secs: u64,
    pub answering: bool,
    /// Why the turn is waiting on an account, in the shell's words (`wait_words`), while it is.
    pub pause: Option<String>,
}

impl Live {
    /// From the shell's own reading of the agent (`progress::of`) and the open turn.
    pub fn of(a: &Agent, t: &Turn, now: u64, answering: bool) -> Live {
        let pause = pause_of(a);
        let Some(p) = progress::of(a, now) else { return Live { answering, pause, ..Live::default() } };
        let waiting = p.waiting_on_you.then(|| waiting_line(t, p.question.is_some()));
        let stuck = p.stuck_kind.as_ref().map(|kind| match kind {
            progress::Stuck::Quiet { secs } => format!("Nothing heard from {} for {}", a.meta.mind, progress::span(*secs)),
            progress::Stuck::Repeating { call, times } => {
                format!("{}, {times} times in a row", step_words::of_call(call, "", &serde_json::Value::Null, "").failed())
            }
        });
        Live { waiting, stuck, elapsed_secs: p.elapsed_secs, answering, pause }
    }
}

/// The words for the wait `a`'s open turn is in at an account's minute, while it is in one: asked of
/// the gateway each time, so the seconds are what is left now.
fn pause_of(a: &Agent) -> Option<String> {
    let harness = crate::turn_now::harness_of(&a.meta.id.0)?;
    let shown = crate::gateway::waiting(&harness)?;
    // A tier of ours is named as the tier ("Groq"); any other account by the name it was given.
    let tier = crate::ai_accounts::account::free_tier_name(&shown.provider);
    let name = tier.map_or(shown.provider.as_str(), |t| t);
    Some(super::wait_words::line(name, tier.is_some(), shown.why, shown.left))
}

/// "Waiting for you to allow: Delete an event from your calendar". The approval card itself is
/// pinned above the conversation; this line points at it.
fn waiting_line(t: &Turn, question: bool) -> String {
    let pending = t.items.iter().rev().find_map(|i| match i {
        Item::Approval(a) if a.outcome == ApprovalOutcome::Pending => Some(a.what.as_str()),
        _ => None,
    });
    match pending {
        Some(what) => format!("Waiting for you to allow: {}", step_words::of_call("os_act", what, &serde_json::Value::Null, "").asked()),
        None if question => "Waiting for your answer to its question".to_string(),
        None => "Waiting for you".to_string(),
    }
}

/// The one live line under a reply's steps while it runs: what it waits on, that it looks stuck,
/// or what it is doing now, with how long the turn has run once that is worth saying.
pub fn current_line(steps: &[Step], live: &Live) -> Step {
    let running = steps.iter().rposition(|s| s.state == StepState::Running);
    if let Some(waiting) = &live.waiting {
        Step { text: waiting.clone(), state: StepState::Waiting, action: false }
    } else if let (Some(pause), None, false) = (&live.pause, running, live.answering) {
        // Where it would say "Thinking…": why, and for how long. Still running, not a wait for the
        // person, so Stop and the rest of the composer read the turn as they always do.
        Step { text: pause.clone(), state: StepState::Running, action: false }
    } else if let Some(stuck) = &live.stuck {
        Step { text: stuck.clone(), state: StepState::Running, action: false }
    } else {
        let text = match running {
            Some(i) => format!("{}\u{2026}", steps[i].text),
            None if live.answering => "Writing the answer\u{2026}".to_string(),
            None => "Thinking\u{2026}".to_string(),
        };
        let text = if live.elapsed_secs >= SHOW_ELAPSED_SECS {
            format!("{text} \u{00b7} {}", progress::span(live.elapsed_secs))
        } else {
            text
        };
        Step { text, state: StepState::Running, action: false }
    }
}

/// The actions of a turn that has ended, for the reply's fold: nothing is still running, and the
/// thinking between them is left out.
pub fn folded(steps: Vec<Step>) -> Vec<Step> {
    steps
        .into_iter()
        .filter(|s| s.action)
        .map(|s| match s.state {
            StepState::Running | StepState::Waiting => Step { state: StepState::Done, ..s },
            _ => s,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::model::{AgentMeta, Approval, Provenance, State, Turn};
    use crate::agents::AgentId;

    fn agent() -> Agent {
        Agent {
            meta: AgentMeta::new(AgentId::new("yantrik-mind", AgentId::MAIN), "Yantrik Mind"),
            state: State::Thinking,
            since: 0,
            status: String::new(),
            turns: vec![Turn {
                n: 3,
                prompt: "What's on my calendar tomorrow?".into(),
                started: 100,
                ended: None,
                ok: None,
                lost: false,
                origin: Default::default(),
                items: Vec::new(),
                events: true,
                trail_seq: 0,
            }],
            usage: Default::default(),
            refused: 0,
            refusals: Vec::new(),
            refusals_shown: None,
            erasures: Vec::new(),
            approvals_asked: 0,
            approvals_answered: 0,
            pending_approvals: Vec::new(),
            job_waits: false,
            retry: None,
            seq: 0,
            touched: 100,
            heard: None,
            next_turn: 4,
        }
    }

    fn follow(tracker: &mut Tracker, a: &Agent) -> Vec<Step> {
        tracker.follow(a, &a.turns[0], 120)
    }

    fn texts(steps: &[Step]) -> Vec<(&str, StepState)> {
        steps.iter().map(|s| (s.text.as_str(), s.state)).collect()
    }

    fn card(call: &str, name: &str, target: &str, state: CallState) -> Item {
        let mut c = Card::new(call, name, target, serde_json::json!({}), Provenance::Reported, 101);
        c.state = state;
        Item::Card(c)
    }

    #[test]
    fn a_status_only_turn_shows_its_steps_as_the_status_moves() {
        let mut a = agent();
        let mut tracker = Tracker::default();
        a.status = "Grounding from memory…".into();
        assert_eq!(texts(&follow(&mut tracker, &a)), [("Checking what I remember", StepState::Running)]);

        a.status = "Using web_search…".into();
        follow(&mut tracker, &a);
        a.status = "Using web_search… (30 s)".into();
        let steps = follow(&mut tracker, &a);
        assert_eq!(
            texts(&steps),
            [("Checked what I remember", StepState::Done), ("Searching the web", StepState::Running)],
            "a heartbeat repeating its line is not a new step"
        );

        let line = current_line(&steps, &Live { elapsed_secs: 24, ..Live::default() });
        assert_eq!((line.text.as_str(), line.state), ("Searching the web\u{2026} \u{00b7} 24 s", StepState::Running));
    }

    #[test]
    fn calls_settle_in_place_and_a_failed_one_says_what_could_not_be_done() {
        let mut a = agent();
        let mut tracker = Tracker::default();
        a.turns[0].items.push(card("c1", "os_describe", "calendar", CallState::Running));
        assert_eq!(texts(&follow(&mut tracker, &a)), [("Looking at your calendar", StepState::Running)]);

        if let Item::Card(c) = &mut a.turns[0].items[0] {
            c.state = CallState::Ok;
        }
        a.turns[0].items.push(card("c2", "web_fetch", "", CallState::Failed));
        a.turns[0].items.push(card("c3", "os_act", "calendar.add_event", CallState::Running));
        let steps = follow(&mut tracker, &a);
        assert_eq!(
            texts(&steps),
            [
                ("Looked at your calendar", StepState::Done),
                ("Couldn\u{2019}t open the web page", StepState::Failed),
                ("Adding an event to your calendar", StepState::Running),
            ]
        );
        let line = current_line(&steps, &Live { elapsed_secs: 5, ..Live::default() });
        assert_eq!(line.text, "Adding an event to your calendar\u{2026}", "under 10 s the current line has no time on it");
    }

    #[test]
    fn a_turn_waiting_for_an_accounts_minute_says_why_and_for_how_long_where_it_would_say_thinking() {
        let pause = Some("Groq's free account takes 8,000 tokens a minute. Going on in 12 s".to_string());
        let line = current_line(&[], &Live { pause: pause.clone(), elapsed_secs: 40, ..Live::default() });
        assert_eq!((line.text.as_str(), line.state), ("Groq's free account takes 8,000 tokens a minute. Going on in 12 s", StepState::Running));
        // Not a wait for the person: the turn is still the mind's, so Stop reads it as it always does.
        assert_ne!(line.state, StepState::Waiting);
        // The countdown: the next look has one second fewer, and at zero the gateway says nothing.
        let later = Some("Groq's free account takes 8,000 tokens a minute. Going on in 11 s".to_string());
        assert_eq!(current_line(&[], &Live { pause: later, ..Live::default() }).text, "Groq's free account takes 8,000 tokens a minute. Going on in 11 s");
        assert_eq!(current_line(&[], &Live { pause: None, ..Live::default() }).text, "Thinking\u{2026}");
        // Only where it would say "Thinking…": a step that runs, or words arriving, are said as before.
        let steps = [Step { text: "Looking at your calendar".into(), state: StepState::Running, action: true }];
        assert_eq!(current_line(&steps, &Live { pause: pause.clone(), ..Live::default() }).text, "Looking at your calendar\u{2026}");
        assert_eq!(current_line(&[], &Live { pause: pause.clone(), answering: true, ..Live::default() }).text, "Writing the answer\u{2026}");
        // The person's own approval comes first.
        let asked = Live { waiting: Some("Waiting for you".into()), pause, ..Live::default() };
        assert_eq!(current_line(&[], &asked).text, "Waiting for you");
    }

    #[test]
    fn the_wait_line_is_the_shells_words_and_a_status_the_describe_reads_as_it_reads_any() {
        let live = Live { pause: Some("Groq asked us to wait. Going on in 12 s".into()), ..Live::default() };
        let entry = crate::wire::lens_timeline::Entry::Status(current_line(&[], &live));
        assert_eq!((entry.kind(), entry.state(), entry.text().as_str()), ("status", "running", "Groq asked us to wait. Going on in 12 s"));
    }

    #[test]
    fn the_current_line_says_the_answer_is_being_written_or_that_it_is_thinking() {
        let steps: Vec<Step> = (0..5).map(|i| Step { text: format!("step {i}"), state: StepState::Done, action: true }).collect();
        assert_eq!(current_line(&steps, &Live { answering: true, ..Live::default() }).text, "Writing the answer\u{2026}");
        assert_eq!(current_line(&[], &Live::default()).text, "Thinking\u{2026}", "a turn just opened says so at once");
    }

    #[test]
    fn a_wait_on_the_person_points_at_the_approval() {
        let mut a = agent();
        a.turns[0].items.push(Item::Approval(Approval {
            request: "appr-7".into(),
            what: "calendar.delete_event".into(),
            outcome: ApprovalOutcome::Pending,
            record: String::new(),
            asked: 101,
            settled: None,
        }));
        a.pending_approvals.push("appr-7".into());
        let live = Live::of(&a, &a.turns[0], 130, false);
        assert_eq!(live.waiting.as_deref(), Some("Waiting for you to allow: Delete an event from your calendar"));
        assert_eq!(current_line(&[], &live).state, StepState::Waiting);
    }

    #[test]
    fn a_wait_on_a_web_search_or_a_page_says_what_is_asked_not_the_desktop() {
        for (what, said) in [("shell.web_search_question", "a web search"), ("shell.web_fetch_question", "reading a page")] {
            let mut a = agent();
            a.turns[0].items.push(Item::Approval(Approval {
                request: "appr-8".into(),
                what: what.into(),
                outcome: ApprovalOutcome::Pending,
                record: String::new(),
                asked: 101,
                settled: None,
            }));
            a.pending_approvals.push("appr-8".into());
            let live = Live::of(&a, &a.turns[0], 130, false);
            assert_eq!(live.waiting.as_deref(), Some(format!("Waiting for you to allow: {said}").as_str()));
        }
    }

    #[test]
    fn a_quiet_turn_says_it_looks_stuck_in_the_shells_words() {
        let mut a = agent();
        a.touched = 100;
        let live = Live::of(&a, &a.turns[0], 100 + progress::STUCK_QUIET_SECS + 30, false);
        assert_eq!(live.stuck.as_deref(), Some("Nothing heard from Yantrik Mind for 2 min"));
    }

    #[test]
    fn a_turn_that_ended_folds_its_actions_with_nothing_left_running() {
        let mut a = agent();
        let mut tracker = Tracker::default();
        a.status = "Thinking…".into();
        follow(&mut tracker, &a);
        a.status = "Using web_search…".into();
        follow(&mut tracker, &a);
        a.turns[0].items.push(card("c1", "os_describe", "calendar", CallState::Running));
        a.turns[0].ended = Some(140);
        let steps = follow(&mut tracker, &a);
        assert_eq!(steps[0].text, "Thought it through", "the live line above the current one reads as done");
        assert_eq!(
            texts(&folded(steps)),
            [("Searched the web", StepState::Done), ("Looked at your calendar", StepState::Done)],
            "the thinking between actions is not an action"
        );
    }

    #[test]
    fn a_new_turn_starts_over() {
        let mut a = agent();
        let mut tracker = Tracker::default();
        a.status = "Thinking…".into();
        follow(&mut tracker, &a);
        a.turns[0].n = 4;
        a.status = "Grounding from memory…".into();
        assert_eq!(texts(&follow(&mut tracker, &a)), [("Checking what I remember", StepState::Running)]);
    }
}
