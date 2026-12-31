//! The shell's side of the question book (#1761): what the person typed in the Lens is read once
//! for a dated event of a safe kind; the day after, one question about it is posted as a
//! Questions card; a press on the card is recorded in the book.
//!
//! The rules are `yantrik_companion::questions`'s (capture, delivery, measures). This file only
//! carries them: one book for the shell, kept in the companion's database by the worker (which
//! owns the connection), a card posted through the notifications service as every other OS card
//! is, and the presses of the card. It adds no gate of its own: the book asks the urge gate.
//!
//! ## The test clock
//!
//! The book's "today" is the local date plus a shift in days that exists for walking the feature
//! on a test machine without touching the system clock: `YANTRIK_QUESTIONS_DAY_SHIFT=<days>` in the
//! shell's environment at start, or a number of days written to
//! `$XDG_RUNTIME_DIR/yantrik-questions-day-shift` (read once a minute, so no restart is needed).
//! It moves only the question book's calendar, only forward and at most [`MAX_SHIFT_DAYS`], and
//! the runtime directory is the person's own and gone at logout. The real quiet and idle minutes
//! still have to pass.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Duration as Days, Local, NaiveDate, TimeZone};
use yantrik_companion::questions::{Card, Idle, Kind, Outcome, QuestionBook, Source, CARD_ID_PREFIX};
use yantrik_companion::urge_gate::GateInputs;
use yantrik_ipc_contracts::notifications::notice::{Family, FamilySetting};
use yantrik_ipc_contracts::notifications::question::ask_params;
use yantrik_ipc_contracts::notifications::NOTICE_QUESTION;

/// The environment variable that shifts the book's calendar at start.
pub const SHIFT_ENV: &str = "YANTRIK_QUESTIONS_DAY_SHIFT";
/// The file, in the runtime directory, that shifts it while the shell runs.
pub const SHIFT_FILE: &str = "yantrik-questions-day-shift";
/// The most days the clock may be moved.
pub const MAX_SHIFT_DAYS: i64 = 60;

/// How long a card is given to appear in the mirror before its absence is read as "dismissed".
const GRACE: Duration = Duration::from_secs(30);
/// How long the shell is left to read the store once before an absent card means anything.
const SETTLE: Duration = Duration::from_secs(30);

static BOOK: Mutex<Option<QuestionBook>> = Mutex::new(None);
static DIRTY: AtomicBool = AtomicBool::new(false);
static SHIFT_DAYS: AtomicI64 = AtomicI64::new(0);
static STARTED: OnceLock<Instant> = OnceLock::new();
static DELIVERED_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// What a press on the card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The nth answer the kind offers.
    Answer(usize),
    Skip,
    Never,
}

impl Press {
    /// `answer:<n>`, `skip` or `never`, as the card's buttons name them.
    pub fn parse(word: &str) -> Option<Press> {
        match word {
            "skip" => Some(Press::Skip),
            "never" => Some(Press::Never),
            _ => word.strip_prefix("answer:")?.parse().ok().map(Press::Answer),
        }
    }
}

fn with_book<R>(f: impl FnOnce(&mut QuestionBook) -> R) -> Option<R> {
    let mut held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    let book = held.as_mut()?;
    let out = f(book);
    DIRTY.store(true, Ordering::Relaxed);
    Some(out)
}

fn peek<R>(f: impl FnOnce(&QuestionBook) -> R) -> Option<R> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(f)
}

/// Worker start: read the book from the companion's database and the test clock from the
/// environment.
pub fn load(conn: &rusqlite::Connection) {
    STARTED.get_or_init(Instant::now);
    let book = QuestionBook::load_db(conn);
    tracing::info!(questions = book.questions.len(), off = book.never_kinds.len(), "the question book is loaded");
    *BOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(book);
    if let Some(days) = std::env::var(SHIFT_ENV).ok().and_then(|v| parse_shift(&v)) {
        SHIFT_DAYS.store(days, Ordering::Relaxed);
        tracing::info!(day_count = days, "the question book's calendar is shifted for a test walk");
    }
}

