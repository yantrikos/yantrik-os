//! `web_search` and `web_fetch`: a mind searches the web and reads a page, the shell asking the person (#2049, web 2).
//!
//! The way mail is done (`control_mail`): the action a mind calls is graded `safe` and raises its own card, whose question is
//! a second action, `web_search_question` / `web_fetch_question` (`sensitive`, always asked, runs nothing by itself). The bridge
//! only passes on: a mind never holds an approval's id, and cannot claim that an address came from a search. There is **no bridge
//! tool yet** (web 3); only a test calls these.
//!
//! - **Search.** `Words::new` first (what it refuses never reaches a card). The card says "Search the web", the words whole and
//!   quoted, and where they go (`Place::shown`); the Allow is bound to the words and the place, and `search(&words, &place, wanted)` is
//!   given the place as it was on the card, so a setting changed meanwhile sends nothing. Right before sending and again before
//!   answering: Private mode, Plan mode, a lock, a Stop, the turn still open (`web_send::send`, which also gives the request a time of
//!   its own: at most [`web_send::REQUEST_MOST`], and the browser's start before it, within [`web_send::START_MOST`]). One search at a time for the whole desktop, one card waiting per agent.
//! - **Fetch.** A `number`, or an address equal in its parsed form to a result shown, of **this turn's last** search: no card for
//!   at most three different results, each asked of the site once, while the person's turn is open (`web_turn::Turns::claim`, which
//!   takes the place before the request leaves and never gives it back, so a page that failed asks next time). `from` reads on in
//!   the kept text, for a page read after a card too. Everything else raises a card. An address that can never be read (`http`, a
//!   private place, sign-in details in it) is refused before any card.
//! - **A phone's turn** is refused outright, before any card (`phone_refusal`): the rule said a card for each page, but nothing here
//!   puts a web card to a person who is not at the desktop. The refusal is kept on purpose and said in `docs/app-control.md`.
//! - **What is remembered** is `web_turn`, by the agent as verified and the turn the shell counted, never by anything the caller says.
//! - **Outside text.** Both write to the conversation's `outside` list **before the request leaves** (what comes back, even an
//!   error, may carry a site's own words), never to `read`. A search that was refused or not allowed marks nothing.
//! - **The receipt** (`receipts::Web`) is written before the first request of a turn leaves, and again before each later one.
//!   No words and no addresses go to a log line.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};
use yantrik_companion::tools::browser::{search, search_unstarted, warm_browser, with_way_out, Found, PageText, Place, Words};

use crate::agent_asks::{self, Kind, Quiet, State, Waiting as Asking};
use crate::approvals::{self, Status};
use crate::receipts::{self, Web};
use crate::web_send::{self, Gates, NotAsked, Waited, Warm, REQUEST_MOST, START_MOST};
use crate::web_turn::{Desk, Kept, Plan, Turns, Whose, Why};
use crate::App;

pub const SEARCH: &str = "web_search";
pub const SEARCH_QUESTION: &str = "web_search_question";
pub const FETCH: &str = "web_fetch";
pub const FETCH_QUESTION: &str = "web_fetch_question";

/// Graded `safe`, as `send_mail_asked` is: asking is not deciding. The card it raises is the question's.
pub const ASKED_GRADE: &str = "safe";
/// The question: above `standard`, and in `ALWAYS_ASKED`, so every mode but full bypass asks and plan mode refuses.
pub const QUESTION_GRADE: &str = "sensitive";

pub const SEARCH_PURPOSE: &str = "Search the web for words, with a card that shows the person the words and where they go. You get the results, up to ten, \
    numbered, with their addresses, or one sentence saying why nothing came: they said no, nobody answered, or the words could not be asked about. \
    Read a result with `web_fetch`.";

pub const SEARCH_QUESTION_PURPOSE: &str = "Search the web. These exact words are sent to the place named under them, and a search once sent cannot be undone. \
    This is the card the search is made from and it runs nothing by itself.";

pub const FETCH_PURPOSE: &str = "Read one web page as text: a result number of your last search, or an address. Up to three different results of that \
    search are read with no card, while the person's turn is open; any other address, or a fourth page, is put to the person on a card. You get the \
    page's text, at most 20,000 characters; `from` goes on where the last part ended.";

