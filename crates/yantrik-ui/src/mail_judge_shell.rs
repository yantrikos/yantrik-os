//! The shell's side of the mail judge (#1828, slice I2): thin on purpose. Every decision is in
//! `yantrik_companion::mail_judge` (the loop, the limits, which model may read) and in the notifications
//! service (the card); this file only carries them to the things that live here: the person's accounts, the
//! gateway, the clock thread and the service's socket.
//!
//! - [`Judge`]: the clock thread's [`Ports`], after a sync. It asks the switch, Private mode and the lock
//!   before each step, reads a mail through the mail service, and asks one model at home through the
//!   gateway, with the companion's own token, marked self-started and home only, no tools, temperature 0, at
//!   most 200 tokens, 30 s, and quiet about the body of any error. The model is chosen at the moment of
//!   asking ([`reader`]), and the gateway holds the same rule.
//! - [`on_think`]: the worker's turn. Writes what a press said, runs `turn` (it makes no call) and has the service show what is wanted: one call, the whole set, if the service has not confirmed it.
//! - [`off_turn`]: with the switch off, the empty set is sent until the service confirms it.
//! - [`pressed`]: the UI thread says what the person pressed on a card of mail, or on the summary; the next turn
//!   writes it down.
//!
//! **Nothing here starts a task, drafts, sends or changes a mail**, and no word of a mail is kept, logged or
//! put into an error here: what was read is held by the call that reads it and dropped there.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

use rusqlite::Connection;
use yantrik_companion::agenda::prepare::Outcome;
use yantrik_companion::mail_judge::{self, model::Candidate, Asked, Courier, Owed, Ports, Pressed, Read};
use yantrik_companion::mail_sense;
use yantrik_ipc_contracts::notifications::NOTICE_MAIL;
use yantrik_ml::{ChatMessage, GenerationConfig, LLMBackend};

use crate::ai_accounts::account::Account;
use crate::ai_accounts::consent;

const POST_TIMEOUT: Duration = Duration::from_secs(5);
/// What a question to the model may cost: 200 tokens and 30 s.
const ASK_TOKENS: usize = 200;
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// What the person pressed, until the next turn writes it down.
enum Press {
    /// A card: its key and the button.
    Card(String, Pressed),
    /// The summary's button: its rev. It settles the mails the summary of that rev counted.
    Summary(String),
}

