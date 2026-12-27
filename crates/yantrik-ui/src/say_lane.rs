//! The direct lane in the shell (#1931): a plain command typed in the Lens is done with no AI, by
//! `yantrik-say`, or it goes to the mind exactly as it always did.
//!
//! **Silence before a wrong act.** Every decision that can be a pure function is in the crate
//! (`yantrik_say::lane`: who may be asked, the 300 ms reading, the roads, the steps in order, the
//! words of the line, which line may be undone, who holds the sentence) and tested there. This file
//! reads the machine for the crate (`ShellWorld`), does the steps as the person's own press does
//! them (`ShellDoer`) and puts the line in the conversation. It decides nothing of its own.
//!
//! * Asked only for words the person typed in the composer (`turn_source::lane_origin() == Typed`: not
//!   speech, a tapped card, Retry, the queue or a program), one line, with the switch on, no files
//!   handed over, and not in answer to a mind that asked something.
//! * The person's words are in the conversation at once; the same words pressed again while they are
//!   being done are done once.
//! * A reminder or a calendar entry in one of a few exact sentences (#1971) is shown first, with Add: nothing is
//!   written until the person's own press on that line (its button, or Enter with the composer empty). The
//!   crate's `confirm::Pending` decides who may press, which line, and until when; this file only shows it,
//!   puts it away (a new message, a lock, Private mode starting or ending, five minutes) and does the steps on Add.
//! * It works in Private mode: no mind is asked. Nothing of a line is written anywhere but the Lens
//!   transcript (never `now_line`, the hand-over or memory), in either mode.
//! * Reading is off the UI thread and over `READING_BUDGET`, the sentence goes to the mind. The
//!   `Claim` makes it one or the other: once an act has started it is never also sent to a mind.
//! * Do Not Disturb and dark mode are the Settings toggles' own presses, never `app.act`, so no card
//!   is raised and no grade is touched. No window, no file and no move of an event is here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Days, Local, NaiveDate, NaiveDateTime};
use slint::{ComponentHandle, Model, VecModel};
use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
use yantrik_companion::calendar::pulled;
use yantrik_ipc_contracts::calendar::EventsParams;
use yantrik_say::{budget, heard};
use yantrik_say::confirm::{self, Pending, Press};
use yantrik_say::lane::{self, Claim, Doer, KeptLine, LastLine, Offer, Origin, Road, Running, Settled, Source, Verdict, READING_BUDGET};
use yantrik_say::{library, Event, Step, World};

use crate::{streaming, App, MessageData};

/// What a line's "Undo" carries as the message's `run`: a reserved value, never a run id (a mind's
/// stream cannot set it: `streaming`).
pub const UNDO_LINK: &str = "say:undo";

/// What the line of a note this lane made carries as the message's `run` (#1989): Open and Undo. Reserved like [`UNDO_LINK`]: a
/// mind's stream cannot set it.
pub const MADE_LINK: &str = "say:made";

/// What the one calm answer on a machine with no mind carries as the message's `run` (#1989): its one button, "Choose a mind".
/// Reserved like [`UNDO_LINK`]: a mind's stream cannot set it.
pub const MIND_LINK: &str = "say:mind";

/// What the line of a reminder or an entry shown first carries as the message's `run`: the two buttons on it
/// (#1971). Reserved like [`UNDO_LINK`]: a mind's stream cannot set it.
pub const CONFIRM_LINK: &str = "say:confirm";

/// What the line of an answer to a question carries as the message's `run` (#1987): one button, "Ask the Mind instead", by the
/// road of the reminder line's (`say:ask`). Reserved like [`UNDO_LINK`]: a mind's stream cannot set it.
pub const ASKED_LINK: &str = "say:asked";

/// How long after the reading budget the shell waits for the worker before it gives the sentence to
/// the mind itself. Only a worker that is stuck gets here: the reading gives up at the budget.
const GRACE: Duration = Duration::from_millis(400);

/// How long an app has to show its window once it is asked to open.
const WINDOW_WITHIN: Duration = Duration::from_secs(8);

/// Whether the words being sent now are the ones "Ask the Mind instead" sends, with no files (`lens_queue` marks a queued message by it).
pub fn sending_bare() -> bool {
    BARE.with(|b| b.get())
}

/// Where the config the shell started with is (`None`: it started with none). Told once at start, by `main`.
static CONFIG_AT: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();

pub fn config_is_at(path: Option<std::path::PathBuf>) {
    let _ = CONFIG_AT.set(path);
}

/// Whether the calendar pulls from Google now, asked when a sentence is read and not once at start: an account added since is an
/// account. This is the same question the calendar tools were registered with (`calendar.enabled` and an OAuth2 account in
/// `email.accounts`). Not knowing (no config named, a file that will not read) is as good as an account: the answer is then yes.
fn google_is_set_up() -> bool {
    let Some(Some(path)) = CONFIG_AT.get() else { return true };
    match yantrik_companion::CompanionConfig::from_yaml(path) {
        Ok(config) => config.calendar.enabled && yantrik_companion::calendar::sync::configured(&config.email.accounts),
        Err(_) => true,
    }
}

thread_local! {
    /// Set while "Ask the Mind instead" sends the person's words: they go with no files, and if they are queued they stay so.
    static BARE: Cell<bool> = Cell::new(false);
    /// Which line may be undone: by its row, on the UI thread, which owns the transcript.
    static LAST: RefCell<LastLine> = RefCell::new(LastLine::default());
    /// The words being done now: Enter again on them does nothing.
    static RUNNING: RefCell<Running> = RefCell::new(Running::default());
    /// The title of the note the last line made, for its Open (#1989): none once another line is shown.
    static MADE_NOTE: RefCell<Option<String>> = RefCell::new(None);
    /// The one reminder or entry that is shown and not yet added (#1971). Nothing is written until the person's
    /// own press on it.
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
    /// The words sent on by "Ask the Mind instead": they go to the mind once, and are not read as a command again.
    static SKIP: RefCell<Option<String>> = RefCell::new(None);
    /// The last volume line this lane put in the conversation, by its row and its words: "turn it up" is the volume only straight
    /// after it. A row number alone is not a line (New chat empties the conversation and the rows count again), so the words are
    /// kept with it and `lane::volume_line_is_last` asks for both.
    static KEPT: RefCell<Option<KeptLine>> = RefCell::new(None);
    /// How many times Private mode had been changed when the line was shown: any change since, on and off within two
    /// seconds too, puts the line away.
    static PRIVATE_WAS: Cell<u64> = Cell::new(0);
    /// Looks at the open line while there is one: a lock, Private mode, or five minutes put it away. Stopped when none is open.
    static WATCH: slint::Timer = slint::Timer::default();
}

/// What the worker tells the UI thread.
enum Msg {
    /// For the mind, as if the lane did not exist.
    ToMind,
    /// The line to show under the person's words, and what undoes it (in order; none when nothing can). `volume`: it is a
    /// volume line. `asked`: it answers a question, and these are the person's words, for "Ask the Mind instead".
    /// `opens`: the title of the note this line made (#1989), for the line's Open.
    Line { text: String, undo: Vec<Step>, volume: bool, asked: Option<String>, opens: Option<String> },
    /// A reminder or an entry, shown first with Add; nothing is written yet.
    Offer { offer: Offer, said: String },
}

/// What the lane reads of the conversation, taken on the UI thread before the words are put in it.
#[derive(Clone, Copy)]
struct Talk {
    /// The last line of the conversation is a volume line of this lane.
    volume_line: bool,
    /// A mind has spoken in this conversation.
    mind_spoke: bool,
    /// A mind is still at its answer.
    mind_works: bool,
}