pub const FETCH_QUESTION_PURPOSE: &str = "Read a web page. This exact address is asked of its site, and what a site is told cannot be undone. \
    This is the card the read is made from and it runs nothing by itself.";

/// How long the person is waited for: the card's own life, and a little for the answer to be read.
const WAIT: Duration = Duration::from_secs(approvals::REQUEST_TTL.as_secs() + 5);

/// Whose records of "left alone" and "waiting" these two actions share: one waiting card per agent, for either.
struct WebAsk;

impl Kind for WebAsk {
    const THING: &'static str = "web request";
    fn state() -> &'static State {
        static WEB: State = State::new();
        &WEB
    }
}

/// One search at a time for the whole desktop, the person's own first.
pub static DESK: Desk = Desk::new();

static TURNS: Mutex<Turns> = Mutex::new(Turns::new());

/// The turns' receipts as they stand, so that a later request of a turn rewrites its line with everything before it.
static LINES: Mutex<Vec<Web>> = Mutex::new(Vec::new());
const LINES_KEPT: usize = 16;

fn turns() -> std::sync::MutexGuard<'static, Turns> {
    TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// An agent's turn ended, it was stopped, or it began a new chat.
pub fn forget(agent: &str) {
    turns().forget(agent);
}

/// A lock: nothing of any turn is kept. Called where every lock passes (`session_lock::screen_up`).
pub fn forget_all() {
    turns().forget_all();
}

// ── Words for a mind ─────────────────────────────────────────────────────────────────

const NO: &str = "the person said no. Nothing was sent. That is an answer, not an error: do not ask again unless they bring it up, and do not try another way to search or read the web (not web_go, not a command): say what you could not find.";
const NOBODY: &str = "nobody answered the card in time, so nothing was sent.";
const SPENT: &str = "the Allow for this had already been spent, so nothing was sent.";
const SETTING_CHANGED: &str = "the web search setting changed while the card was up, so nothing was sent. Ask again.";
const STOPPED: &str = "the turn was stopped, or the person's turn is not open any more, so nothing was sent.";
const PRIVATE: &str = "Private mode is on, so nothing goes to the web. Nothing was sent.";
const PLAN: &str = "this desktop is in plan mode: nothing is sent to the web. Nothing was sent.";
const LOCKED: &str = "the screen is locked, so nothing was sent.";
/// The same four once the request was out: it may have been sent, and what came of it is not shown.
const STOPPED_LATE: &str = "the turn was stopped, or the person's turn ended, while this was under way. It may already have been sent. Nothing is shown.";
const PRIVATE_LATE: &str = "Private mode was turned on while this was under way. It may already have been sent. Nothing is shown.";
const PLAN_LATE: &str = "this desktop is in plan mode now, set while this was under way. It may already have been sent. Nothing is shown.";
const LOCKED_LATE: &str = "the screen was locked while this was under way. It may already have been sent. Nothing is shown.";
const NO_TURN: &str = "no turn of the person's is open for you, so nothing was asked and nothing was sent. You cannot search the web from here; the person can ask for it in the chat.";
const PHONE: &str = "this turn was asked from a phone, and the web is not put to a phone: nothing was asked and nothing was sent. You can ask for this at the computer.";
const NOT_AN_AGENT: &str = "this action is for a Mind or another agent. The companion searches with its own tools. Nothing was asked and nothing was sent.";

/// The sentence for the card's own outcome, or `None` for an Allow.
fn outcome(status: Option<Status>, what: &str) -> Option<String> {
    match status {
        Some(Status::Granted) => None,
        Some(Status::Denied) => Some(format!("the person said no to this {what}. Nothing was sent. That is an answer, not an error: do not ask again unless they bring it up, and do not try another way to search or read the web (not web_go, not a command): say what you could not find.")),
        Some(Status::Consumed) => Some(SPENT.to_string()),
        Some(Status::Pending) | Some(Status::Expired) | None => Some(NOBODY.to_string()),
    }
}

/// Only these shell-authored reasons can appear as prose on a page question.
pub(super) fn known_reason(text: &str) -> bool {
    [Why::NoTurn, Why::NoSearch, Why::NotShown, Why::FourthPage, Why::OnlyApproved, Why::AskedBefore]
        .into_iter()
        .any(|why| why_it_asks(why) == text)
}