/// Write the book when it changed. The worker calls this every few seconds.
pub fn save_if_dirty(conn: &rusqlite::Connection) {
    if DIRTY.swap(false, Ordering::Relaxed) {
        if let Some(Err(e)) = peek(|b| b.save_db(conn)) {
            tracing::warn!(error = %e, "the question book was not saved");
            DIRTY.store(true, Ordering::Relaxed);
        }
    }
}

/// A shift as written: whole days, forward only, capped.
pub fn parse_shift(text: &str) -> Option<i64> {
    text.trim().parse::<i64>().ok().map(|d| d.clamp(0, MAX_SHIFT_DAYS))
}

/// Read the shift file, if there is one. Called once a minute with the think timer.
pub fn refresh_shift() {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) else { return };
    let path = std::path::Path::new(&dir).join(SHIFT_FILE);
    if let Some(days) = std::fs::read_to_string(path).ok().and_then(|t| parse_shift(&t)) {
        if SHIFT_DAYS.swap(days, Ordering::Relaxed) != days {
            tracing::info!(day_count = days, "the question book's calendar was shifted for a test walk");
        }
    }
}

/// The book's "today": the local date, plus the test shift.
pub fn today() -> NaiveDate {
    Local::now().date_naive() + Days::days(SHIFT_DAYS.load(Ordering::Relaxed))
}

/// Something the person typed in the Lens, as they typed it. `None` unless it names a dated
/// event of a safe kind (the book's capture decides; mail, web, tools, pasted blocks and a mind's
/// words are never given to it).
pub fn person_said(text: &str) -> Option<u64> {
    let today = today();
    with_book(|b| b.note(text, Source::PersonTyped, today)).flatten()
}

/// A new Lens request while a question card is showing withdraws it: the card to take down, if
/// there was one. The typed text is never an answer.
pub fn lens_request() -> Option<String> {
    with_book(|b| b.on_lens_request()).flatten()
}

/// What a press did, for the line under the card.
#[derive(Debug, PartialEq, Eq)]
pub struct Pressed {
    pub said: String,
}

/// Apply a press to a book: the answer, the skip, or "Don't ask about this kind".
pub fn press_on(book: &mut QuestionBook, card_id: &str, press: Press) -> Option<Pressed> {
    let q = book.get(card_id)?;
    if q.outcome != Outcome::Delivered {
        return None;
    }
    let kind = q.kind;
    Some(match press {
        Press::Answer(n) => {
            let answer = kind.answers().get(n)?;
            book.answer(card_id, answer);
            Pressed { said: "Thanks. I will not ask about this again.".into() }
        }
        Press::Skip => {
            book.skip(card_id);
            Pressed { said: "Skipped. I will not ask about this again.".into() }
        }
        Press::Never => {
            book.never(card_id);
            Pressed { said: format!("Done. I will not ask about {}. Settings can undo it.", kind.label()) }
        }
    })
}

/// A press on the card with this notice id.
pub fn press(card_id: &str, press: Press) -> Option<Pressed> {
    with_book(|b| press_on(b, card_id, press)).flatten()
}

/// The card was taken away by some other way (dismissed in Notifications, "Not now"): it is a skip.
pub fn withdrawn(card_id: &str) {
    let _ = with_book(|b| if b.is_showing(card_id) { b.skip(card_id) });
}

/// The kinds switched off by "Don't ask", for Settings: `(kind word, label)`.
pub fn kinds_off() -> Vec<(String, String)> {
    peek(|b| b.never_kinds.iter().map(|k| (k.as_str().to_string(), k.label().to_string())).collect()).unwrap_or_default()
}

