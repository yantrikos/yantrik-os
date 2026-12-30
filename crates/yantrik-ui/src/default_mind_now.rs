//! What the default Mind does on this machine after its setup: look at whether it can answer
//! ([`settle`], which only reads what the machine says and writes what
//! [`crate::default_mind_settle::decide`] decided) and be given the person's model ([`wire_with_retry`],
//! [`wire_again`]). The rule is `default_mind`'s and `default_mind_settle`'s.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::default_mind::{home, keep_record, load_record, proven_marker, read_record, record_path, which, MIND};
use crate::default_mind_settle::Route;
use crate::provider_vault::KeyError;
use crate::wire::provider_models::{Asked, KeyCheck};

/// How long the Mind's wiring is tried, and how often: the front may attach before the engine has
/// opened the memory socket the provider is posted to.
const WIRING_FOR: Duration = Duration::from_secs(30);
const WIRING_EVERY: Duration = Duration::from_secs(3);

/// The Mind's model step, tried again for [`WIRING_FOR`] when it fails: [`crate::wire::harness_provider::wire_installed`]
/// at an install, where the engine may not have opened its socket yet.
pub fn wire_with_retry() -> Result<crate::provider_handoff::Wired, String> {
    crate::default_mind_settle::keep_trying(WIRING_FOR, WIRING_EVERY, || crate::wire::harness_provider::wire_installed(MIND), std::thread::sleep)
}

/// At a start of the shell: a default Mind the desktop set up that is not on the person's model yet
/// (the engine was not up at its install, or the shell ended before) is given it, as at an install.
/// Only one that has no provider (`needs_model`) is written to, and one the person gave its own models
/// or a provider of their own is left alone; an attached Mind that has a provider is not "not ready",
/// it is done. Quiet when there is nothing to do; the next start tries again.
pub(crate) fn wire_again(home: &Path) {
    let record = load_record(&record_path(home));
    if record.default != MIND
        || !proven_marker(home, MIND).exists()
        || crate::provider_handoff::uses_gateway(home, MIND)
        || crate::provider_handoff::uses_own_models(home, MIND)
    {
        return;
    }
    let tried = crate::default_mind_settle::keep_trying(
        WIRING_FOR,
        WIRING_EVERY,
        || match crate::wire::harness_provider::wire_installed(MIND) {
            Ok(crate::provider_handoff::Wired::AsksFirst) => Err("the Mind has not said that it needs a model".to_string()),
            Ok(wired) => Ok(wired),
            Err(e) => Err(e),
        },
        std::thread::sleep,
    );
    match tried {
        Ok(wired) => tracing::info!(wired_kind = ?wired, "the default mind was given the person's model at the start"),
        Err(e) => tracing::info!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "the default mind was not given a model at the start; the next start tries again"),
    }
}

/// Whether "sharing is off" is the person's answer, and so may be said.
fn sharing_was_asked() -> bool {
    use crate::ai_accounts::consent;
    consent::was_asked(&consent::load(&consent::path()))
}

/// The model a call really reaches, `<account>/<model>`: the private lane's when personal things stay on this computer, whatever
/// was picked.
fn answering(routed: &yantrik_gateway::server::Routed) -> String {
    format!("{}/{}", routed.target.account, routed.target.model)
}

/// Whether the account that would answer takes the first request of the Mind a new person gets. A key somebody typed in says
/// nothing of its plan, so an account on the internet whose limit is not known is asked with the smallest request: a new
/// person's Groq key took 8,000 a minute, and the Mind's first request was refused (27 December). What it says is kept for a day
/// (`gateway::windows`).
fn route_for_its_size(target: &yantrik_gateway::Target) -> Route {
    use crate::gateway::accounts::{learn_minute, room_of};
    let need = crate::harness_request::request_need(MIND);
    let room = room_of(&target.account, &target.model);
    let said = (need > 0 && room.per_minute.is_none() && !target.local).then(|| ask(target)).flatten();
    if let Some(minute) = said.as_ref().and_then(|s| s.as_ref().ok()).and_then(|a| a.minute) {
        learn_minute(&target.account, &target.model, minute);
    }
    judge(need, room, said)
}