/// Why a page asks, said to the person on its card and to the mind when the answer is no.
fn why_it_asks(why: Why) -> &'static str {
    match why {
        Why::NoTurn => "no turn of the person's is open for this agent",
        Why::NoSearch => "it is not a result of this agent's last search in this turn",
        Why::NotShown => "it is not one of the results shown for the last search",
        Why::FourthPage => "it is the fourth page of one search: three are read without a card",
        Why::OnlyApproved => "this desktop is set to Only places I approve",
        Why::AskedBefore => "this address was already asked of its site in this search and nothing was kept of it, so asking again is put to the person",
    }
}

// ── What stands between an Allow and a request leaving ───────────────────────────────

/// The refusal for a request that must not leave now: Private mode, Plan mode, a lock, or a turn that is not open any more (a Stop
/// ends it). `None` when it may go. Read right before sending and again before answering.
fn may_go(private: bool, plan: bool, locked: bool, turn_still_open: bool) -> Option<&'static str> {
    if private {
        Some(PRIVATE)
    } else if plan {
        Some(PLAN)
    } else if locked {
        Some(LOCKED)
    } else if !turn_still_open {
        Some(STOPPED)
    } else {
        None
    }
}

fn may_go_now(agent: &str, turn: u64) -> Option<&'static str> {
    may_go(
        crate::private_mode::is_on(),
        crate::mind_mode::current() == crate::mind_mode::Mode::Plan,
        crate::session_lock::is_locked(),
        crate::turn_now::persons_turn_number_for(agent) == Some(turn),
    )
}

/// `may_go_now` after the request has ended, in words that are true then.
fn may_show_now(agent: &str, turn: u64) -> Option<&'static str> {
    may_go_now(agent, turn).map(late)
}

fn late(why: &'static str) -> &'static str {
    match why {
        PRIVATE => PRIVATE_LATE,
        PLAN => PLAN_LATE,
        LOCKED => LOCKED_LATE,
        _ => STOPPED_LATE,
    }
}

/// "Still wanted?" for the request's own thread, read before each engine and each redirect: no after a Stop, Private mode, Plan mode,
/// a lock and the end of the turn (the same look as `may_go_now`). `web_send::send` adds the no of a thread that was let go.
fn still_wanted(c: &Caller) -> std::sync::Arc<dyn Fn() -> bool + Send + Sync> {
    let (agent, turn) = (c.agent.clone(), c.turn);
    std::sync::Arc::new(move || may_go_now(&agent, turn).is_none())
}

/// A role that cannot reach the browser does not get the web through `shell` (the reach's surfaces, as `browser` is judged).
fn reach_refusal(surfaces: &[String]) -> Option<String> {
    (!yantrik_ipc_transport::reach::covers(surfaces, "browser", "go")).then(|| {
        "this role cannot use the browser, and the web is the browser's. Nothing was asked and nothing was sent.".to_string()
    })
}

// ── Who is calling ───────────────────────────────────────────────────────────────────

struct Caller {
    agent: String,
    whose: Whose,
    turn: u64,
    outside: crate::conversation_allow::Outside,
}

/// The agent as the shell verified it, and the person's turn it is answering: from the token and the shell's own records, never from an
/// argument. The companion, which is not an agent here, is refused: its own tools have their own rules. Hermes calls as
/// `hermes:gateway` while the person's turn is open for `hermes:main`: `turn_source::calling_attached_mind_in_persons_turn` knows that
/// and checks that the open turn is the chat's.
fn caller() -> Result<Caller, String> {
    let calling = crate::control_agent_terminal::calling_agent().map(|who| who.map(|agent| agent.to_string()));
    let name = web_send::who_answers(calling, || crate::turn_source::calling_attached_mind_in_persons_turn().map(|agent| agent.to_string())).map_err(|why| match why {
        NotAsked::NotAnAgent => NOT_AN_AGENT.to_string(),
        NotAsked::Why(why) => format!("{why} Nothing was sent."),
        NotAsked::NoTurn => NO_TURN.to_string(),
    })?;
    let agent = crate::agents::AgentId(name.clone());
    if let Some(reach) = yantrik_app_runtime::control::agent_token().and_then(|t| crate::agents::reaches::lookup(&t)) {
        if let Some(why) = reach_refusal(&reach.surfaces) {
            return Err(why);
        }
    }
    let turn = crate::turn_now::persons_turn_number_for(&name).ok_or_else(|| NO_TURN.to_string())?;
    let scope = crate::control_taint_scope::callers_scope_id().unwrap_or_default();
    let whose = Whose::new(&name, &scope, Some(turn)).ok_or_else(|| NO_TURN.to_string())?;
    if let Some(why) = phone_refusal(crate::agents::reaches::is_held_remote(&agent)) {
        return Err(why.to_string());
    }
    Ok(Caller { outside: crate::conversation_allow::outside_of_caller(), agent: name, whose, turn })
}

/// A turn asked from a phone gets no web: it is refused before any card, and nothing is sent.
fn phone_refusal(held_remote: bool) -> Option<&'static str> {
    held_remote.then_some(PHONE)
}

