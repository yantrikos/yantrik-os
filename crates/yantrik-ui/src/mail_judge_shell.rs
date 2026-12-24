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
//! - [`on_think`]: the worker's turn. Writes what the service said to the posts and what a press said, runs
//!   `turn`, and posts what it tells (what is not yet posted is told again until the service says stored).
//! - [`withdraw`]: the switch went off; the cards of mail showing are taken away.
//! - [`pressed`]: the UI thread says what the person pressed on a card of mail; the next turn writes it down.
//!
//! **Nothing here starts a task, drafts, sends or changes a mail**, and no word of a mail is kept, logged or
//! put into an error here: what was read is held by the call that reads it and dropped there.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

use rusqlite::Connection;
use yantrik_companion::agenda::prepare::Outcome;
use yantrik_companion::mail_judge::{self, model::Candidate, Asked, Delivery, Ports, Pressed, Read, Told};
use yantrik_companion::mail_sense;
use yantrik_ipc_contracts::notifications::NOTICE_MAIL;
use yantrik_ml::{ChatMessage, GenerationConfig, LLMBackend};

use crate::ai_accounts::account::Account;
use crate::ai_accounts::consent;
use crate::wire::meeting_brief_notice::{answer_of, Answer};

const POST_TIMEOUT: Duration = Duration::from_secs(5);
const POST_ATTEMPTS: u32 = 3;
const POST_RETRY: Duration = Duration::from_secs(5);
/// What a question to the model may cost: 200 tokens and 30 s.
const ASK_TOKENS: usize = 200;
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// What the person pressed on a card of mail, until the next turn writes it down: `(card key, press)`.
static PRESSED: Mutex<Vec<(String, Pressed)>> = Mutex::new(Vec::new());
/// What the service said to the courier's posts, until the next turn writes it down: `(notice id, answer)`.
static POSTED: Mutex<Vec<(String, Delivery)>> = Mutex::new(Vec::new());
/// One courier at a time, so a summary's update never overtakes the one it replaces.
static COURIER: Mutex<()> = Mutex::new(());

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
    let Some(thread) = notice_id.strip_prefix(mail_judge::MAIL_CARD).and_then(mail_judge::thread_of) else { return };
    let how = match outcome {
        Outcome::Opened => Pressed::Opened,
        Outcome::Dismissed => Pressed::NotNow,
        Outcome::Ignored => return,
    };
    held(&PRESSED).push((thread, how));
}

/// The Think arm's call, after the mail sense's pump and only while the switch is on. Writes what the service
/// said and what was pressed, runs the judge's turn (it makes no call), and posts what it says to post, on a
/// thread of its own.
pub fn on_think(conn: &Connection, now: f64, private: bool, brain: bool) {
    // Private mode and the Brain switch hold the agenda still, as they hold the pump.
    if private || !brain {
        return;
    }
    for (id, how) in std::mem::take(&mut *held(&POSTED)) {
        mail_judge::delivered(conn, &id, how);
    }
    for (key, how) in std::mem::take(&mut *held(&PRESSED)) {
        mail_judge::pressed(conn, &key, how, now);
    }
    let told = mail_judge::turn(conn, now);
    if told.is_empty() {
        return;
    }
    let run = mail_sense::current_run();
    let spawned = std::thread::Builder::new().name("yos-mail-card".into()).spawn(move || {
        // A courier at work: what it cannot carry is told again by the next turn, until it is posted.
        let Some(_one) = courier() else { return };
        for t in &told {
            if !still(run) {
                return;
            }
            if let Some(how) = post(t, run) {
                held(&POSTED).push((t.id().to_string(), how));
            }
        }
    });
    if spawned.is_err() {
        tracing::debug!("could not start the mail card's courier");
    }
}

fn courier() -> Option<std::sync::MutexGuard<'static, ()>> {
    match COURIER.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The switch is on and this is still the run that told it. After the switch goes off nothing more is posted.
fn still(run: u64) -> bool {
    mail_sense::current_run() == run && crate::control_mail_sense::mirror() == crate::control_mail_sense::Switch::On
}

fn params(t: &Told) -> serde_json::Value {
    match t {
        Told::Card { id: _, supersedes, thread, n, title, why, interrupt, .. } => {
            serde_json::json!({ "kind": "card", "thread": thread, "n": n, "supersedes": supersedes, "title": title, "why": why, "interrupt": interrupt })
        }
        Told::More { id, supersedes, title, body } => serde_json::json!({ "kind": "more", "id": id, "supersedes": supersedes, "title": title, "body": body }),
    }
}

/// What the service said, when it said it for good: stored (or already held) or refused. `None`: it was not
/// reached, or was busy, or the switch went off; the card is not posted yet and is told again.
fn post(t: &Told, run: u64) -> Option<Delivery> {
    for attempt in 0..POST_ATTEMPTS {
        if !still(run) {
            return None;
        }
        match answer_of(&crate::notice_desk::call(NOTICE_MAIL, params(t), POST_TIMEOUT)) {
            Answer::Done => return Some(Delivery::Stored),
            Answer::Refused => {
                tracing::warn!("the notifications service refused a card of mail");
                return Some(Delivery::Refused);
            }
            Answer::Later if attempt + 1 < POST_ATTEMPTS => std::thread::sleep(POST_RETRY),
            Answer::Later => {}
        }
    }
    None
}

/// The switch went off: take the cards of mail that are showing away with the notes from unseen mail. A few
/// tries, on a thread of its own; the service may be down, and then there is nothing showing that it could take.
pub(crate) fn withdraw() {
    let _ = std::thread::Builder::new().name("yos-mail-card".into()).spawn(|| {
        for _ in 0..POST_ATTEMPTS {
            let said = crate::notice_desk::call(NOTICE_MAIL, serde_json::json!({ "kind": "withdraw" }), POST_TIMEOUT);
            if said.is_ok() {
                return;
            }
            std::thread::sleep(POST_RETRY);
        }
        tracing::warn!("the cards of mail were not taken away");
    });
}