/// Settings → "Ask again" for a kind.
pub fn allow_again(kind_word: &str) {
    if let Some(kind) = Kind::ALL.iter().copied().find(|k| k.as_str() == kind_word) {
        let _ = with_book(|b| b.allow_again(kind));
    }
}

/// What `describe shell` says about the book: delivered, answered, skipped, expired and the kinds
/// switched off. Counts only; no word the person typed.
pub fn describe() -> serde_json::Value {
    peek(|b| b.describe()["questions"].clone()).unwrap_or(serde_json::Value::Null)
}

/// The cards that are on screen, as the notification mirror says: any card the book thinks is
/// showing but the person no longer has (dismissed in Notifications, past its time) is a skip, so
/// the book never waits on a card nobody can see.
pub fn reconcile(live_card_ids: &[String]) {
    let settled = STARTED.get().is_some_and(|s| s.elapsed() > SETTLE);
    let fresh = DELIVERED_AT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < GRACE);
    if !settled || fresh {
        return;
    }
    let gone = peek(|b| b.questions.iter().find(|q| b.is_showing(&q.card_id()) && !live_card_ids.contains(&q.card_id())).map(|q| q.card_id())).flatten();
    if let Some(card) = gone {
        tracing::info!(card_id = %card, "a question card is gone; taken as a skip");
        withdrawn(&card);
    }
}