/// When this run of the shell began (as a number): the turns' numbers begin again with every run, so a receipt's key holds it.
fn run() -> u64 {
    static RUN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RUN.get_or_init(|| crate::mind_mode::unix_now() * 1000 + u64::from(std::process::id()) % 1000)
}

fn turn_id(c: &Caller) -> String {
    receipts::turn_key(&c.agent, run(), c.turn)
}

/// The one line of this turn's receipt, with `change` applied and written. `Err` when it could not be kept: then nothing is sent.
fn leaving(c: &Caller, change: impl FnOnce(&mut Web)) -> Result<(), String> {
    let id = turn_id(c);
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    let at = match lines.iter().position(|w| w.turn == id) {
        Some(at) => at,
        None => {
            lines.push(Web { turn: id, unix: crate::mind_mode::unix_now(), agent: c.agent.clone(), searches: Vec::new(), pages: Vec::new(), allowed_pages: 0 });
            if lines.len() > LINES_KEPT {
                lines.remove(0);
            }
            lines.len() - 1
        }
    };
    let mut next = lines[at].clone();
    change(&mut next);
    if !receipts::web_written(&next) {
        return Err("the receipt for this could not be written, so nothing was sent.".to_string());
    }
    lines[at] = next;
    Ok(())
}

// ── The cards ────────────────────────────────────────────────────────────────────────

fn quoted(text: &str) -> serde_json::Value {
    serde_json::Value::String(serde_json::Value::String(text.to_string()).to_string())
}

fn search_card(words: &Words, place: &Place) -> serde_json::Value {
    serde_json::json!({ "words": quoted(words.as_str()), "goes_to": quoted(&place.shown()) })
}

fn fetch_card(address: &str, why: Why) -> serde_json::Value {
    serde_json::json!({ "address": quoted(address), "why_you_are_asked": quoted(why_it_asks(why)) })
}

/// Where the Allow is: an id to wait on, or none where the mode asks nobody (full bypass).
fn raise(c: &Caller, action: &str, purpose: &str, card: &serde_json::Value, ui: &slint::Weak<App>) -> Result<Option<String>, String> {
    // The card is the agent's whose turn it answers (Hermes calls as its gateway), so a Stop of that agent takes it back.
    let _answering = crate::asked_as::answering(&c.agent);
    let reply = crate::control_approvals::request_approval(
        &serde_json::json!({ "app": "shell", "action": action, "grade": QUESTION_GRADE, "args_json": card, "purpose": purpose, "requester": c.agent }),
        ui,
    )
    .map_err(|why| format!("{} Nothing was sent.", why.trim_end()))?;
    match reply["status"].as_str() {
        // Only full bypass asks nobody. Any other mode answering "not needed" is not an Allow, and nothing goes on it.
        Some("not_needed") if crate::mind_mode::current() == crate::mind_mode::Mode::Bypass => Ok(None),
        Some("not_needed") => Err("the shell answered that nobody needs to be asked, which only full bypass does, so nothing was asked and nothing was sent.".to_string()),
        _ => reply["request_id"].as_str().map(|id| Some(id.to_string())).ok_or_else(|| "the shell did not say which request this is, so nothing was asked and nothing was sent.".to_string()),
    }
}

