//! What the default Mind does on this machine after its setup: look at whether it can answer
//! ([`settle`], which only reads what the machine says and writes what
//! [`crate::default_mind_settle::decide`] decided) and be given the person's model ([`wire_with_retry`],
//! [`wire_again`]). The rule is `default_mind`'s and `default_mind_settle`'s.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use crate::default_mind::{home, keep_record, load_record, proven_marker, read_record, record_path, which, MIND};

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
        Ok(wired) => tracing::info!(?wired, "the default mind was given the person's model at the start"),
        Err(e) => tracing::info!(error = %e, "the default mind was not given a model at the start; the next start tries again"),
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

/// What the first request of the Mind a new person gets finds at the account that would answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fits {
    Yes,
    No,
    /// The account was asked and did not answer.
    NotKnown,
}

fn route_for_its_size(fits: Fits) -> crate::default_mind_settle::Route {
    use crate::default_mind_settle::Route;
    match fits {
        Fits::Yes => Route::Takes,
        Fits::No => Route::Refused { code: "pick_too_small".into(), message: String::new() },
        Fits::NotKnown => Route::NotKnown,
    }
}

/// A key somebody typed in says nothing of its plan, so an account on the internet whose limit is not known is asked with one
/// token: a new person's Groq key took 8,000 a minute, and the Mind's first request was refused (27 December). Only for a Mind
/// that is about to take over; what the account says is kept for a day (`gateway::windows`).
fn room_for_the_mind(target: &yantrik_gateway::Target) -> Fits {
    use crate::gateway::accounts::{learn_minute, room_of};
    use crate::wire::provider_models::KeyCheck;
    let need = crate::harness_request::request_need(MIND);
    let mut room = room_of(&target.account, &target.model);
    if need > 0 && room.per_minute.is_none() && !target.local {
        match asked(target) {
            Some((KeyCheck::Works, None)) => {} // it answers and states no limit: nothing is held against it
            Some((KeyCheck::Works, Some(minute))) => {
                learn_minute(&target.account, &target.model, minute);
                room.per_minute = Some(minute);
            }
            Some(_) => return Fits::NotKnown,
            None => {} // not one of the saved providers (a subscription, a tier): it is known by other means
        }
    }
    if crate::harness_request::too_small(need, &room) { Fits::No } else { Fits::Yes }
}

/// The smallest request there is, to the account itself, and what its answer said it takes a minute.
fn asked(target: &yantrik_gateway::Target) -> Option<(crate::wire::provider_models::KeyCheck, Option<u64>)> {
    let account = crate::ai_accounts::accounts().into_iter().find(|a| a.id == target.account)?;
    let entry = crate::wire::settings::ProviderStore::load().entries.into_iter().find(|e| account.entry.as_deref() == Some(e.id.as_str()))?;
    let key = match entry.resolve_key() {
        Ok(key) => key.unwrap_or_default(),
        Err(_) => return Some((crate::wire::provider_models::KeyCheck::Refused, None)), // no key to ask with now
    };
    Some(crate::wire::provider_models::check_key_and_minute(&account.base_url, &key, &target.model))
}

/// One look at a time: it reads the record and writes it back.
static SETTLING: Mutex<()> = Mutex::new(());

/// Look at whether the default Mind can answer, say on its row why not, and let it take over when it
/// can ([`crate::default_mind_settle::decide`]; this reads what the machine says and writes what it
/// decided). Asked when the shell starts, when the accounts have been read, after the sharing step of
/// the first run, after a change of sharing or of the picked model, and after the Mind's setup. It
/// can wait on files and the gateway's routing, so never on the UI thread: [`settle_soon`].
pub fn settle() {
    use crate::default_mind_settle::{decide, decided_from_now_on, File, Route, Say, Seen};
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
    if let (true, Ok(r)) = (crate::default_mind_settle::about_to_answer(&seen), &routed) {
        // Somebody who chose another mind is not handed over, so their account is not asked either.
        let chosen = crate::wire::settings::chosen_mind();
        let fits = if chosen.is_empty() || chosen == MIND { room_for_the_mind(&r.target) } else { Fits::NotKnown };
        seen.route = route_for_its_size(fits);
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
        tracing::info!(answered = verdict.answered, "the default mind");
    }
}

/// [`settle`], on a thread of its own.
pub fn settle_soon() {
    if let Err(e) = std::thread::Builder::new().name("settle-mind".into()).spawn(settle) {
        tracing::warn!(error = %e, "no thread to look at the default mind");
    }
}