/// The rule, over what is known of the account and what it said when it was asked (`None`: it was not; `Err`: its key could not
/// be read).
fn judge(need: u64, mut room: yantrik_gateway::Room, said: Option<Result<Asked, KeyError>>) -> Route {
    let refused = |code: &str, message: &str| Route::Refused { code: code.into(), message: message.into() };
    match said {
        // Shut since a start with the disk's password, or not up yet: it opens with the next unlock, and that looks again.
        Some(Err(KeyError::Locked | KeyError::Unavailable)) => return Route::NotKnown,
        Some(Err(KeyError::Missing)) => return refused("key_missing", "its key is no longer in the credential vault"),
        Some(Ok(Asked { check: KeyCheck::Refused, .. })) => return refused("key_refused", "its key was refused"),
        Some(Ok(Asked { answered: false, .. })) => return refused(NOT_REACHED, "it could not be reached"),
        // Any other answer is one, also "I do not take so small a request": what it states counts, and nothing else is held against it.
        Some(Ok(Asked { minute, .. })) => {
            room.per_minute = minute.filter(|m| *m >= crate::gateway::accounts::LEAST_MINUTE).or(room.per_minute);
        }
        None => {}
    }
    if crate::harness_request::too_small(need, &room) { refused("pick_too_small", "") } else { Route::Takes }
}

const NOT_REACHED: &str = "not_reached";

/// Asked of the account itself, with its own key. `None`: not one of the saved providers (a subscription, a tier), whose limits
/// are known by other means.
fn ask(target: &yantrik_gateway::Target) -> Option<Result<Asked, KeyError>> {
    let account = crate::ai_accounts::accounts().into_iter().find(|a| a.id == target.account)?;
    let entry = crate::wire::settings::ProviderStore::load().entries.into_iter().find(|e| account.entry.as_deref() == Some(e.id.as_str()))?;
    Some(entry.resolve_key().map(|key| {
        crate::wire::provider_models::ask_account(&account.base_url, key.as_deref().unwrap_or_default(), &target.model)
    }))
}

/// A laptop whose Wi-Fi joins after the unlock: looked at again a minute later, ten times at most in this run of the shell.
fn look_again() {
    static LEFT: AtomicU32 = AtomicU32::new(10);
    // One waits at a time, however many looks found nobody: ten minutes are ten minutes.
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::SeqCst) {
        return;
    }
    if LEFT.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
        let waits = std::thread::Builder::new().name("settle-mind-again".into()).spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            WAITING.store(false, Ordering::SeqCst);
            settle();
        });
        if waits.is_err() {
            WAITING.store(false, Ordering::SeqCst);
        }
    }
}

/// One look at a time: it reads the record and writes it back.
static SETTLING: Mutex<()> = Mutex::new(());

/// Look at whether the default Mind can answer, say on its row why not, and let it take over when it
/// can ([`crate::default_mind_settle::decide`]; this reads what the machine says and writes what it
/// decided). Asked when the shell starts, when the accounts have been read, after the sharing step of
/// the first run, after a change of sharing or of the picked model, and after the Mind's setup. It
/// can wait on files and the gateway's routing, so never on the UI thread: [`settle_soon`].
pub fn settle() {
    use crate::default_mind_settle::{decide, decided_from_now_on, File, Say, Seen};
    let _one = SETTLING.lock().unwrap_or_else(|e| e.into_inner());
    let home = home();
    let path = record_path(&home);
    let file = match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::Missing,
        _ => match read_record(&path) {
            Some(_) => File::Read,
            None => File::Unreadable,
        },
    };
    let mut record = load_record(&path);
    let routed = crate::gateway::route_for(MIND, yantrik_gateway::PICKED);
    let route = match &routed {
        // The shell starts locked and the accounts are read after the unlock: until then a refusal
        // says nothing of the model. Private mode pauses every call, whichever model it is.
        _ if !crate::ai_accounts::read() => Route::NotKnown,
        Err(r) if r.code == "private_mode" => Route::NotKnown,
        // The model asks first (#1938): the person's next message raises the question. Not a refusal.
        Err(r) if r.code == yantrik_gateway::policy::NOT_ASKED_YET => Route::NotKnown,
        Ok(r) if r.unasked => Route::NotKnown,
        // The first run asks about sharing after the Mind's setup began: until then nobody turned it off.
        Err(r) if r.code == "private_context_not_shared" && !sharing_was_asked() => Route::NotKnown,
        Err(r) => Route::Refused { code: r.code.to_string(), message: r.message.clone() },
        Ok(_) => Route::Takes,
    };
    let takes_tools = routed.as_ref().ok().and_then(|r| crate::ai_accounts::catalogue().find(&answering(r)).map(|m| m.caps.tools));
    let mut seen = Seen {
        default_is_mind: which() == MIND,
        installed: proven_marker(&home, MIND).exists(),
        file,
        decided_mind: record.default == MIND,
        answered: record.answered,
        picked: !crate::picker::choices::load(&crate::picker::choices::path()).model.is_empty(),
        wired: crate::provider_handoff::uses_gateway(&home, MIND),
        route,
        takes_tools,
    };
    // The gateway holds the Mind to no size (`harness_request::held_need`), so the default looks here, before it takes over.
    // Not for somebody who chose a mind: nobody is handed over then, and their account is not asked.
    if let (true, true, Ok(r)) = (crate::wire::settings::chosen_mind().is_empty(), crate::default_mind_settle::about_to_answer(&seen), &routed) {
        seen.route = route_for_its_size(&r.target);
        if matches!(&seen.route, Route::Refused { code, .. } if code == NOT_REACHED) {
            look_again();
        }
    }
    let verdict = decide(&seen);
    match &verdict.say {
        Say::Keep => {}
        Say::Nothing => crate::harness_install::unsay(MIND),
        Say::Why(why) => crate::harness_install::say(MIND, why),
    }
    if record.answered != verdict.answered {
        record.answered = verdict.answered;
        record.default = decided_from_now_on(&record.default, file, &verdict, MIND);
        keep_record(&path, &record);
        tracing::info!(state = verdict.answered, "the default mind");
    }
}