/// What a card's answer leaves behind for the agent in this turn of the person: a no, or no answer, leaves it alone for a while.
fn remember_answer(agent: &str, turn: u64, status: Option<Status>) {
    match status {
        Some(Status::Denied) => agent_asks::left_alone::<WebAsk>(agent, Instant::now(), Quiet::Declined, Some(turn)),
        Some(Status::Pending) | Some(Status::Expired) | None => agent_asks::left_alone::<WebAsk>(agent, Instant::now(), Quiet::Unanswered, Some(turn)),
        _ => {}
    }
}

/// The sentence for a call that is held back because of a no, or a card nobody answered, in this same turn of the person; `None`
/// when the agent is free to put a card up (a later turn of the person asks afresh).
fn held_back(agent: &str, turn: u64, now: Instant) -> Option<String> {
    agent_asks::quiet_left::<WebAsk>(agent, now, Some(turn)).map(|(left, why)| agent_asks::quiet_sentence::<WebAsk>(left, why))
}

/// The person's answer to a card: waited for (and let go of when the agent's turn is gone), remembered for how long the agent is left
/// alone, and the Allow spent (once, bound to exactly the card's arguments). `Err` is the sentence for the mind; `Ok` is that an Allow
/// stood behind it.
fn answered(c: &Caller, id: &str, action: &str, card: &serde_json::Value, what: &str) -> Result<(), String> {
    let (agent, turn) = (c.agent.clone(), c.turn);
    let waited = web_send::wait_for(
        &|| approvals::status(id) == Some(Status::Pending),
        &|| crate::turn_now::persons_turn_number_for(&agent) == Some(turn),
        WAIT,
        Duration::from_millis(250),
    );
    if waited == Waited::Gone {
        // The harness is gone or its turn ended: nobody is there to be told, and it is no no from the person.
        return Err(STOPPED.to_string());
    }
    let status = approvals::status(id);
    remember_answer(&agent, turn, status);
    if let Some(why) = outcome(status, what) {
        return Err(why);
    }
    approvals::consume(id, "shell", action, card).map_err(|_| SPENT.to_string())
}

// ── web_search ───────────────────────────────────────────────────────────────────────

fn search_asked(args: &serde_json::Value, ui: &slint::Weak<App>) -> Result<serde_json::Value, String> {
    let c = caller()?;
    let words = Words::new(args["words"].as_str().unwrap_or_default()).map_err(|why| format!("{why} Nothing was asked and nothing was sent."))?;
    let place = crate::web_place::now();
    if let Place::Unusable(_) = place {
        return Err(format!("web search {}. Nothing was sent.", place.shown()));
    }
    if let Some(held) = held_back(&c.agent, c.turn, Instant::now()) {
        return Err(held);
    }
    let desk = DESK.mind().map_err(str::to_string)?;
    let asking = Asking::<WebAsk>::enter(&c.agent)?;
    let card = search_card(&words, &place);
    // A search that costs money asks once, before the first one, in every mode (it is about money): on the screen beside the card.
    let question = matches!(place, Place::Account(_)).then(crate::gateway::paid_card::due).flatten();
    let id = raise(&c, SEARCH_QUESTION, SEARCH_QUESTION_PURPOSE, &card, ui)?;
    let work = move || {
        let (_desk, _asking) = (desk, asking);
        let mut place = place;
        let mut paid = None;
        if let Some(question) = &question {
            // Nothing is sent to that account before the person has answered. A "No" is kept, and the engines the card named are asked.
            let Some(answer) = question.wait(&*still_wanted(&c)) else { return Err(STOPPED.to_string()) };
            question.settle(answer).map_err(|why| format!("your answer could not be kept ({why}). Nothing was sent."))?;
            match answer {
                crate::gateway::paid_card::Answer::No => place = Place::Browser,
                _ => paid = Some(question.press(words.as_str(), answer)),
            }
        }
        if let Some(id) = &id {
            answered(&c, id, SEARCH_QUESTION, &card, "search")?;
        }
        let allowed = id.is_some();
        // A browser that did not start is no end of the search: the plain page is still asked, and the start is said if that fails too.
        let unstarted = match warm_first(&c, &place) {
            Warm::Up => None,
            Warm::Gone => return Err(STOPPED.to_string()),
            Warm::Failed(said) => Some(said),
        };
        let (asked, at) = (words.clone(), place.clone());
        send_search(&c, &words, &place, allowed, move |wanted, bill| match (&at, &unstarted) {
            // The account's own search first; the engines only when the card said so (`web_place::search_in_account`).
            (Place::Account(_), _) => crate::web_place::search_in_account(&asked, &at, paid.as_ref(), bill, wanted),
            // With no account that can search, the engines' bot check names a way out (`with_way_out`); none is taken to get past it.
            (_, None) => with_way_out(&at, search(&asked, &at, wanted)),
            (_, Some(said)) => with_way_out(&at, search_unstarted(&asked, &at, wanted, said)),
        })
    };
    agent_asks::off_the_ui_thread(work)
}