fn conversation(ui_weak: &slint::Weak<App>) -> Talk {
    let Some(ui) = ui_weak.upgrade() else { return Talk { volume_line: false, mind_spoke: true, mind_works: true } };
    let messages = ui.get_messages();
    let rows: Vec<(String, String, bool)> = (0..messages.row_count()).filter_map(|i| messages.row_data(i)).map(|r| (r.role.to_string(), r.content.to_string(), r.is_streaming)).collect();
    let rows: Vec<lane::Row<'_>> = rows.iter().map(|(role, content, streaming)| lane::Row { role, content, streaming: *streaming }).collect();
    let volume_line = KEPT.with(|k| lane::volume_line_is_last(k.borrow().as_ref(), &rows));
    let mind_spoke = rows.iter().any(|r| r.role == "assistant");
    let mind_works = rows.iter().any(|r| r.role == "assistant" && r.streaming);
    Talk { volume_line, mind_spoke, mind_works }
}

/// A new conversation was begun (New chat): the volume line of the one before is not in it.
pub fn forget_volume_line() {
    KEPT.with(|k| *k.borrow_mut() = None);
}

/// Whether a mind's last message in the conversation asks something, looking back past the desktop's own
/// lines and the person's rows (`lane::mind_is_asking_in`), or a question card is open.
fn mind_is_asking(ui_weak: &slint::Weak<App>, question_card_open: bool, said: &str) -> bool {
    let rows: Vec<(String, String, bool)> = match ui_weak.upgrade() {
        Some(ui) => {
            let messages = ui.get_messages();
            (0..messages.row_count()).filter_map(|i| messages.row_data(i)).map(|r| (r.role.to_string(), r.content.to_string(), r.is_streaming)).collect()
        }
        None => Vec::new(),
    };
    let rows: Vec<lane::Row<'_>> = rows.iter().map(|(role, content, streaming)| lane::Row { role, content, streaming: *streaming }).collect();
    lane::mind_is_asking_in(&rows, question_card_open, said)
}

/// Take the sentence if it is this lane's. `false`: nothing was started, go on to the mind now.
/// `true`: the lane has it, the person's words are in the conversation, and `hand_over` is called on
/// the UI thread, once, with the row of those words, if it turns out to be the mind's after all.
/// `question_open`: a question card was showing when the words were sent.
pub fn take(
    ui_weak: &slint::Weak<App>,
    streams: &streaming::Streams,
    text: &str,
    origin: Origin,
    question_open: bool,
    hand_over: impl FnOnce(Option<usize>) + 'static,
) -> bool {
    // Words sent on by "Ask the Mind instead" go to the mind, once, as they were typed.
    if SKIP.with(|s| s.borrow_mut().take_if(|words| words.as_str() == text).is_some()) {
        return false;
    }
    // A new message puts away a line that was only shown.
    put_away(ui_weak);
    let source = Source {
        origin,
        switch_on: crate::wire::settings::plain_commands(),
        attachments: crate::picker::files_waiting(),
        // The Lens has no way to pick a window for a message in this tree; the crate asks all the same.
        picked_window: false,
        mind_asked: mind_is_asking(ui_weak, question_open, text),
    };
    if !lane::may_ask(&source, text) {
        return false;
    }
    // What the lane reads: the typed words as they are, or a sure press-to-talk transcript in the typed shape.
    // The person's own words stay as they were said, for the conversation.
    let Some(read_as) = lane::reads(origin, text) else { return false };
    if !lane::could_be(&read_as, Local::now().naive_local()) {
        return false;
    }
    // The same words while they are being done: done once. Nothing else is started for them.
    if !RUNNING.with(|r| r.borrow_mut().begin(text)) {
        return true;
    }
    let talk = conversation(ui_weak);
    let claim = Claim::new();
    let (tx, rx) = mpsc::channel::<Msg>();
    let (said, own, weak, held) = (read_as, text.to_string(), ui_weak.clone(), claim.clone());
    let spawned = std::thread::Builder::new().name("yos-say".into()).spawn(move || work(&said, &own, origin, weak, &held, &tx, talk));
    if spawned.is_err() {
        RUNNING.with(|r| r.borrow_mut().end(text));
        return false;
    }
    // The person's words show at once, before anything is read or done.
    let row = streaming::person_said(ui_weak, text);
    let hand_over: Rc<RefCell<Option<Box<dyn FnOnce(Option<usize>)>>>> = Rc::new(RefCell::new(Some(Box::new(hand_over))));
    let to_mind = {
        let (hand_over, claim) = (hand_over.clone(), claim.clone());
        move || {
            // The mind takes it only if the lane has not started to show or do anything.
            if claim.mind() {
                if let Some(f) = hand_over.borrow_mut().take() {
                    f(row);
                }
                true
            } else {
                false
            }
        }
    };
    let ended = {
        let words = text.to_string();
        move || RUNNING.with(|r| r.borrow_mut().end(&words))
    };
    let (ui, line_to_mind, line_ended) = (ui_weak.clone(), to_mind.clone(), ended.clone());
    let (tick_to_mind, gone_to_mind, gone_ui, tick_ended, gone_ended) = (to_mind.clone(), to_mind, ui_weak.clone(), ended.clone(), ended);
    streaming::wait_for(
        streams,
        rx,
        move |m| {
            match m {
                Msg::ToMind => {
                    line_to_mind();
                }
                Msg::Line { text, undo, volume, asked, opens } => show_line(&ui, &text, undo, volume, asked, opens),
                Msg::Offer { offer, said } => show_offer(&ui, offer, &said),
            }
            line_ended();
            true
        },
        move |waited| {
            let gave_up = waited > READING_BUDGET + GRACE && tick_to_mind();
            if gave_up {
                tick_ended();
            }
            gave_up
        },
        move || {
            // The worker ended without a word. If it had not started anything the mind has it;
            // if it had, say that it stopped.
            if !gone_to_mind() {
                show(&gone_ui, &lane::line(&lane::Outcome::Done { said: "The desktop stopped while doing that.".into(), made: None }), Vec::new());
            }
            gone_ended();
        },
    );
    true
}