/// [`settle`], on a thread of its own.
pub fn settle_soon() {
    if let Err(e) = std::thread::Builder::new().name("settle-mind".into()).spawn(settle) {
        tracing::warn!(error = %e, "no thread to look at the default mind");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_gateway::Room;

    fn said(check: KeyCheck, answered: bool, minute: Option<u64>) -> Option<Result<Asked, KeyError>> {
        Some(Ok(Asked { check, answered, minute }))
    }

    #[test]
    fn every_way_an_account_can_answer_the_question() {
        let odd = || KeyCheck::Unconfirmed("The provider answered a test request with HTTP 400".into());
        let minute = |n| Room { per_minute: Some(n), ..Room::default() };
        for (room, answer, want, why) in [
            (minute(8_000), None, Err("pick_too_small"), "known, and too little"),
            (minute(30_000), None, Ok(()), "known, and enough"),
            (Room::default(), None, Ok(()), "a subscription or a model at home: not asked, nothing held against it"),
            (Room { context: Some(8_192), ..Room::default() }, None, Err("pick_too_small"), "a small window at home"),
            (Room::default(), said(KeyCheck::Works, true, Some(8_000)), Err("pick_too_small"), "a free Groq key"),
            (Room::default(), said(KeyCheck::Works, true, None), Ok(()), "it states no limit"),
            (Room::default(), said(odd(), true, None), Ok(()), "it refuses only so small a request"),
            (Room::default(), said(odd(), true, Some(500_000)), Ok(()), "the same, with its limit"),
            (Room::default(), said(odd(), true, Some(8_000)), Err("pick_too_small"), "the same, and too little"),
            (Room::default(), said(KeyCheck::Works, true, Some(0)), Ok(()), "a 0 is no limit"),
            (Room::default(), said(KeyCheck::Refused, true, None), Err("key_refused"), "the key is wrong"),
            (Room::default(), said(odd(), false, None), Err(NOT_REACHED), "no connection"),
            (Room::default(), Some(Err(KeyError::Missing)), Err("key_missing"), "the key is gone"),
            (Room::default(), Some(Err(KeyError::Locked)), Err("not known"), "the vault is shut: nothing is said of the model"),
            (Room::default(), Some(Err(KeyError::Unavailable)), Err("not known"), "the vault is not up yet"),
        ] {
            let got = match judge(9_000, room, answer) {
                Route::Takes => Ok(()),
                Route::Refused { code, .. } => Err(code),
                Route::NotKnown => Err("not known".to_string()),
            };
            assert_eq!(got, want.map_err(str::to_string), "{why}");
        }
    }

    /// Each refusal is a sentence on the row, so an older one never stays there untrue.
    #[test]
    fn what_the_account_said_stands_on_the_row() {
        let Route::Refused { code, message } = judge(9_000, Room::default(), said(KeyCheck::Refused, true, None)) else { panic!() };
        let row = crate::default_mind_settle::why_not_answering(true, true, &Err((code, message))).unwrap();
        assert_eq!(row, "Yantrik Mind is set up but your model does not answer: its key was refused");
    }
}