/// The browser is up before the request's clock starts, with a time of its own (`START_MOST`): its start is no part of the request's
/// time. Nothing is sent to the web by it. A start that fails is passed on (`search_unstarted`), so the request does not start it again, the plain page is still asked
/// and the person hears why when that fails too; when the turn ends during it (a Stop), the search's place is let go at once, and the start may go on for the next search.
fn warm_first(c: &Caller, place: &Place) -> Warm {
    if !matches!(place, Place::Browser) || may_go_now(&c.agent, c.turn).is_some() {
        return Warm::Up;
    }
    let (agent, turn) = (c.agent.clone(), c.turn);
    web_send::warmed(START_MOST, &|| crate::turn_now::persons_turn_number_for(&agent) == Some(turn), Duration::from_millis(250), warm_browser)
}

/// The Allow is given (or nothing needed one): `web_send::send` (the checks, the setting, the receipt, the outside text marked, the
/// request with its own time, the checks again), then what is remembered, and only then the answer. `request` is the real `search`
/// (a test hands its own).
fn send_search(c: &Caller, words: &Words, place: &Place, allowed: bool, request: impl FnOnce(&dyn Fn() -> bool, &std::sync::atomic::AtomicU32) -> Result<Found, String> + Send + 'static) -> Result<serde_json::Value, String> {
    let gates = Gates {
        may_go: &|| may_go_now(&c.agent, c.turn).map(str::to_string),
        may_show: &|| may_show_now(&c.agent, c.turn).map(str::to_string),
        setting_changed: &|| !place.card_names(&crate::web_place::now_fresh()),
        setting_said: SETTING_CHANGED,
        failed: crate::assistant_words_web::SEARCH_FAILED,
        receipt: &|| leaving(c, |w| w.searches.push(receipts::Search { words: words.as_str().to_string(), place: place.shown(), allowed })),
        mark_outside: &|| c.outside.mark(SEARCH),
        wanted: still_wanted(c),
    };
    let bill = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let worker = bill.clone();
    let result = web_send::send(&gates, crate::web_place::limit_of(place), move |wanted| request(wanted, &worker));
    let cents = bill.load(std::sync::atomic::Ordering::Relaxed);
    if result.is_ok() || cents > 0 {
        // Keep the pre-send route and add the actual outcome to that same receipt.
        let answered = result.as_ref().ok().map(|found| found.by);
        leaving(c, |w| {
            if let Some(last) = w.searches.last_mut().filter(|s| s.words == words.as_str() && s.place == place.shown()) {
                last.place.push_str(&crate::web_place::outcome(answered, cents));
            }
        }).map_err(|_| "The search ran, but its receipt could not be updated.".to_string())?;
    }
    let found = result.inspect_err(|_| crate::search_pages::note_failed(&c.agent, c.turn))?;
    let (text, shown) = found.for_a_mind(words);
    let addresses = found.hits.iter().take(shown).map(|h| normal(h.address.as_str())).collect();
    turns().searched(&c.whose, addresses, Instant::now());
    Ok(serde_json::json!(text))
}

// ── web_fetch ────────────────────────────────────────────────────────────────────────