/// The worker: read, decide, and (only after the lane holds the sentence) do.
///
/// `said` is what the lane reads; `own_words` is the person's own words, which a spoken line quotes back.
fn work(said: &str, own_words: &str, origin: Origin, ui: slint::Weak<App>, claim: &Claim, tx: &mpsc::Sender<Msg>, talk: Talk) {
    // Said aloud only because the person spoke, and only by `yantrik_say::heard::aloud`'s rules.
    let by_voice = matches!(origin, Origin::Pressed(_));
    match lane::read_for(origin, said, Arc::new(ShellWorld { talk }), READING_BUDGET) {
        Verdict::ToMind => {
            let _ = tx.send(Msg::ToMind);
        }
        // Under a mind that works, or a card that waits, no note is opened (`Plan::may_run_beside_a_mind`).
        Verdict::Do(plan) if !plan.may_run_beside_a_mind() && (talk.mind_works || crate::card_watch::hold_windows("open_note").is_err()) => {
            let _ = tx.send(Msg::ToMind);
        }
        Verdict::Ask(question) => {
            if claim.act() {
                let _ = tx.send(Msg::Line { text: question, undo: Vec::new(), volume: false, asked: None, opens: None });
            }
        }
        Verdict::Say(reading) => {
            if claim.act() {
                if by_voice {
                    aloud(&heard::Said::Day(&reading));
                }
                let text = lane::line(&lane::Outcome::Done { said: reading, made: None });
                // A reading answers a question: the person may want the mind's answer to it instead.
                let _ = tx.send(Msg::Line { text, undo: Vec::new(), volume: false, asked: a_mind_can_think().then(|| own_words.to_string()), opens: None });
            }
        }
        // A trip said (#1985): Resident goes to it, with the words on its pipe only (`resident_host::said_a_trip`); no mind is asked.
        Verdict::Trip { said, line } => if claim.act() { let _ = tx.send(Msg::Line { text: lane::line(&lane::Outcome::Done { said: crate::resident_host::said_a_trip(&said, line), made: None }), undo: Vec::new(), volume: false, asked: a_mind_can_think().then(|| own_words.to_string()), opens: None }); },
        // A reminder or an entry, for typed words only (the crate's `read_for`): shown first, nothing written.
        Verdict::Confirm(offer) => {
            if claim.act() {
                let _ = tx.send(Msg::Offer { offer, said: own_words.to_string() });
            }
        }
        Verdict::Do(plan) => {
            // The shell gave up waiting a moment ago: the mind has the sentence, nothing is done.
            if !claim.act() {
                return;
            }
            let plan = if by_voice { lane::spoken_plan(plan, own_words) } else { plan };
            let outcome = lane::run(&plan, &ShellDoer { ui });
            let undo = lane::undo_for(&plan, &outcome);
            if by_voice {
                let steps: Vec<(&str, &str)> = plan.steps.iter().map(|s| (s.app, s.action)).collect();
                match &outcome {
                    lane::Outcome::Done { .. } => aloud(&heard::Said::Plan { steps: &steps, done: &plan.done }),
                    lane::Outcome::Stopped { .. } => aloud(&heard::Said::Stopped),
                }
                if let Some(took) = crate::voice::since_speech_ended() {
                    tracing::info!(ms = took.as_millis() as u64, "spoken command: end of speech to the act");
                }
            }
            tracing::info!(steps = plan.steps.len(), done = matches!(outcome, lane::Outcome::Done { .. }), "plain command done with no AI");
            let volume = matches!(outcome, lane::Outcome::Done { .. }) && plan.steps.iter().any(|s| (s.app, s.action) == ("shell", "set_volume"));
            // A note this line made: its title, for Open (and only if it was made and there is a take-back for it).
            let opens = (matches!(outcome, lane::Outcome::Done { .. }) && !undo.is_empty()).then(|| lane::made_note_title(&plan).map(str::to_string)).flatten();
            let _ = tx.send(Msg::Line { text: lane::line(&outcome), undo, volume, asked: None, opens });
        }
    }
}

/// Whether there is a mind to ask. "Ask the Mind instead" is not offered where there is none.
fn a_mind_can_think() -> bool {
    crate::wire::ai_status::mind_now() != yantrik_say::no_mind::Mind::NoneSetUp
}

/// The short line, said aloud (#1945). What may be said is decided in `yantrik_say::heard::aloud`.
///
/// The shell has no signal that the screen is shared, so it is never known that nothing is: the screen counts as
/// shared until one exists, and a note is never read out and the calendar only as "It is on your screen."
fn aloud(said: &heard::Said<'_>) {
    let screen = heard::Screen { locked: crate::session_lock::is_locked(), shared_or_recorded: true };
    if crate::private_mode::is_on() {
        return;
    }
    if let Some(words) = heard::aloud(said, screen) {
        crate::wire::onboarding::speak(words);
    }
}

/// Put the line under the person's words, with "Undo" on it when there is one.
fn show(ui_weak: &slint::Weak<App>, text: &str, undo: Vec<Step>) {
    show_line(ui_weak, text, undo, false, None, None);
}

/// [`show`], for a volume line (the row is kept, for "turn it up") or the answer to a question: that one is open for "Ask the
/// Mind instead" by the road a reminder line has, and has nothing to Add.
fn show_line(ui_weak: &slint::Weak<App>, text: &str, undo: Vec<Step>, volume: bool, asked: Option<String>, opens: Option<String>) {
    let link = if opens.is_some() { MADE_LINK } else if !undo.is_empty() { UNDO_LINK } else if asked.is_some() { ASKED_LINK } else { "" };
    MADE_NOTE.with(|m| *m.borrow_mut() = opens);
    strip_stale_undo(ui_weak);
    strip_confirm(ui_weak);
    streaming::offer(ui_weak, None, text, link);
    let Some(ui) = ui_weak.upgrade() else { return };
    let row = ui.get_messages().row_count().saturating_sub(1) as u64;
    KEPT.with(|k| *k.borrow_mut() = volume.then(|| KeptLine { row, text: text.to_string() }));
    LAST.with(|l| l.borrow_mut().line_added(row, undo));
    if let Some(said) = asked {
        // No step: Add is not for it (`Pending::add` refuses), and the one button asks the mind.
        let offer = Offer { shown: text.to_string(), detail: String::new(), plan: lane::Plan { steps: Vec::new(), done: String::new(), undo: Vec::new() } };
        open_line(ui_weak, row, &said, offer);
    }
}

/// The buttons of an open line (a reminder's, or an answer's) come off it.
fn strip_confirm(ui_weak: &slint::Weak<App>) {
    strip_link(ui_weak, CONFIRM_LINK);
    strip_link(ui_weak, ASKED_LINK);
}

/// An "Undo" is for the last line only: the one before it loses its button.
fn strip_stale_undo(ui_weak: &slint::Weak<App>) {
    strip_link(ui_weak, UNDO_LINK);
    strip_link(ui_weak, MADE_LINK);
}

/// The buttons of a line that was shown and is not open any more come off it.
fn strip_link(ui_weak: &slint::Weak<App>, link: &str) {
    let Some(ui) = ui_weak.upgrade() else { return };
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<MessageData>>() else { return };
    for i in 0..model.row_count() {
        if let Some(mut row) = model.row_data(i) {
            if row.run == link {
                row.run = "".into();
                model.set_row_data(i, row);
            }
        }
    }
}

/// A reminder or an entry, shown first (#1971): the line with Add and "Ask the Mind instead". Nothing is written
/// here or before the person's own press; the crate's `Pending` decides who may press and until when.
fn show_offer(ui_weak: &slint::Weak<App>, offer: Offer, said: &str) {
    strip_stale_undo(ui_weak);
    strip_confirm(ui_weak);
    streaming::offer(ui_weak, None, &offer.shown, CONFIRM_LINK);
    let Some(ui) = ui_weak.upgrade() else { return };
    let row = ui.get_messages().row_count().saturating_sub(1) as u64;
    // A line that was only shown has nothing to undo.
    LAST.with(|l| l.borrow_mut().line_added(row, Vec::new()));
    forget_volume_line();
    open_line(ui_weak, row, said, offer);
}

/// A line is open at `row`: the crate's `Pending` decides who may press and until when, and the watch puts it away.
fn open_line(ui_weak: &slint::Weak<App>, row: u64, said: &str, offer: Offer) {
    PENDING.with(|p| p.borrow_mut().open(row, said, offer, Instant::now()));
    PRIVATE_WAS.with(|w| w.set(crate::private_mode::changes()));
    let weak = ui_weak.clone();
    WATCH.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
        watch(&weak);
    }));
}

/// Put the open line away when the screen is locked, Private mode started or ended since it was shown, or five
/// minutes have passed. Returns whether a line is still open.
fn watch(ui_weak: &slint::Weak<App>) -> bool {
    let private = crate::private_mode::changes();
    let changed = PRIVATE_WAS.with(|w| w.replace(private) != private);
    let gone = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        if crate::session_lock::lock_asked_or_up() || changed {
            p.close();
            true
        } else {
            p.expire(Instant::now())
        }
    });
    if gone {
        strip_confirm(ui_weak);
    }
    let open = PENDING.with(|p| p.borrow().is_open());
    if !open {
        WATCH.with(|t| t.stop());
    }
    open
}

/// A new message was sent, or a new chat begun: a line that was only shown is put away, and nothing was written.
pub fn put_away(ui_weak: &slint::Weak<App>) {
    if PENDING.with(|p| p.borrow().is_open()) {
        PENDING.with(|p| p.borrow_mut().close());
        strip_confirm(ui_weak);
    }
}