/// "Fri 18 Dec".
fn day_words(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

/// The request that posts a card: its words, answers, why, and when it stops being worth asking.
pub fn request_for(book: &QuestionBook, card: &Card) -> Option<serde_json::Value> {
    let q = book.get(&card.id)?;
    let until = QuestionBook::asks_until(q).succ_opt()?.and_hms_opt(0, 0, 0)?;
    let until = Local.from_local_datetime(&until).earliest()?.to_rfc3339();
    let why = format!("You told me about your {} on {}. I ask once, the day after, and I do not ask again.", q.kind.as_str(), day_words(q.event_date));
    Some(ask_params(q.id, &card.title, &card.answers, &card.never, &why, q.kind.as_str(), Some(&until)))
}

/// One think of the worker: expire what is stale and, when the book has a question due and every
/// rule passes, post it. `quiet_secs` is how long since the OS last said anything of its own;
/// `input_idle_secs` how long since the person touched the machine.
pub fn think(gate: GateInputs, quiet_secs: f64, input_idle_secs: f64) {
    refresh_shift();
    let today = today();
    let _ = with_book(|b| b.expire(today));
    // Unknown is not "on": until the store has answered, nothing is asked. A family the person
    // switched off, or set to Inbox only, is not interrupted with.
    let family_off = crate::notice_desk::initiative_known().is_none_or(|i| i.setting(&Family::Question) != FamilySetting::On);
    let idle = Idle { gate, quiet_secs, input_idle_secs, family_off };
    let Some((card, request)) = peek(|b| b.due(today, &idle).and_then(|c| request_for(b, &c).map(|r| (c, r)))).flatten() else { return };
    match post(request) {
        Ok(()) => {
            *DELIVERED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            let _ = with_book(|b| b.deliver(&card.id, today));
            tracing::info!(card_id = %card.id, "a question was asked");
        }
        Err(why) => tracing::info!(card_id = %card.id, kind = yantrik_ipc_transport::service_kind(&why.to_string()), "a question was not posted; it stays due"),
    }
}

fn post(request: serde_json::Value) -> Result<(), String> {
    let answer = crate::notice_desk::call(NOTICE_QUESTION, request, Duration::from_secs(3))?;
    if answer["stored"] == true {
        Ok(())
    } else {
        Err(format!("the store did not keep it: {answer}"))
    }
}

/// Whether a notice id is a question card's.
pub fn is_card(notice_id: &str) -> bool {
    notice_id.starts_with(CARD_ID_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_companion::questions::Source;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()
    }
    fn after() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }
    const OPEN: GateInputs = GateInputs { interruptibility: 1.0, quiet_hours: false, over_budget: false, conversation_active: false, idle_seconds: 900.0 };
    fn idle() -> Idle {
        Idle { gate: OPEN, quiet_secs: 900.0, input_idle_secs: 900.0, family_off: false }
    }

    fn shown() -> (QuestionBook, String) {
        let mut b = QuestionBook::default();
        b.note("I have an interview on Friday", Source::PersonTyped, today()).unwrap();
        let card = b.due(after(), &idle()).unwrap();
        b.deliver(&card.id, after());
        (b, card.id)
    }

    #[test]
    fn the_buttons_are_read_from_their_words() {
        assert_eq!(Press::parse("answer:2"), Some(Press::Answer(2)));
        assert_eq!(Press::parse("skip"), Some(Press::Skip));
        assert_eq!(Press::parse("never"), Some(Press::Never));
        assert_eq!(Press::parse("answer:x"), None);
        assert_eq!(Press::parse("run"), None);
    }

    #[test]
    fn an_answer_is_recorded_once_and_only_from_a_card_that_was_asked() {
        let (mut b, id) = shown();
        assert!(press_on(&mut b, &id, Press::Answer(9)).is_none(), "no such answer");
        assert!(press_on(&mut b, "question:99", Press::Skip).is_none(), "no such question");
        assert!(press_on(&mut b, &id, Press::Answer(1)).is_some());
        assert_eq!(b.get(&id).and_then(|q| q.answer.clone()).as_deref(), Some("Not great"));
        assert!(press_on(&mut b, &id, Press::Skip).is_none(), "answered already");
        assert_eq!((b.measures.answered, b.measures.skipped), (1, 0));
    }

    #[test]
    fn a_question_not_yet_asked_cannot_be_answered() {
        let mut b = QuestionBook::default();
        b.note("I have an interview on Friday", Source::PersonTyped, today()).unwrap();
        assert!(press_on(&mut b, "question:1", Press::Answer(0)).is_none());
    }

    #[test]
    fn skip_and_dont_ask_are_recorded_and_dont_ask_switches_the_kind_off() {
        let (mut b, id) = shown();
        let said = press_on(&mut b, &id, Press::Never).unwrap().said;
        assert!(said.contains("interviews"), "{said}");
        assert_eq!(b.never_kinds, vec![Kind::Interview]);
        assert_eq!((b.measures.skipped, b.dont_ask_counts["interview"]), (1, 1));
        let (mut b, id) = shown();
        press_on(&mut b, &id, Press::Skip).unwrap();
        assert!(b.never_kinds.is_empty());
        assert_eq!(b.measures.skipped, 1);
    }

    #[test]
    fn the_request_names_the_card_its_answers_and_the_end_of_its_window() {
        let mut b = QuestionBook::default();
        b.note("I have an interview on Friday", Source::PersonTyped, today()).unwrap();
        let card = b.due(after(), &idle()).unwrap();
        let r = request_for(&b, &card).unwrap();
        assert_eq!(r["question_id"], "1");
        assert_eq!(r["title"], "How did the interview go?");
        assert_eq!(r["question"]["choices"].as_array().map(Vec::len), Some(3));
        assert_eq!(r["question"]["never"], "Don't ask about interviews");
        assert!(r["why"].as_str().unwrap().contains("Fri 18 Dec"), "{r}");
        assert!(r["useful_until"].as_str().unwrap().starts_with("2026-12-22T00:00:00"), "{r}");
        assert!(!r.to_string().contains("I have an interview"), "the person's own words are not copied into the card");
    }

    #[test]
    fn the_test_clock_only_moves_forward_and_is_capped() {
        assert_eq!(parse_shift("3"), Some(3));
        assert_eq!(parse_shift(" 2\n"), Some(2));
        assert_eq!(parse_shift("-5"), Some(0));
        assert_eq!(parse_shift("9999"), Some(MAX_SHIFT_DAYS));
        assert_eq!(parse_shift("tomorrow"), None);
    }
}