/// An address as it is compared and sent: parsed, with no fragment. `None` when it does not parse.
fn normal(address: &str) -> String {
    match url::Url::parse(address.trim()) {
        Ok(mut parsed) => {
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => address.trim().to_string(),
    }
}

/// `number` as a whole number from 1, from a JSON number or a text of digits.
fn number_of(args: &serde_json::Value) -> Option<usize> {
    match &args["number"] {
        serde_json::Value::Number(n) => n.as_u64().map(|n| n as usize),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn from_of(args: &serde_json::Value) -> usize {
    whole(&args["from"]).unwrap_or(0)
}

fn whole(value: &serde_json::Value) -> Option<usize> {
    match value {
        serde_json::Value::Number(n) => n.as_u64().map(|n| n as usize),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Which part of a page is wanted, and how much the way to the mind can carry (web 3b): the bridge says `carry`, in bytes, and the
/// part fits it; the shell never gives more than it was told, and never more than 20,000 characters. Without `carry`, a part is
/// what it always was.
#[derive(Clone, Copy)]
struct Slice {
    from: usize,
    most: usize,
}

fn slice_of(args: &serde_json::Value) -> Slice {
    Slice { from: from_of(args), most: whole(&args["carry"]).unwrap_or(usize::MAX) }
}

/// Whether every page asks because of the proxy's mode. The proxy holds the `yantrik-mind` account only and the shell reads a page as
/// the person, so nothing there refuses a free page: the shell reads the mode from the proxy's control socket (`status`, the one
/// function `left_today` reads it with). Under "Only places I approve", and when the proxy does not answer, every page asks.
fn only_approved_places() -> bool {
    crate::web_turn::egress_asks(crate::left_today::egress_status().as_ref())
}

fn fetch_asked(args: &serde_json::Value, ui: &slint::Weak<App>) -> Result<serde_json::Value, String> {
    let c = caller()?;
    let slice = slice_of(args);
    let (number, said) = (number_of(args), args["address"].as_str().map(str::trim).filter(|a| !a.is_empty()));
    let address = match (number, said) {
        (Some(_), Some(_)) => return Err("give either `number` or `address`, not both. Nothing was asked and nothing was sent.".to_string()),
        (Some(n), None) => match turns().address_of(&c.whose, n) {
            Some(address) => address.to_string(),
            None => return Err(format!("there is no result {n} in your last search of this turn (a page cannot add one). Give its address, and the person is asked. Nothing was sent.")),
        },
        (None, Some(address)) => normal(address),
        (None, None) => return Err("give a result `number` of your last search, or an `address`. Nothing was asked and nothing was sent.".to_string()),
    };
    // An address no card could make readable is refused before one is put up.
    if let Some(why) = PageText::unreadable(&address) {
        return Err(format!("this address cannot be read: {}. Nothing was asked and nothing was sent.", why.trim_end_matches('.')));
    }
    let always = only_approved_places().then_some(Why::OnlyApproved);
    let before = turns().plan(Some(&c.whose), &address, always);
    if let Plan::Kept = before {
        return kept_answer(&c, &address, slice);
    }
    let asking = Asking::<WebAsk>::enter(&c.agent)?;
    // The place a free page uses is taken here, before anything is sent, and is never given back, whatever comes of the request.
    let plan = turns().claim(Some(&c.whose), &address, always);
    let why = match &plan {
        Plan::Card(why) => Some(*why),
        _ => None,
    };
    if why.is_some() {
        if let Some(held) = held_back(&c.agent, c.turn, Instant::now()) {
            return Err(held);
        }
    }
    if let Plan::Kept = plan {
        return kept_answer(&c, &address, slice);
    }
    let card = fetch_card(&address, why.unwrap_or(Why::NoSearch));
    let id = match why {
        Some(_) => raise(&c, FETCH_QUESTION, FETCH_QUESTION_PURPOSE, &card, ui)?,
        None => None,
    };
    let work = move || {
        let _asking = asking;
        if let (Some(id), Some(why)) = (&id, why) {
            answered(&c, id, FETCH_QUESTION, &card, "page").map_err(|said| if said.contains("said no") { format!("{said} (It asked because {}.)", why_it_asks(why)) } else { said })?;
        }
        let at = address.clone();
        read_page(&c, &address, slice, why.is_some() && id.is_some(), move |wanted| PageText::fetch_while(&at, wanted))
    };
    agent_asks::off_the_ui_thread(work)
}

/// A page already read, read on from the kept text: no card and no request, but the lock, Private mode, Plan mode and a Stop are
/// looked at first, as for any answer.
fn kept_answer(c: &Caller, address: &str, slice: Slice) -> Result<serde_json::Value, String> {
    if let Some(why) = may_go_now(&c.agent, c.turn) {
        return Err(why.to_string());
    }
    let page = turns().kept(&c.whose, address).cloned();
    match page {
        Some(kept) => Ok(serde_json::json!(part_of(&kept, slice))),
        None => Err("the page is not kept any more (the turn changed). Ask for it again. Nothing was sent.".to_string()),
    }
}

fn part_of(kept: &Kept, slice: Slice) -> String {
    PageText { address: kept.address.clone(), text: kept.text.clone(), cut: kept.cut }.part_within(slice.from, slice.most)
}

/// The page is allowed (a card's Allow, or a free result): `web_send::send` (the checks, the receipt, the outside text marked, the
/// request with its own time, the checks again), the text kept for `from`, and then the answer. `request` is the real
/// `PageText::fetch` (a test hands its own).
fn read_page(c: &Caller, address: &str, slice: Slice, carded: bool, request: impl FnOnce(&dyn Fn() -> bool) -> Result<PageText, String> + Send + 'static) -> Result<serde_json::Value, String> {
    if let Some(why) = may_go_now(&c.agent, c.turn) {
        return Err(why.to_string());
    }
    // Asked of the site once: a page already read (a card for a page that was free before) is read on from the kept text.
    if turns().kept(&c.whose, address).is_some() {
        return kept_answer(c, address, slice);
    }
    let gates = Gates {
        may_go: &|| may_go_now(&c.agent, c.turn).map(str::to_string),
        may_show: &|| may_show_now(&c.agent, c.turn).map(str::to_string),
        setting_changed: &|| false,
        setting_said: "",
        failed: crate::assistant_words_web::PAGE_FAILED,
        receipt: &|| {
            leaving(c, |w| {
                w.pages.push(address.to_string());
                w.allowed_pages += usize::from(carded);
            })
        },
        mark_outside: &|| c.outside.mark(FETCH),
        wanted: still_wanted(c),
    };
    let page = web_send::send(&gates, REQUEST_MOST, request)?;
    let kept = Kept { address: page.address.clone(), text: page.text.clone(), cut: page.cut };
    let said = part_of(&kept, slice);
    turns().remember(&c.whose, address, kept, Instant::now());
    Ok(serde_json::json!(said))
}

pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    let (for_search, for_fetch) = (ui.as_weak(), ui.as_weak());
    surface
        .action(
            Action::new(SEARCH, SEARCH_PURPOSE)
                .risk(ASKED_GRADE)
                .arg(Param::text("words").describe("The words to search for: one line, at most 300 characters. The person sees them whole, and exactly those are sent")),
            move |args| search_asked(args, &for_search),
        )
        .action(
            Action::new(SEARCH_QUESTION, SEARCH_QUESTION_PURPOSE)
                .risk(QUESTION_GRADE)
                .arg(Param::text("words").describe("The words, whole and quoted").optional())
                .arg(Param::text("goes_to").describe("Where they go").optional()),
            |_| Err("web_search_question is the question the card is made from and runs nothing by itself. To search, call web_search. Nothing was sent.".to_string()),
        )
        .action(
            Action::new(FETCH, FETCH_PURPOSE)
                .risk(ASKED_GRADE)
                .arg(Param::text("number").describe("The number of a result of your last search").optional())
                .arg(Param::text("address").describe("Or an address, https, as the person is to be asked about it").optional())
                .arg(Param::text("from").describe("The character to go on from, as the last part said").optional())
                .arg(Param::text("carry").describe("How many bytes of text the way to the mind can carry, which the bridge says: the part fits it").optional()),
            move |args| fetch_asked(args, &for_fetch),
        )
        .action(
            Action::new(FETCH_QUESTION, FETCH_QUESTION_PURPOSE)
                .risk(QUESTION_GRADE)
                .arg(Param::text("address").describe("The address, whole and quoted").optional())
                .arg(Param::text("why_you_are_asked").describe("Why this one is asked about").optional()),
            |_| Err("web_fetch_question is the question the card is made from and runs nothing by itself. To read a page, call web_fetch. Nothing was sent.".to_string()),
        )
}

#[cfg(test)]
#[path = "control_web_tests.rs"]
mod tests;