/// Add: the person's own press on the line (its button, or Enter with the composer empty). Only these two
/// callbacks come here; a program, a mind or a tapped card has no way to them, and `Pending` refuses anything
/// that is not `Button` or `Enter`.
fn add(ui_weak: &slint::Weak<App>, press: Press) {
    let Some(ui) = ui_weak.upgrade() else { return };
    // A lock or a change of Private mode since the line was shown has put it away.
    if !watch(ui_weak) {
        return;
    }
    let rows = ui.get_messages().row_count() as u64;
    let got = PENDING.with(|p| p.borrow_mut().add(press, rows, Instant::now()));
    // An Enter that is not a meant one (held, doubled, or too soon) leaves the line as it was, with its buttons.
    if !matches!(got, Err(confirm::Refused::EnterTooSoon | confirm::Refused::NothingToAdd)) {
        strip_confirm(ui_weak);
    }
    let Ok(offer) = got else { return };
    let weak = ui_weak.clone();
    let _ = std::thread::Builder::new().name("yos-say-add".into()).spawn(move || {
        let plan = offer.plan;
        let outcome = lane::run(&plan, &ShellDoer { ui: weak.clone() });
        let undo = lane::undo_for(&plan, &outcome);
        tracing::info!(steps = plan.steps.len(), done = matches!(outcome, lane::Outcome::Done { .. }), "entry added on Add, with no AI");
        let text = lane::line(&outcome);
        let _ = weak.upgrade_in_event_loop(move |ui| show(&ui.as_weak(), &text, undo));
    });
}

/// "Ask the Mind instead": nothing was written, and the person's words go to the mind as they were typed.
fn ask_the_mind(ui_weak: &slint::Weak<App>) {
    let Some(ui) = ui_weak.upgrade() else { return };
    if !watch(ui_weak) {
        return;
    }
    let rows = ui.get_messages().row_count() as u64;
    let got = PENDING.with(|p| p.borrow_mut().ask_the_mind(Press::Button, rows, Instant::now()));
    strip_confirm(ui_weak);
    let Ok(said) = got else { return };
    // The words go as they were said and nothing else with them: a file picked since the answer was shown is set aside for the
    // send, and so for the send of the words if they are queued behind a busy mind (`sending_bare`). Then the files are back, and
    // the chips are drawn again from them (the send redraws them from the empty list).
    let aside = crate::picker::set_files_aside();
    BARE.with(|b| b.set(true));
    SKIP.with(|s| *s.borrow_mut() = Some(said.clone()));
    crate::turn_source::from_the_composer(|| ui.invoke_send_message(said.as_str().into()));
    SKIP.with(|s| *s.borrow_mut() = None);
    BARE.with(|b| b.set(false));
    drop(aside);
    crate::picker::files_sent(ui_weak);
}

/// The "Undo" press on a line, and the presses on a line shown first.
pub fn wire(ui: &App) {
    let weak = ui.as_weak();
    ui.on_say_add(move || add(&weak, Press::Button));
    let weak = ui.as_weak();
    ui.on_say_add_enter(move || add(&weak, Press::Enter { composer_empty: true }));
    // Enter let go: only then, and 800 ms after the line, may the next Enter add (`Pending::enter_released`).
    ui.on_say_enter_released(move || PENDING.with(|p| p.borrow_mut().enter_released(Instant::now())));
    let weak = ui.as_weak();
    ui.on_say_ask_mind(move || ask_the_mind(&weak));
    // Open, on the line of a note made: the note's own window, as `open the note` does it. Nothing else is opened from here.
    let weak = ui.as_weak();
    ui.on_say_open(move || {
        let Some(title) = MADE_NOTE.with(|m| m.borrow().clone()) else { return };
        let ui_weak = weak.clone();
        let _ = std::thread::Builder::new().name("yos-say-open".into()).spawn(move || {
            let doer = ShellDoer { ui: ui_weak.clone() };
            let steps = [
                Step { app: "notes", action: "open_note", args: serde_json::json!({ "title": title }) },
                Step { app: "shell", action: "open_app", args: serde_json::json!({ "name": "notes" }) },
            ];
            if let Some(why) = steps.iter().find_map(|step| doer.step(step).err()) {
                tracing::warn!(why = %why, "open the note made by the lane");
            }
        });
    });
    // The calm answer's one button (#1989): the first run's chooser, where "Who should do the thinking?" is.
    let weak = ui.as_weak();
    ui.on_say_choose_mind(move || {
        if let Some(ui) = weak.upgrade() {
            crate::wire::onboarding::open_chooser(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_say_undo(move || {
        let Some(ui) = weak.upgrade() else { return };
        let rows = ui.get_messages().row_count() as u64;
        let last = rows.saturating_sub(1);
        // Only the line that is still the last one: `take` gives it up once, for that row alone. Anything put in
        // the conversation after it, by anyone, is a row after the line, and then nothing is undone.
        let steps = LAST.with(|l| {
            let mut l = l.borrow_mut();
            if l.is_last(last, rows) { l.take(last) } else { Vec::new() }
        });
        strip_stale_undo(&weak);
        if steps.is_empty() {
            return;
        }
        let ui_weak = weak.clone();
        let _ = std::thread::Builder::new().name("yos-say-undo".into()).spawn(move || {
            let doer = ShellDoer { ui: ui_weak.clone() };
            // In order, the first failure stops the rest, and the line says so.
            let said = match steps.iter().try_for_each(|step| doer.step(step).map(|_| ()).map_err(|why| yantrik_say::failure::plain(step, &why))) {
                Ok(()) => format!("Undone. \u{00b7} {}", lane::NO_AI_USED),
                Err(sentence) => format!("{sentence} \u{00b7} {}", lane::NO_AI_USED),
            };
            let _ = ui_weak.upgrade_in_event_loop(move |ui| show(&ui.as_weak(), &said, Vec::new()));
        });
    });
}

// ── Reading the machine ─────────────────────────────────────────────

/// The machine as it is now. Read on the worker, never the UI thread; each list is whole or `None`.
/// No window is read and no event is moved: neither is in this step.
struct ShellWorld {
    /// What the conversation was when the words were sent.
    talk: Talk,
}

impl World for ShellWorld {
    fn now(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }

    /// The machine's own zone, with its changes of the clocks (`yantrik_say::clock`, held against a real zone in the
    /// crate's `tests/zone.rs`): a time that never happens or happens twice is not taken.
    fn zone(&self, at: NaiveDateTime) -> yantrik_say::Zone {
        yantrik_say::clock::zone_in(&Local, at)
    }

    fn after(&self, from: NaiveDateTime, minutes: i64) -> Option<NaiveDateTime> {
        yantrik_say::clock::after_in(&Local, from, minutes)
    }

    /// The names the dock opens, only those this machine can open.
    fn apps(&self) -> Option<Vec<(String, String)>> {
        let installed = crate::apps::Catalogue::shared().get();
        let ids = crate::wire::dock::launchable_app_ids(&installed);
        (!ids.is_empty()).then(|| ids.into_iter().map(|id| { let label = lane::app_label(&id); (id, label) }).collect())
    }

    /// From the library's own files, as the agenda reads them, not `describe notes` (which stops at 100).
    fn notes(&self) -> Option<Vec<String>> {
        Some(library::library(&crate::agenda_tick::notes_dir())?.into_iter().map(|n| n.title).collect())
    }

    fn note_text(&self, title: &str) -> Option<String> {
        let mut with: Vec<_> = library::library(&crate::agenda_tick::notes_dir())?.into_iter().filter(|n| n.title == title).collect();
        if with.len() != 1 {
            return None;
        }
        with.remove(0).text()
    }

    fn events(&self) -> Option<Vec<Event>> {
        calendar_events()
    }

    /// The events only if the calendar service is up already (a check of a title never starts it) **and** answers in
    /// `budget::AT_HAND`: a service that is up but slow (1.5 s was seen) is no title, and "mute" is not held up by it.
    fn events_at_hand(&self) -> Option<Vec<Event>> {
        budget::within(budget::AT_HAND, || yantrik_app_runtime::service::is_up("calendar").then(calendar_events).flatten())
    }

    /// With a Google account, only days that were pulled in the last 30 minutes (`calendar::pulled`, which the pull writes): the
    /// store holds Google's events only as far as a pull brought them. Without one, nothing is pulled and every day is read. Not
    /// knowing whether there is an account is the same as there being one.
    fn days_pulled(&self, from: NaiveDate, to: NaiveDate) -> bool {
        if !google_is_set_up() {
            return true;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        pulled::days_read(pulled::path().as_deref(), from, to, now)
    }

    /// Whether the listing is the whole calendar: the service counts what it leaves out (`calendar.gaps`: files it could not
    /// read, events that repeat). A service that does not answer, or does not know the question, is not whole.
    fn calendar_whole(&self) -> bool {
        use yantrik_ipc_transport::SyncRpcClient;
        let Ok(value) = SyncRpcClient::for_service("calendar").call(yantrik_ipc_contracts::calendar::method::GAPS, serde_json::json!({})) else { return false };
        serde_json::from_value::<yantrik_ipc_contracts::calendar::CalendarGaps>(value).is_ok_and(|g| g.unreadable == 0 && g.repeating == 0)
    }

    fn mind_has_spoken(&self) -> bool {
        self.talk.mind_spoke
    }

    /// The person's own folders at the top of their home (`say_folders`).
    fn folders(&self) -> Option<Vec<String>> {
        crate::say_folders::top_folders()
    }

    /// Whether a mind is set up and can think: the desktop answers a sentence it does not do itself, or says there is no mind.
    fn a_mind_can_think(&self) -> bool {
        a_mind_can_think()
    }

    fn volume_line_before(&self) -> bool {
        self.talk.volume_line
    }

    fn resident_on(&self) -> bool { crate::resident_host::may_show() }
    fn trip_events(&self) -> Option<Vec<yantrik_trip::Event>> { crate::resident_host::calendar_for_trips() }

    fn volume(&self) -> Option<i64> {
        yantrik_os::audio::read().map(|a| i64::from(a.volume_pct))
    }

    fn muted(&self) -> Option<bool> {
        yantrik_os::audio::read().map(|a| a.muted)
    }

    /// The panel's own level; `None` on a machine with no backlight, where a brightness sentence is the mind's.
    fn brightness(&self) -> Option<i64> {
        yantrik_os::backlight::available().then(yantrik_os::backlight::read).flatten().map(i64::from)
    }

    fn quiet(&self) -> Option<bool> {
        Some(crate::wire::settings::dnd_mode())
    }

    fn dark(&self) -> Option<bool> {
        Some(crate::wire::settings::dark_mode())
    }
}

/// The calendar service, today to 60 days on, with ids. One entry that cannot be read: `None`.
fn calendar_events() -> Option<Vec<Event>> {
    let today = Local::now().date_naive();
    let params = EventsParams { start_date: today.to_string(), end_date: today.checked_add_days(Days::new(60))?.to_string() };
    let rows: Vec<library::Row> = ServiceCalendar
        .list(&params)
        .ok()?
        .into_iter()
        .map(|e| library::Row {
            id: e.id,
            title: e.title,
            start: e.start,
            end: e.end,
            all_day: e.is_all_day,
            recurrence: e.recurrence,
            attendees: e.attendees.len(),
            remote: e.remote_id.is_some(),
        })
    .collect();
        library::events_from(&rows, &|s| chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Local).naive_local()))
}

// ── Doing the steps ─────────────────────────────────────────────────

/// Run `f` on the UI thread and bring its answer back to this one.
fn on_ui<T: Send + 'static>(ui: &slint::Weak<App>, f: impl FnOnce(&App) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    ui.upgrade_in_event_loop(move |ui| {
        let _ = tx.send(f(&ui));
    })
    .map_err(|_| "the desktop is not answering".to_string())?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "the desktop did not answer in time".to_string())?
}