static PRESSED: Mutex<Vec<Press>> = Mutex::new(Vec::new());
/// The note that cards of mail may be showing could not be written: no card is asked for, and Settings says so.
static UNWRITABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the shell could not write the note for the cards of mail (the row in Settings says so).
pub fn cards_unwritable() -> bool {
    UNWRITABLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The switch's own generation, from its state file: it counts the Offs, and a restart does not change it.
/// `None` when the file cannot be read: nothing is sent then.
fn generation() -> Option<u64> {
    crate::control_mail_sense::machine().state().map(|s| s.generation)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
/// What the service last confirmed it holds (see `mail_judge::sync`): `None` after every start.
static COURIER: Mutex<Courier> = Mutex::new(Courier::new());
/// One send at a time, so a set never overtakes the one before it.
static SENDING: Mutex<()> = Mutex::new(());

fn held<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- which model may read -----------------------------------------------------------------------------

/// `<account>/<model>` as the pure rule wants it: where the account is, and whether the model forwards.
fn candidate(name: &str, accounts: &[Account]) -> Option<Candidate> {
    let (account, model) = name.split_once('/')?;
    let account = accounts.iter().find(|a| a.id == account)?;
    let provider = crate::runs_on::identity::from_url(&account.base_url);
    Some(Candidate {
        name: name.to_string(),
        account_local: account.local,
        forwards_elsewhere: crate::runs_on::forwards_elsewhere(&provider, &account.provider_type, Some(model)).is_some(),
    })
}

/// The one model that may read mail now, or none: the private lane if one is set, else the companion's picked
/// model, and only at home (`mail_judge::model::reader`). No cloud model reads mail here.
fn reader() -> Option<String> {
    let accounts = crate::ai_accounts::accounts();
    let lane = consent::lane(&consent::load(&consent::path()), &accounts).and_then(|name| candidate(&name, &accounts));
    let picked = crate::gateway::route_for(crate::wire::harness::BUILTIN_ID, yantrik_gateway::PICKED).ok().and_then(|r| candidate(&r.asked, &accounts));
    mail_judge::model::reader(lane.as_ref(), picked.as_ref())
}

// ---- the clock thread's half --------------------------------------------------------------------------

/// The judge's door to the shell, for one pass in run `run`.
pub(crate) struct Judge {
    pub run: u64,
}

impl Ports for Judge {
    fn may(&self) -> bool {
        mail_sense::current_run() == self.run
            && crate::control_mail_sense::mirror() == crate::control_mail_sense::Switch::On
            && !crate::private_mode::is_on()
            && !crate::session_lock::is_locked()
            && crate::agenda_tick::brain_on()
    }

    fn model(&self) -> bool {
        // Without the companion's own token on the gateway there is no way to ask by name.
        crate::provider_handoff::companion::companion_on_gateway(&crate::wire::harness_provider::home_dir()) && reader().is_some()
    }

    fn text(&self, identity: &str) -> Read {
        mail_sense::text_for_judge(identity)
    }

    fn ask(&self, question: &str) -> Asked {
        // Chosen now, not when the pass began: the account may have been changed or removed since.
        let Some(name) = reader() else { return Asked::NoModel };
        let Some((base_url, _, token)) = crate::provider_handoff::companion::read(&crate::wire::harness_provider::home_dir()) else { return Asked::NoModel };
        let cut = yantrik_ml::new_cut_flag();
        // Home only: the gateway sends it to this model if that is at home, and refuses otherwise. Quiet about
        // bodies: a server that sends its input back in an error must not put a mail in a log.
        let llm = yantrik_ml::ApiLLM::new(base_url, Some(token), name).for_gateway().home_only().quiet_about_bodies().with_cut(cut.clone());
        // 30 s, and no longer: the call is cut when the time is up.
        let (done, waiting) = mpsc::channel::<()>();
        let timer = cut.clone();
        let watchdog = std::thread::Builder::new().name("yos-mail-ask".into()).spawn(move || {
            if matches!(waiting.recv_timeout(ASK_TIMEOUT), Err(RecvTimeoutError::Timeout)) {
                timer.cut();
            }
        });
        // The companion's own, so the gateway keeps it behind what the person asks for.
        let _mark = yantrik_ml::asked::self_started();
        let config = GenerationConfig { max_tokens: ASK_TOKENS, temperature: 0.0, ..Default::default() };
        // No tools. What the call says is dropped here: only the answer's words go back to be read.
        let said = llm.chat(&[ChatMessage::user(question)], &config, None).map(|r| r.text.clone());
        drop(done);
        drop(watchdog);
        match said {
            Ok(text) => Asked::Said(text),
            Err(_) => Asked::Failed,
        }
    }
}

/// The clock's turn after a sync that read: what is listed is read, and what was judged is kept for the worker.
pub(crate) fn work(run: u64) {
    mail_judge::work_for(&mail_judge::MEMORY, run, &Judge { run });
}

// ---- the worker's half --------------------------------------------------------------------------------

/// The person pressed a button on a card (from the UI thread). Anything but a card of mail is not ours: the
/// caller has checked it is the desktop's own (a mind's notice cannot wear a mail id, the store refuses it).
pub fn pressed(notice_id: &str, outcome: Outcome) {
    if matches!(outcome, Outcome::Ignored) {
        return;
    }
    if let Some(rev) = notice_id.strip_prefix(mail_judge::MAIL_SUMMARY).filter(|r| !r.is_empty() && r.len() <= 16 && r.bytes().all(|b| b.is_ascii_hexdigit())) {
        held(&PRESSED).push(Press::Summary(rev.to_string()));
        return;
    }
    let Some(thread) = notice_id.strip_prefix(mail_judge::MAIL_CARD).and_then(mail_judge::thread_of) else { return };
    let how = if matches!(outcome, Outcome::Opened) { Pressed::Opened } else { Pressed::NotNow };
    held(&PRESSED).push(Press::Card(thread, how));
}

/// The Think arm's call, after the mail sense's pump and only while the switch is on. Writes what was pressed,
/// runs the judge's turn (it makes no call), and asks the service to show what is wanted, if it has not
/// confirmed that already. Everything it decides is in `mail_judge`.
pub fn on_think(conn: &Connection, now: f64, private: bool, brain: bool) {
    // Private mode and the Brain switch hold the agenda still, as they hold the pump.
    if private || !brain {
        return;
    }
    let Some(generation) = generation() else { return };
    let swept = held(&COURIER).swept().to_vec();
    for press in std::mem::take(&mut *held(&PRESSED)) {
        match press {
            Press::Card(key, how) => drop(mail_judge::pressed(conn, &key, how, now)),
            Press::Summary(rev) => {
                let ask = mail_judge::Ask { generation, no_model: mail_judge::MEMORY.no_model(), swept: &swept };
                drop(mail_judge::pressed_summary(conn, &rev, now, &ask));
            }
        }
    }
    // A turn that could not read the agenda says nothing: nothing is sent and nothing is confirmed.
    let Some(wanted) = mail_judge::turn(conn, now, generation, &swept) else { return };
    send(wanted, generation);
}

/// With the switch off, the empty set is sent after every Off and once at every start, with or without the
/// marker, until the service confirms it: the cards of mail are taken away, also after a restart or a service
/// that was down.
pub fn off_turn() {
    if crate::control_mail_sense::mirror() != crate::control_mail_sense::Switch::Off {
        return;
    }
    let Some(generation) = generation() else { return };
    send(mail_judge::Wanted::default(), generation);
}

/// The switch went off: what the service last confirmed is no longer known to be true.
pub(crate) fn forgot() {
    held(&COURIER).forget();
}

fn owed() -> Owed {
    Owed::beside(&crate::wire::settings::mail_sense_state_path())
}

/// One send at a time, on a thread of its own. What the service has not confirmed is sent again at the next
/// turn: nothing is queued here.
fn send(wanted: mail_judge::Wanted, generation: u64) {
    let spawned = std::thread::Builder::new().name("yos-mail-card".into()).spawn(move || {
        let Some(_one) = courier() else { return };
        let mut known = held(&COURIER);
        if !known.due(&wanted) {
            return;
        }
        let on = crate::control_mail_sense::mirror() == crate::control_mail_sense::Switch::On;
        let empty = wanted.cards.is_empty() && wanted.more.is_none();
        // A card is asked for only while the switch is on, and once the marker that cards may be showing is written.
        if !empty {
            if !on {
                return;
            }
            let wrote = owed().mark();
            UNWRITABLE.store(!wrote, std::sync::atomic::Ordering::Relaxed);
            if !wrote {
                return;
            }
        }
        let order = known.order(generation, now_ms());
        let reply = crate::notice_desk::call(NOTICE_MAIL, mail_judge::sync::params(&wanted, order), POST_TIMEOUT);
        if known.answered(&wanted, &reply) && empty && !on {
            owed().settle();
            UNWRITABLE.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    });
    if spawned.is_err() {
        tracing::debug!("could not start the mail card's courier");
    }
}

fn courier() -> Option<std::sync::MutexGuard<'static, ()>> {
    match SENDING.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}