/// The steps, as the person's own press does each. A step is `Ok` only once it has settled.
struct ShellDoer {
    ui: slint::Weak<App>,
}

impl Doer for ShellDoer {
    /// What went wrong goes to the log as the app or the machine said it; the lane says its own sentence.
    fn step(&self, step: &Step) -> Result<Settled, String> {
        let done = self.step_inner(step);
        if let Err(detail) = &done {
            tracing::warn!(app = step.app, action = step.action, detail = %detail, "plain command step failed");
        }
        done
    }
}

impl ShellDoer {
    fn step_inner(&self, step: &Step) -> Result<Settled, String> {
        let shown = |said: Result<String, String>| said.map(|shown| Settled { shown, made: None });
        match lane::route(step) {
            Road::Dock => shown(self.open(step)),
            Road::Shell => shown(self.shell(step)),
            Road::SettingsToggle => shown(self.toggle(step)),
            // As the shell, by `app.act`: the grade is the gate's, as for any press. No card is raised
            // here and none is avoided; a step that needs one fails and the line says so. The take-back Notes
            // made for the line it added is read from its own answer, for the line's Undo.
            Road::AppAct => self.app(step).map(|reply| Settled { shown: String::new(), made: lane::made_take_back(step, &reply).map(|made| Self::read_back(step, made)) }),
            // The Undo of an added line: Notes' own `take_back_line`, pressed as the shell's own press is
            // (`control_receipts`), never `app.act`, which refuses it to every caller.
            Road::TakeBackLine => crate::control_receipts::take_back_line_now(&step.args).map(|_| Settled::default()),
            // The Undo of a note made: Notes' own `take_back_note`, pressed as the shell's own press is, never `app.act`.
            Road::TakeBackNote => crate::control_receipts::take_back_note_now(&step.args).map(|_| Settled::default()),
            // Files, at one of the person's own folders: its screen, as a press on the folder goes there.
            Road::FilesGo => shown(self.files_go(step)),
            // The Undo of an added entry: the one event that was made, and only if it is still as it was made.
            Road::DeleteMadeEvent => shown(self.delete_made(step)),
            Road::None => Err("that is not something I do without the mind".to_string()),
        }
    }

    /// What Undo keeps for an event Calendar made: the id it answered with and the event as the calendar service holds it
    /// now, read back (the app's answer has no title and no start). One that cannot be read back keeps the id alone, and
    /// Undo then leaves the event (`confirm::check_undo`): nothing is deleted by guess.
    fn read_back(step: &Step, made: serde_json::Value) -> serde_json::Value {
        if step.app != "calendar" {
            return made;
        }
        let stored = made["id"].as_str().and_then(|id| ServiceCalendar.get(id).ok()).and_then(|e| serde_json::to_value(e).ok());
        stored.and_then(|stored| confirm::read_back(&made, &stored)).unwrap_or(made)
    }

    /// Delete the event Add made, by the id the calendar answered with, if the calendar still holds it as it was
    /// made (`confirm::check_undo`). One changed since is left, and the line says so.
    fn delete_made(&self, step: &Step) -> Result<String, String> {
        let id = step.args["id"].as_str().ok_or_else(|| "the event's id is missing".to_string())?.to_string();
        let stored = match ServiceCalendar.get(&id) {
            Ok(event) => Some(serde_json::to_value(event).map_err(|e| e.to_string())?),
            Err(why) if confirm::is_gone(&why) => None,
            Err(why) => return Err(why),
        };
        match confirm::check_undo(&step.args, stored.as_ref()) {
            // Deleted between the look and the delete: the same sentence as one that was not there.
            confirm::UndoCheck::Delete(id) => ServiceCalendar.delete(&id).map(|_| String::new()).map_err(|why| if confirm::is_gone(&why) { confirm::ALREADY_GONE.to_string() } else { why }),
            confirm::UndoCheck::Changed => Err(confirm::CHANGED_SINCE.to_string()),
            confirm::UndoCheck::Gone => Err(confirm::ALREADY_GONE.to_string()),
        }
    }

    /// Files at a folder of the person's own: one of their home's top folders by its name, a real folder (not a link to
    /// somewhere else), not hidden. The screen is the shell's own and so is the move to it: no app is asked and no card is raised.
    fn files_go(&self, step: &Step) -> Result<String, String> {
        let go = crate::say_folders::path_of(&Self::arg(step, "name")?)?;
        on_ui(&self.ui, move |ui| {
            crate::control_files::ensure_files_screen(ui);
            ui.invoke_file_navigate_to_path(go.into());
            Ok(String::new())
        })
    }

    fn arg(step: &Step, key: &str) -> Result<String, String> {
        step.args[key].as_str().map(str::to_string).ok_or_else(|| format!("`{key}` is missing"))
    }

    /// The dock's own launch, and then the window on the screen (#1928).
    fn open(&self, step: &Step) -> Result<String, String> {
        use crate::wire::dock::{self, Availability, Launch};
        let name = Self::arg(step, "name")?;
        let installed = crate::apps::Catalogue::shared().get();
        if dock::availability(&name, &installed) != Availability::Ready {
            return Err(format!("{} cannot be opened on this machine", lane::app_label(&name)));
        }
        crate::card_watch::hold_windows("open_app")?;
        let id = dock::launcher_id_in(&name, &installed);
        crate::running::clear_launch_failure(&id);
        let launch = name.clone();
        on_ui(&self.ui, move |ui| {
            ui.invoke_launch_app(launch.into());
            Ok(())
        })?;
        // The shell's own screens switch at once and have no window to wait for.
        if matches!(dock::route(&name), Some(Launch::Screen(_) | Launch::SettingsSection(_) | Launch::Editor | Launch::Launchpad)) {
            return Ok(String::new());
        }
        let until = Instant::now() + WINDOW_WITHIN;
        while Instant::now() < until {
            if crate::windows::list_windows().iter().any(|w| w.app_id == id) {
                return Ok(String::new());
            }
            if let Some(failed) = crate::running::last_launch_failure(&id) {
                let _ = failed;
                return Err(format!("{} did not start", lane::app_label(&name)));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(format!("{} did not come up on the screen", lane::app_label(&name)))
    }

    /// One act on an app as the shell. A closed app is opened the dock's way first (`open`), and the call
    /// is the ordinary one an app answers to every caller: its grade is the gate's, nothing here raises a
    /// card or avoids one. `Ok` only when the app accepted it. This lane acts; it never presses.
    fn app(&self, step: &Step) -> Result<serde_json::Value, String> {
        use yantrik_ipc_transport::{RpcServer, SyncRpcClient};
        let installed = crate::apps::Catalogue::shared().get();
        let (surface, _) = crate::wire::notifications::button_route(step.app, &installed).ok_or_else(|| "this desktop does not open that app".to_string())?;
        let address = format!("app-{surface}");
        let up = || yantrik_app_runtime::service::is_up(&address);
        if !up() && step.app == "calendar" {
            // Add makes an entry; it does not open a window. Calendar's own service process is started with no window,
            // as the companion starts it before it acts (`app_start`), and is waited for, at most its bound.
            yantrik_companion::app_start::ensure(step.app, true)?;
        } else if !up() {
            self.open(&Step { app: "shell", action: "open_app", args: serde_json::json!({ "name": step.app }) })?;
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until && !up() {
                std::thread::sleep(Duration::from_millis(150));
            }
            if !up() {
                return Err(format!("{} did not open in time", lane::app_label(step.app)));
            }
        }
        SyncRpcClient::clear_breaker(&RpcServer::default_address(&address));
        let client = SyncRpcClient::for_service(&address).with_timeout(Duration::from_secs(30));
        if step.app == "notes" {
            // Notes reads its library after its socket is up, and refuses a call until then.
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until && !client.call("app.describe", serde_json::json!({})).is_ok_and(|d| d["state"]["library_ready"].as_bool().unwrap_or(false)) {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let call = |action: &str, args: &serde_json::Value| client.call("app.act", serde_json::json!({ "action": action, "args": args })).map_err(|e| e.message);
        let mut reply = call(step.action, &step.args);
        if step.action == "open_note" && matches!(&reply, Err(why) if why.contains("No note is called")) {
            // A note made since Notes read its library: read it again, once.
            let _ = call("reload", &serde_json::json!({}));
            reply = call(step.action, &step.args);
        }
        match reply {
            // "Added" only when it is saved: Notes' answer says the file holds the text.
            Ok(v) if v["accepted"].as_bool().unwrap_or(true) && !lane::saved(step, &v) => Err(yantrik_say::failure::NOT_SAVED.to_string()),
            Ok(v) if v["accepted"].as_bool().unwrap_or(true) => Ok(v),
            Ok(_) => Err("the app did not accept it".to_string()),
            Err(why) => Err(why),
        }
    }

    /// The shell's own state: the levels and the lock.
    fn shell(&self, step: &Step) -> Result<String, String> {
        use crate::control_levels::{self as levels, Machine};
        match step.action {
            "set_volume" => levels::set_volume(&step.args, &Machine).map(|_| String::new()),
            "set_mute" => levels::set_mute(&step.args, &Machine).map(|_| String::new()),
            "set_brightness" => levels::set_brightness(&step.args, &Machine).map(|_| String::new()),
            "lock" => on_ui(&self.ui, |ui| {
                ui.invoke_lock_screen();
                Ok(String::new())
            }),
            other => Err(format!("no way to do {other} here")),
        }
    }

    /// Do Not Disturb and dark: the Settings toggle's own press, as a click on the row makes it, and
    /// never `app.act`. Said only once the state read back is the one asked for.
    fn toggle(&self, step: &Step) -> Result<String, String> {
        match step.action {
            "set_do_not_disturb" => {
                let on = step.args["on"].as_bool().ok_or("`on` is missing")?;
                let now = on_ui(&self.ui, move |ui| {
                    if ui.get_dnd_mode() != on {
                        ui.invoke_toggle_dnd_mode();
                    }
                    Ok(ui.get_dnd_mode())
                })?;
                if now != on {
                    return Err("the Do Not Disturb switch did not move".to_string());
                }
                // The toggle drops its save's result; the same writer is asked again so a file that
                // cannot be written is a failure here and not a quiet one.
                crate::wire::settings::set_dnd_mode(on)?;
                Ok(String::new())
            }
            "set_dark_style" => {
                let dark = step.args["dark"].as_bool().ok_or("`dark` is missing")?;
                let now = on_ui(&self.ui, move |ui| {
                    if ui.get_settings_dark_mode() != dark {
                        ui.invoke_toggle_dark_mode();
                    }
                    Ok(ui.get_settings_dark_mode())
                })?;
                if now == dark { Ok(String::new()) } else { Err("the appearance did not change".to_string()) }
            }
            other => Err(format!("no way to do {other} here")),
        }
    }
}

#[cfg(test)]
mod tests {
    //! What cannot run without the shell is held to its source here, as the other wiring is.
    const SELF_SRC: &str = include_str!("say_lane.rs");

    /// The code above the tests, without its comments: what is said about a rule is not a use of it.
    fn code() -> String {
        let above = SELF_SRC.split("#[cfg(test)]").next().unwrap();
        above.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_two_toggles_are_the_settings_own_press_and_never_an_app_act() {
        let code = code();
        let toggle = code.split_once("fn toggle(").unwrap().1;
        assert!(toggle.contains("invoke_toggle_dnd_mode()") && toggle.contains("invoke_toggle_dark_mode()"));
        assert!(!toggle.contains("act_blocking") && !toggle.contains("app.act"));
    }

    #[test]
    fn nothing_here_moves_an_event_or_raises_a_card() {
        let code = code();
        assert!(!code.contains("fn may_move_events"), "the switch stays at the crate's default, off");
        assert!(!code.contains("update_event"));
        for gone in ["close_window", "focus_window", "minimise_window", "maximise_window", "files_find", "files_new_folder"] {
            assert!(!code.contains(gone), "{gone}: no window, no file in this step");
        }
        for forbidden in ["approval", "grant", "must_be_the_shell", "set_ceiling", "tool_permission"] {
            assert!(!code.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn a_line_goes_only_to_the_transcript() {
        let code = code();
        for forbidden in ["now_line", "handover", "memory", "bridge", "host()"] {
            assert!(!code.contains(forbidden), "{forbidden}: a line is shown, and told to nobody");
        }
    }

    #[test]
    fn every_road_the_crate_names_is_done_here() {
        let code = code();
        let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
        for road in ["Road::Dock", "Road::Shell", "Road::SettingsToggle", "Road::AppAct", "Road::TakeBackLine", "Road::TakeBackNote", "Road::FilesGo", "Road::DeleteMadeEvent", "Road::None"] {
            assert!(doer.contains(road), "{road}");
        }
    }

    #[test]
    fn the_persons_words_show_at_once_and_the_same_words_are_done_once() {
        let code = code();
        let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
        let begin = take.find("begin(text)").expect("the words are registered as running");
        let spawn = take.find("thread::Builder").expect("the worker");
        let shown = take.find("streaming::person_said(").expect("the person's words are put in the conversation");
        let wait = take.find("streaming::wait_for(").expect("and the line is waited for");
        assert!(begin < spawn && spawn < shown && shown < wait, "registered, started, shown, then waited for");
        assert!(take.contains("None => ") || take.contains("return true"), "a second Enter on the same words does nothing");
        // Every way the lane ends lets the same words be said again.
        assert!(take.matches("line_ended()").count() == 1 && take.contains("tick_ended()") && take.contains("gone_ended()"));
        // The line goes under the words and does not repeat them.
        assert!(code.contains("streaming::offer(ui_weak, None, text, link)"));
    }

    #[test]
    fn an_added_line_is_taken_back_by_the_press_notes_made_for_it() {
        let code = code();
        let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
        assert!(doer.contains("lane::made_take_back(step, &reply)"), "what Notes answered the append with is kept for the Undo");
        assert!(doer.contains("Road::TakeBackLine => crate::control_receipts::take_back_line_now(&step.args)"));
        // The press is the shell's own and is spelled in one place: not here.
        assert!(!code.contains("press_blocking") && !code.contains(concat!("app", ".press")));
    }

    #[test]
    fn undo_is_for_the_last_line_only_and_is_steps_in_order() {
        let code = code();
        let wire = code.split_once("pub fn wire(").unwrap().1;
        assert!(wire.contains("is_last(") && wire.contains("try_for_each"), "the Undo is for the last row, and its steps run in order, the first failure stopping the rest");
        assert!(code.contains("undo: Vec<Step>") && !code.contains("Option<Step>"));
    }

    #[test]
    fn it_is_asked_only_for_what_the_lane_says_and_a_mind_that_asked_is_answered_by_the_mind() {
        let code = code();
        let take = code.split_once("pub fn take(").unwrap().1;
        assert!(take.contains("mind_asked: mind_is_asking(ui_weak, question_open, text)"));
        assert!(take.contains("lane::may_ask(&source, text)"));
        // The whole conversation is read, and the crate's rule looks back to the mind's last message.
        let asking = code.split_once("fn mind_is_asking(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(asking.contains("(0..messages.row_count())") && asking.contains("lane::mind_is_asking_in(&rows, question_card_open, said)"));
        assert!(asking.contains("r.is_streaming"));
    }

    #[test]
    fn a_failure_is_said_in_the_lanes_own_words_and_the_detail_goes_to_the_log() {
        let code = code();
        let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
        assert!(doer.contains("tracing::warn!(app = step.app, action = step.action, detail = %detail"), "the detail is logged");
        // `lane::run` turns a failure into the lane's sentence; nothing here shows what an app answered.
        assert!(!code.contains("Not done") && !code.contains("Not undone"));
        let wire = code.split_once("pub fn wire(").unwrap().1;
        assert!(wire.contains("yantrik_say::failure::plain(step, &why)"), "an undo that fails says so in the same words");
    }

    #[test]
    fn added_is_said_only_when_notes_says_it_is_saved() {
        let code = code();
        let app = code.split_once("fn app(&self").unwrap().1.split_once("fn shell(&self").unwrap().0;
        let saved = app.find("lane::saved(step, &v)").expect("the append's answer is read");
        let accepted = app.find("Ok(v) if v[\"accepted\"].as_bool().unwrap_or(true) => Ok(v)").expect("and then it is accepted");
        assert!(saved < accepted && app.contains("failure::NOT_SAVED"));
    }

    /// The note a mind writes into stays open: its plan goes to the queue before the worker claims the sentence.
    #[test]
    fn no_note_is_opened_under_a_mind_or_a_card() {
        let code = code();
        let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
        let held = work.find("!plan.may_run_beside_a_mind() && (talk.mind_works || crate::card_watch::hold_windows(\"open_note\").is_err())").expect("asked");
        assert!(held < work.find("lane::run(&plan").unwrap());
        assert!(code.contains("r.role == \"assistant\" && r.streaming"));
    }

    #[test]
    fn nothing_is_written_before_the_persons_own_press_on_the_line_and_no_one_else_can_press_it() {
        let code = code();
        // Showing it runs nothing: the offer arm of the worker only sends the line to the UI thread.
        let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
        let offer = work.split_once("Verdict::Confirm(").unwrap().1.split_once("Verdict::Do(").unwrap().0;
        assert!(!offer.contains("lane::run") && !offer.contains("ShellDoer") && offer.contains("Msg::Offer"));
        let show = code.split_once("fn show_offer(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(!show.contains("lane::run") && !show.contains("ShellDoer"));
        // The steps of an offer are run in `add` alone, after the crate's `Pending` has let the press through.
        let add = code.split_once("fn add(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(add.contains("p.borrow_mut().add(press, rows, Instant::now())") && add.contains("let Ok(offer) = got else { return };"));
        assert!(add.find("let Ok(offer) = got").unwrap() < add.find("lane::run(&plan").unwrap());
        assert_eq!(code.matches("lane::run(&plan").count(), 2, "the worker's own plans, and Add");
        // `add` is private and has two ways in, both the person's: the line's button and Enter on an empty composer.
        // Nothing here makes `Press::Outside`, the press the crate refuses.
        assert!(!code.contains("pub fn add(") && !code.contains("pub fn ask_the_mind("));
        assert_eq!(code.matches("add(&weak, Press::").count(), 2);
        assert!(code.contains("ui.on_say_add(move || add(&weak, Press::Button))"));
        assert!(code.contains("ui.on_say_add_enter(move || add(&weak, Press::Enter { composer_empty: true }))"));
        assert!(!code.contains("Press::Outside"));
        // A mind's stream cannot put the buttons on its own bubble.
        assert!(include_str!("streaming.rs").contains("r == crate::say_lane::CONFIRM_LINK"));
    }

    #[test]
    fn a_line_shown_first_is_put_away_by_a_new_message_a_lock_private_mode_and_five_minutes() {
        let code = code();
        let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(take.contains("put_away(ui_weak)"), "a new message");
        let watch = code.split_once("fn watch(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(watch.contains("session_lock::lock_asked_or_up()") && watch.contains("private_mode::changes()") && watch.contains(".expire(Instant::now())"));
        // Pressing looks first, so a line a lock or Private mode should have put away is gone before it is used.
        for press in ["fn add(", "fn ask_the_mind("] {
            let body = code.split_once(press).unwrap().1.split_once("\n}\n").unwrap().0;
            assert!(body.contains("if !watch(ui_weak)"), "{press}");
        }
        // "Ask the Mind instead" writes nothing and sends no step.
        let ask = code.split_once("fn ask_the_mind(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(!ask.contains("lane::run") && !ask.contains("ShellDoer"));
    }

    #[test]
    fn enter_is_a_press_only_when_let_go_and_never_a_held_key_and_add_does_not_open_calendar() {
        let code = code();
        // The key's release reaches `Pending`, which holds the time rule (`confirm::ENTER_AFTER`, tested in the crate).
        assert!(code.contains("ui.on_say_enter_released(move || PENDING.with(|p| p.borrow_mut().enter_released(Instant::now())))"));
        // An Enter that is not meant leaves the line and its buttons.
        let add = code.split_once("fn add(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(add.contains("confirm::Refused::EnterTooSoon"));
        // A held key's repeats and the release are the field's to say; the Slint side is held to it here.
        let field = include_str!("../../yantrik-ui-kit/slint/composer_field.slint");
        assert!(field.contains("event.repeat"), "a repeated Enter is not an Enter");
        assert!(field.contains("key-released") && field.contains("enter-released()"));
        // A new chat puts the line away, and Private mode's changes are counted.
        assert!(include_str!("wire/chat.rs").contains("crate::say_lane::put_away("));
        // Calendar is started with no window for Add, never opened.
        let app = code.split_once("fn app(&self").unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(app.contains("step.app == \"calendar\"") && app.contains("app_start::ensure(step.app, true)"));
        // What Undo compares is the event read back from the service, and a missing one is said so.
        assert!(code.contains("confirm::read_back(&made, &stored)") && code.contains("confirm::ALREADY_GONE"));
    }

    /// #1987 round 2: the answer to a question is open for "Ask the Mind instead" alone, by the reminder line's road, and the world
    /// is told what only the shell knows.
    #[test]
    fn an_answer_can_be_asked_of_the_mind_instead_and_the_world_knows_what_the_conversation_was() {
        let code = code();
        assert!(code.contains("asked: a_mind_can_think().then(|| own_words.to_string())"), "a reading carries the person's words, where there is a mind to ask");
        assert!(code.contains("steps: Vec::new(), done: String::new()"), "an answer has no step to add");
        assert!(include_str!("streaming.rs").contains("r == crate::say_lane::ASKED_LINK"), "a mind's stream cannot set it");
        assert!(include_str!("../../yantrik-ui-slint/ui/components/chat_message.slint").contains("root.data.run == \"say:asked\""));
        let world = code.split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
        // Events are at hand only if the service is up already: a title is never worth starting it for.
        let hand = world.split_once("fn events_at_hand(").unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(hand.contains("service::is_up(\"calendar\")") && !hand.contains("ServiceCalendar"));
        assert!(world.contains("method::GAPS") && world.contains("fn mind_has_spoken(") && world.contains("fn volume_line_before("));
        // "turn it up" is the volume only straight after a volume line of this lane.
        // ... of this conversation: the row and the words are kept (round 3), and New chat forgets them.
        assert!(code.contains("lane::volume_line_is_last(k.borrow().as_ref(), &rows)") && !code.contains("VOLUME_ROW"));
        assert!(code.contains("KeptLine { row, text: text.to_string() }"));
        assert!(include_str!("wire/chat.rs").contains("crate::say_lane::forget_volume_line()"), "New chat forgets the kept line");
    }

    /// #1987 round 3: "yes", "nothing" and "next" over Google's calendar need days a pull covered; a slow calendar is no title;
    /// "Ask the Mind instead" sends the words alone.
    #[test]
    fn google_days_a_slow_calendar_and_what_was_picked_after_the_answer() {
        let code = code();
        let world = code.split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
        let pulled_days = world.split_once("fn days_pulled(").unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(pulled_days.contains("pulled::days_read(pulled::path().as_deref(), from, to, now)"));
        // Only "there is no account" says every day is read; not knowing is as good as an account.
        assert!(pulled_days.contains("!google_is_set_up()"));
        let asked = code.split_once("fn google_is_set_up(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(asked.contains("from_yaml(path)") && asked.contains("Err(_) => true") && asked.contains("return true"), "read when asked, and not knowing is an account");
        let hand = world.split_once("fn events_at_hand(").unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(hand.contains("budget::within(budget::AT_HAND, || yantrik_app_runtime::service::is_up(\"calendar\").then(calendar_events).flatten())"), "the connection check is inside the 50 ms too");
        let main = include_str!("main.rs");
        assert!(main.contains("say_lane::config_is_at("), "the shell tells the lane where its config is");
        let ask = code.split_once("fn ask_the_mind(").unwrap().1.split_once("\n}\n").unwrap().0;
        let aside = ask.find("crate::picker::set_files_aside()").expect("files picked since are set aside");
        assert!(aside < ask.find("invoke_send_message").unwrap(), "before the send");
        // Afterwards the files are back and the chips are drawn from them again; queued words stay bare.
        let back = ask.find("drop(aside);").expect("the files are put back");
        assert!(back > ask.find("invoke_send_message").unwrap() && ask[back..].contains("crate::picker::files_sent(ui_weak)"));
        assert!(ask.contains("BARE.with(|b| b.set(true))") && include_str!("wire/lens_queue.rs").contains("crate::say_lane::sending_bare()"));
    }

    #[test]
    fn the_shells_world_has_the_machines_own_zone_and_not_the_defaults() {
        let world = code().split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
        assert!(world.contains("fn zone(&self") && world.contains("clock::zone_in(&Local, at)"));
        assert!(world.contains("fn after(&self") && world.contains("clock::after_in(&Local, from, minutes)"));
    }

    #[test]
    fn the_undo_of_an_entry_deletes_only_the_unchanged_event_that_was_made() {
        let code = code();
        let delete = code.split_once("fn delete_made(").unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(delete.contains("confirm::check_undo(&step.args, stored.as_ref())"));
        assert_eq!(code.matches(".delete(").count(), 1, "one delete, in that function");
        assert!(delete.contains("confirm::UndoCheck::Changed => Err(confirm::CHANGED_SINCE.to_string())"));
    }

    #[test]
    fn speech_is_read_in_the_typed_shape_and_answered_aloud_only_by_the_crates_rules() {
        let code = code();
        let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
        let reads = take.find("lane::reads(origin, text)").expect("what the lane reads is the crate's to say");
        let could = take.find("lane::could_be(&read_as").expect("the shape is asked of what is read, not of the raw transcript");
        assert!(take.find("lane::may_ask(&source, text)").unwrap() < reads && reads < could);
        assert!(take.contains("streaming::person_said(ui_weak, text)"), "the person's own words are shown as they were said");
        // Said aloud: one door, the crate's rules, never in Private mode, never on a locked screen.
        assert_eq!(code.matches("crate::wire::onboarding::speak(").count(), 1);
        let aloud = code.split_once("fn aloud(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(aloud.contains("heard::aloud(said, screen)"));
        assert!(aloud.contains("private_mode::is_on()") && aloud.contains("session_lock::is_locked()"));
        assert!(aloud.contains("shared_or_recorded: true"), "the shell has no signal that nothing is shared, so it never says so");
        // Only a press of the key is answered aloud, and each time through `by_voice`.
        let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(work.contains("let by_voice = matches!(origin, Origin::Pressed(_));"));
        assert_eq!(work.matches("aloud(&heard::").count(), 3);
        for call in work.match_indices("aloud(&heard::").map(|(i, _)| i) {
            let before = &work[..call];
            let guard = before.rfind("if by_voice").expect("every spoken answer sits under `if by_voice`");
            assert!(call - guard < 600, "the guard is the one above this call");
        }
        assert!(work.contains("lane::spoken_plan(plan, own_words)"), "an added line says what was heard");
    }
}
