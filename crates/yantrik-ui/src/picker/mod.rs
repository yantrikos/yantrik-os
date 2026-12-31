//! The one picker for every mind (#673): [Mind ▾] [Model ▾] [Effort ▾] [📎] in the Lens composer
//! and the mind panel's header (crates/yantrik-ui-kit/slint/model_picker.slint), and what it sends
//! with each message as turn options.
//!
//! - `choices`: the model and effort per mind, and the recent models, kept across restarts.
//! - `menu`: the menus' rows, the reasons a model cannot be used, the search (pure).
//! - `attach`: files handed over, with their provenance.
//! - `status`: "answering · <Account> · <model>" only after a real call or a probe (pure); the model
//!   it names is `answering`'s, never the stored pick.
//! - `probe`: the ask of a model's account that moves a status on from "checking".
//!
//! The choice is per mind and travels with every message, so a harness may take a different
//! model each turn; picking another before sending is how one message goes to another model.

pub mod attach;
pub mod blocked;
pub mod choices;
pub(crate) mod choose;
mod decision;
#[cfg(test)]
mod tests_2107;
pub mod menu;
pub(crate) mod probe;
pub(crate) use probe::{keep_probes_of, probe_outcome};
#[cfg(test)]
pub(crate) use probe::probe_for_test;
pub mod status;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_blocked;
#[cfg(test)]
mod tests_gone;
#[cfg(test)]
mod tests_small;

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use yantrik_harness::protocol::{Attachment, TurnOptions};

use crate::ai_accounts;
use crate::app_context::AppContext;
use crate::bridge::CompanionBridge;
use crate::streaming::Speaker;
use crate::{App, PickerFile, PickerMind, PickerModel, PickerState};
use choices::Choices;
use menu::MindSeen;
use status::Fix;

static CHOICES: LazyLock<Mutex<Choices>> = LazyLock::new(|| Mutex::new(choices::load(&choices::path())));
static QUERY: Mutex<String> = Mutex::new(String::new());
static FILES: Mutex<Vec<Attachment>> = Mutex::new(Vec::new());
static BROWSE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Settings, and the two sections the picker's fixes open.
const SETTINGS_SCREEN: i32 = 7;
const AI_SECTION: i32 = 1;
const HARNESSES_SECTION: i32 = 8;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// What the person picked for a mind.
pub fn choice_of(mind: &str) -> choices::MindChoice {
    lock(&CHOICES).of(mind)
}

/// The model the person picked for a mind, as stored: what it asks for, not what answers (that is
/// `answering::answering`'s to say, so a pick that has gone is never shown as the model in use).
pub fn remembered_model(mind: &str) -> Option<String> {
    Some(lock(&CHOICES).of(mind).model).filter(|m| !m.is_empty())
}

/// The default pick: the one model every mind follows unless it was given its own.
pub fn default_model() -> Option<String> {
    Some(lock(&CHOICES).model.clone()).filter(|m| !m.is_empty())
}

/// Pick `model` (`<account>/<model>`) for every mind at once, as the picker does: what onboarding's
/// AI step calls once the person chose a provider and a model. Kept across restarts.
pub fn pick_for_every_mind(model: &str) -> Result<(), String> {
    let mut c = lock(&CHOICES);
    c.pick_model("", model);
    choices::save(&choices::path(), &c)?;
    drop(c);
    std::thread::spawn(crate::wire::harness_provider::pick_changed);
    Ok(())
}

/// Pick `model` (`<account>/<model>`) for `mind` alone, kept across restarts: the one place a
/// mind's own model is chosen, for the panel and for the `set_harness_llm` action. `describe shell` and
/// the panel both read it back through `answering`, so they say the same model.
pub fn pick_for_mind(mind: &str, model: &str) -> Result<(), String> {
    let mut c = lock(&CHOICES);
    c.pick_model_for(mind, model);
    choices::save(&choices::path(), &c)?;
    drop(c);
    std::thread::spawn(crate::wire::harness_provider::pick_changed);
    Ok(())
}

/// What the built-in companion runs on, from the same resolution the chat composer's line and
/// the AI page use (`runs_on`, over `ai_status`'s companion): "" when nothing is set up.
fn companion_runs_on() -> String {
    crate::wire::runs_on_card::current()
        .into_iter()
        .find(|r| r.builtin)
        .filter(|r| r.set_in != crate::runs_on::SetIn::Nowhere || r.backend != crate::runs_on::Backend::Api)
        .map(|r| r.runs_on())
        .unwrap_or_default()
}

/// Every mind the menu knows: the attached ones from the host, the rest from the Harnesses list.
/// `(id, name)` of the minds that answer from Yantrik models: the ones a spent day is switched for.
pub(crate) fn minds_on_gateway() -> Vec<(String, String)> {
    minds_seen().into_iter().filter(|m| m.on_gateway).map(|m| (m.id, m.name)).collect()
}

/// For the callers that ask in passing (a card, a label, `mind_seen`): a unit's state up to
/// `UNITS_AT_REST` old, so they never cost a `systemctl show` more often than the design says (#1615).
/// A press that decides something asks `minds_seen_fresh`.
fn minds_seen() -> Vec<MindSeen> {
    minds_seen_within(units_age(false))
}

/// [`minds_seen`] with the two-second unit state Settings uses, for a press.
fn minds_seen_fresh() -> Vec<MindSeen> {
    minds_seen_within(units_age(true))
}

/// How old a unit's state may be: Settings' two seconds for a press, the rest age otherwise.
fn units_age(press: bool) -> Duration {
    if press {
        crate::harness_catalogue::CACHE
    } else {
        UNITS_AT_REST
    }
}

/// [`minds_seen`] with unit state up to `units_age` old.
fn minds_seen_within(units_age: Duration) -> Vec<MindSeen> {
    let home = home();
    let entries = crate::wire::harness::host().map(|h| h.list()).unwrap_or_default();
    let seen = |id: &str, name: &str, attached: bool, active: bool, state: String, builtin: bool| MindSeen {
        id: id.to_string(),
        name: name.to_string(),
        attached,
        active,
        state,
        on_gateway: choose::on_gateway(&home, id),
        private_context: crate::provider_handoff::adapter_for(id).map(|a| a.private_context()).unwrap_or(true),
        builtin_runs_on: builtin.then(companion_runs_on),
        request_need: crate::harness_request::request_need(id),
    };
    let mut out: Vec<MindSeen> = entries.iter().map(|e| seen(&e.id, &e.name, true, e.active, String::new(), e.builtin)).collect();
    for row in crate::wire::harness::catalogue_within(units_age).as_array().into_iter().flatten() {
        let id = row["id"].as_str().unwrap_or_default();
        if id.is_empty() || out.iter().any(|m| m.id == id) {
            continue;
        }
        let state = row["state"].as_str().unwrap_or(crate::harness_catalogue::State::NotInstalled.key()).to_owned();
        out.push(seen(id, row["name"].as_str().unwrap_or(id), false, false, state, false));
    }
    out
}

/// Whether a press on a mind's row is a choice (attached, or an installed Mind that starts when
/// chosen) rather than a trip to Settings.
fn picker_choice_goes_to_choose(id: &str, attached: bool, state: &str) -> bool {
    attached || menu::starts_when_chosen(id, state)
}

/// `id` as the menu sees it (`set_harness_llm` applies the picker's own rule to it).
pub fn mind_seen(id: &str) -> Option<MindSeen> {
    minds_seen().into_iter().find(|m| m.id == id)
}

fn active(minds: &[MindSeen]) -> Option<&MindSeen> {
    minds.iter().find(|m| m.active)
}

/// Who says a reply that begins now: the answering mind, and the model that answers it when the
/// desktop knows it (`answering`, for a mind on Yantrik models; nothing for the rest).
pub fn speaker() -> Speaker {
    let Some(host) = crate::wire::harness::host() else { return Speaker::default() };
    let entries = host.list();
    let Some(e) = entries.iter().find(|e| e.active) else { return Speaker::default() };
    let model = if crate::provider_handoff::uses_gateway(&home(), &e.id) {
        crate::answering::answering(&e.id).map(|a| a.model).unwrap_or_default()
    } else {
        String::new()
    };
    Speaker { mind: e.name.clone(), model }
}

/// What travels with the next message to `mind`: the model (for a mind on Yantrik models), the
/// effort, and the files handed over, which are taken. `None` when nothing was chosen.
pub fn turn_options(mind: &str, via: &str) -> Option<TurnOptions> {
    let choice = lock(&CHOICES).of(mind);
    let on_gateway = crate::provider_handoff::uses_gateway(&home(), mind);
    let model = if on_gateway { choice.model.clone() } else { String::new() };
    // Effort only for a model that thinks, at a level it has; a mind with its own models is sent
    // the word to map as it can.
    let effort = match ai_accounts::catalogue().find(&choice.model) {
        Some(m) if on_gateway => m.caps.efforts.iter().find(|e| e.as_str() == choice.effort).map(|e| e.as_str().to_string()).unwrap_or_default(),
        _ if on_gateway => String::new(),
        _ => choice.effort.clone(),
    };
    let mut attachments: Vec<Attachment> = std::mem::take(&mut *lock(&FILES));
    for a in &mut attachments {
        a.via = via.to_string();
    }
    let options = TurnOptions { model, effort, attachments };
    (!options.is_empty()).then_some(options)
}

/// Whether files are waiting to go with the next message. A look only: the files stay.
pub fn files_waiting() -> bool {
    !lock(&FILES).is_empty()
}

/// Files taken out of the next message for the length of one send, and put back after it. For a message that must go with its
/// words and nothing else ("Ask the Mind instead" sends the words that were said, not a file picked since).
pub struct Aside<'a, T>(&'a Mutex<Vec<T>>, Vec<T>);

impl<T> Drop for Aside<'_, T> {
    fn drop(&mut self) {
        let mut waiting = lock(self.0);
        let mut back = std::mem::take(&mut self.1);
        back.append(&mut waiting);
        *waiting = back;
    }
}

fn aside<T>(files: &Mutex<Vec<T>>) -> Aside<'_, T> {
    let taken = std::mem::take(&mut *lock(files));
    Aside(files, taken)
}

/// [`aside`] for the files waiting to go with the next message.
pub fn set_files_aside() -> Aside<'static, Attachment> {
    aside(&FILES)
}

#[cfg(test)]
mod aside_tests {
    use super::*;

    #[test]
    fn what_is_set_aside_is_not_sent_and_is_put_back_in_order() {
        let files = Mutex::new(vec![1, 2]);
        {
            let _aside = aside(&files);
            assert!(lock(&files).is_empty(), "nothing waits to go with the message");
        }
        assert_eq!(*lock(&files), vec![1, 2]);
    }

    #[test]
    fn a_file_picked_while_aside_waits_behind_the_ones_put_back() {
        let files = Mutex::new(vec![1]);
        {
            let _aside = aside(&files);
            lock(&files).push(9);
        }
        assert_eq!(*lock(&files), vec![1, 9]);
    }

    #[test]
    fn nothing_aside_is_nothing_back() {
        let files: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        drop(aside(&files));
        assert!(lock(&files).is_empty());
    }
}

/// The chips above the words, after a message took the files: none left.
pub fn files_sent(ui: &slint::Weak<App>) {
    if let Some(ui) = ui.upgrade() {
        ui.global::<PickerState>().set_files(ModelRc::new(VecModel::from(files_rows())));
    }
}

// The read error can include the entire path. Only the person gets the detail.
fn dropped_file(path: &std::path::Path) -> Result<(), String> {
    add_file(path).inspect_err(|_| tracing::info!("a dropped file was not handed over"))
}

#[cfg(test)]
#[test]
fn dropped_file_keeps_the_path_out_of_the_log() {
    let name = "synthetic-private-drop-2174";
    let path = std::path::Path::new("/dev/null").join(name);
    let (result, lines) = yantrik_log_catch::logged(|| dropped_file(&path));
    assert!(result.unwrap_err().contains(name));
    assert!(lines.iter().any(|line| line.contains("a dropped file was not handed over")));
    assert!(lines.iter().all(|line| !line.contains(name)));
}

/// A file into the next message. A sentence when it cannot be.
fn add_file(path: &std::path::Path) -> Result<(), String> {
    let mut files = lock(&FILES);
    if files.len() >= attach::MAX_FILES {
        return Err(format!("At most {} files go with one message.", attach::MAX_FILES));
    }
    let spent: u64 = files.iter().filter(|f| !f.content_b64.is_empty()).map(|f| f.size).sum();
    let mut left = attach::INLINE_TOTAL.saturating_sub(spent);
    let a = attach::read(path, "lens", &chrono::Utc::now().to_rfc3339(), &mut left)?;
    if files.iter().any(|f| f.path == a.path) {
        return Ok(());
    }
    tracing::info!(bytes = a.size, inline = !a.content_b64.is_empty(), "a file was handed over for the next message");
    files.push(a);
    Ok(())
}

/// The status of the mind answering now.
fn status_now(minds: &[MindSeen]) -> status::Status {
    status_now_with(minds, false)
}

/// [`status_now`] for a press (`on_fix` chooses its action from `fix`): what the mind's config asks
/// for is read from the file now, not from a kept copy.
fn status_now_fresh(minds: &[MindSeen]) -> status::Status {
    status_now_with(minds, true)
}

fn status_now_with(minds: &[MindSeen], fresh: bool) -> status::Status {
    let Some(mind) = active(minds) else {
        return status::Status { state: "not-set-up", words: "no mind is answering".into(), fix: Fix::None };
    };
    status_for_with(mind, crate::gateway::state().err(), fresh)
}

/// The status for `mind`, with the gateway's own listening (`gateway_down`) handed in.
pub(crate) fn status_for(mind: &MindSeen, gateway_down: Option<String>) -> status::Status {
    status_for_with(mind, gateway_down, false)
}

/// Which way to read what the mind's config asks for: the kept copy to draw, the file to decide.
fn answering_of(mind: &str, fresh: bool) -> Result<crate::answering::Answer, yantrik_gateway::Refusal> {
    if fresh { crate::answering::answering_fresh(mind) } else { crate::answering::answering(mind) }
}

fn status_for_with(mind: &MindSeen, gateway_down: Option<String>, fresh: bool) -> status::Status {
    let (answer, refusal) = match mind.on_gateway.then(|| answering_of(&mind.id, fresh)) {
        Some(Ok(a)) => (Some(a), None),
        Some(Err(r)) => (None, Some(r)),
        None => (None, None),
    };
    let account = answer.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
    let own = crate::agents::store().read(|s| {
        let a = s.agent(&crate::agents::feed::main_agent(&mind.id))?;
        let t = a.turns.iter().rev().find(|t| t.ended.is_some() && t.ok == Some(true))?;
        Some((t.ended.unwrap_or_default() as i64, a.meta.model.clone()))
    });
    let input = status::Input {
        now: now(),
        on_gateway: mind.on_gateway,
        answer,
        refusal,
        fallback: fallback_words_with(mind, fresh),
        last_call: crate::gateway::log().last_for(&mind.id),
        probe: probe::found(&account),
        withdrawn: ai_accounts::shared::refusal_for_id(&account).map(|r| r.code),
        gateway_down,
        own_answered_at: own.as_ref().map(|(at, _)| *at),
        own_model: own.map(|(_, m)| m).unwrap_or_default(),
        builtin_runs_on: mind.builtin_runs_on.clone(),
        unlocking: ai_accounts::reading_after_unlock(),
        vault_shut: crate::held_question::must_wait(&mind.id),
    };
    let mut judged = if !input.vault_shut && crate::forward_question::pending(&mind.id) {
        status::asks_first()
    } else {
        status::judge(&input)
    };
    if input.answer.as_ref().is_some_and(|a| a.moved.as_ref().is_some_and(|m| m.automatic)) && judged.state == "connected" {
        judged.fix = Fix::AskNextTime;
    }
    if let Some(a) = input.answer.as_ref().filter(|_| judged.state == "connected") {
        if let Some(line) = crate::gateway::quiet_line(&a.account_id, &a.account, &a.model) {
            judged.words = format!("{} · {line}", judged.words);
        }
    }
    judged
}

/// The sentence for a pick that has gone, while the default pick answers in its place.
fn fallback_words(mind: &MindSeen) -> Option<String> {
    fallback_words_with(mind, false)
}

fn fallback_words_with(mind: &MindSeen, fresh: bool) -> Option<String> {
    use crate::wire::harness_provider::{starting_model, starting_model_shown, Start};
    // A pick that has gone is only the story of a mind that asks for `picked`: one whose config
    // names a model is answered by that model, whatever the pick is.
    let home = crate::wire::harness_provider::home_dir();
    let asked = if fresh { crate::answering::asked_for_fresh(&home, &mind.id) } else { crate::answering::asked_for(&home, &mind.id) };
    let asks_picked = asked == yantrik_gateway::PICKED;
    match (mind.on_gateway && asks_picked).then(|| if fresh { starting_model(&mind.id) } else { starting_model_shown(&mind.id) }) {
        Some(Ok(Start::Fallback { asked, using })) => Some(crate::answering::gone_words(&mind.name, &asked, Some(&using))),
        Some(Ok(Start::TooSmall { using, why, .. })) => Some(format!("{why} {} is using {} instead.", mind.name, crate::answering::display_model(&using))),
        _ => None,
    }
}

/// The status for the mind panel's Now line: (state, words).
pub fn panel_status() -> (String, String) {
    // Called from the panel's worker, a second apart: the shared snapshot, not a pass of its own.
    let s = status_now(&minds_snapshot(SEEN_AT_REST, true));
    (s.state.to_string(), s.words)
}

fn files_rows() -> Vec<PickerFile> {
    lock(&FILES)
        .iter()
        .map(|f| PickerFile { path: f.path.as_str().into(), name: f.name.as_str().into(), detail: attach::size_words(f.size).into(), folder: false })
        .collect()
}

/// The minds as the last pass of the one gatherer saw them, and when.
static SEEN: Mutex<Option<(Instant, Vec<MindSeen>)>> = Mutex::new(None);
static GATHERING: crate::one_pass::OnePass = crate::one_pass::OnePass::new();
/// What to draw again when a pass finds the minds changed: the window and the bridge `render` takes.
static REDRAW: Mutex<Option<(slint::Weak<App>, Arc<CompanionBridge>)>> = Mutex::new(None);
/// A snapshot younger than this is not gathered again for a draw, so a burst of draws is one pass.
const SEEN_FRESH: Duration = Duration::from_millis(300);
/// The panel's tick, a second apart, takes a snapshot this old: nothing it shows moves faster.
pub const SEEN_AT_REST: Duration = Duration::from_secs(5);
/// How old a unit's state may be in a pass at rest. A unit's state is the one thing the pass reads
/// with no cheap change check (it is a `systemctl show`), so at rest it is asked this rarely; the
/// Settings page, which a person is looking at, asks every two seconds.
const UNITS_AT_REST: Duration = Duration::from_secs(15);

/// The minds, from the one gatherer's last pass, at once and without reading anything: a pass
/// older than `max_age` is started on a worker (one at a time) and the next caller gets its answer.
/// `minds_seen` reads the harness manifests, systemd unit state and a marker file per mind, none of
/// which belongs on the UI thread (#1615), and the panel and the picker share this one pass and
/// this one snapshot, so the work is done once. With `first_inline` a caller that is itself a
/// worker takes the very first pass on its own thread, so it never sees an empty list.
fn minds_snapshot(max_age: Duration, first_inline: bool) -> Vec<MindSeen> {
    let (age, kept) = {
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        match seen.as_ref() {
            Some((at, minds)) => (Some(at.elapsed()), minds.clone()),
            None => (None, Vec::new()),
        }
    };
    if age.is_none() && first_inline {
        let minds = minds_seen_within(UNITS_AT_REST);
        *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), minds.clone()));
        return minds;
    }
    // A periodic request: one that arrives while a pass runs does not ask for another.
    if age.map_or(true, |a| a >= max_age) && GATHERING.claim_quietly() {
        let before = kept.clone();
        let spawned = std::thread::Builder::new().name("picker-minds".into()).spawn(move || {
            // A pass that panics releases the claim, so the next pass still runs.
            GATHERING.run(|| {
                let minds = minds_seen_within(UNITS_AT_REST);
                let changed = minds != before;
                *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), minds));
                if changed {
                    let hook = REDRAW.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if let Some((weak, bridge)) = hook {
                        let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), move |ui| render(&ui, &bridge));
                    }
                }
            });
        });
        if spawned.is_err() {
            GATHERING.release();
        }
    }
    kept
}

fn minds_for_render() -> Vec<MindSeen> {
    minds_snapshot(SEEN_FRESH, false)
}

/// The brand a model's mark is, chosen by the account's catalogue provider and its base URL's host
/// and not by the model string alone (`ai_accounts::marks::model_brand`, #1745). "" is the monogram.
fn model_brand(accounts: &[ai_accounts::account::Account], m: &ai_accounts::models::CatalogueModel) -> String {
    match accounts.iter().find(|a| a.id == m.account) {
        Some(a) => ai_accounts::marks::model_brand(&a.provider_type, &a.base_url, &m.model),
        None => String::new(),
    }
}

/// Draw everything from what is known now. Cheap enough for a timer: no network, no file listing,
/// and the minds come from a snapshot gathered on a worker ([`minds_for_render`]).
fn render(ui: &App, bridge: &Arc<CompanionBridge>) {
    let g = ui.global::<PickerState>();
    let minds = minds_for_render();
    let rows: Vec<PickerMind> = menu::mind_rows(&minds, crate::held_question::must_wait)
        .into_iter()
        .map(|r| PickerMind { id: r.id.into(), name: r.name.into(), words: r.words.into(), selectable: r.selectable, current: r.current })
        .collect();
    g.set_minds(ModelRc::new(VecModel::from(rows)));
    let Some(mind) = active(&minds).cloned() else {
        g.set_mind_label("No mind".into());
        g.set_mind_id("".into());
        g.set_model_brand("".into());
        g.set_model_label("—".into());
        g.set_model_enabled(false);
        return;
    };
    g.set_mind_label(mind.name.as_str().into());
    // The mind's mark goes by the key it is attached under, and only for an installed harness
    // (the "mind" lookup, wire/mod.rs); never by the name it announced (#1745).
    g.set_mind_id(mind.id.as_str().into());
    let catalogue = ai_accounts::catalogue();
    let accounts = ai_accounts::accounts();
    let consent = ai_accounts::consent::load_shown(&ai_accounts::consent::path());
    let choice = lock(&CHOICES).of(&mind.id);
    let picked = catalogue.find(&choice.model).filter(|_| mind.on_gateway);
    g.set_model_brand(picked.map(|m| model_brand(&accounts, m)).unwrap_or_default().into());
    g.set_model_label(match (mind.on_gateway, picked) {
        (false, _) => mind.runs_on_words().into(),
        (true, Some(m)) => {
            let account = accounts.iter().find(|a| a.id == m.account).map(|a| a.name.clone()).unwrap_or_default();
            format!("{} · {}", m.name, account).into()
        }
        (true, None) => "Pick a model".into(),
    });
    g.set_model_enabled(true);
    let now = if mind.on_gateway {
        format!("Now: {}", g.get_model_label())
    } else {
        format!("Now: {}, its own settings", decision::current(&mind))
    };
    g.set_now_playing(now.into());
    let efforts: Vec<SharedString> = match picked {
        Some(m) => m.caps.efforts.iter().map(|e| SharedString::from(e.as_str())).collect(),
        // Its own models: the word is sent for it to map as it can.
        None if !mind.on_gateway => Vec::new(),
        None => Vec::new(),
    };
    g.set_efforts(ModelRc::new(VecModel::from(efforts)));
    g.set_effort(choice.effort.as_str().into());
    let query = lock(&QUERY).clone();
    let recent = lock(&CHOICES).recent.clone();
    let mut rows = menu::model_rows(&mind, &catalogue, &accounts, &consent, crate::private_mode::is_on(), &choice.model, &recent, &query);
    let s = status_now(&minds);
    if s.state == "checking" {
        if let Some(answering) = crate::answering::answering(&mind.id).ok().filter(|_| mind.on_gateway) {
            probe::ask(bridge, &answering.id());
        }
    }
    // The pick has gone: the menu opens with the sentence, and the rows below are what to pick again.
    if s.state == "pick-gone" && rows.first().is_none_or(|r| r.kind != "banner") {
        rows.insert(0, menu::ModelRow::banner(s.words.clone()));
    }
    let rows: Vec<PickerModel> = rows
        .into_iter()
        .map(|r| PickerModel {
            kind: r.kind.into(),
            brand: if r.kind == "model" { catalogue.find(&r.id).map(|m| model_brand(&accounts, m)).unwrap_or_default().into() } else { Default::default() },
            id: r.id.into(),
            name: r.name.into(),
            detail: r.detail.into(),
            disabled: r.disabled,
            reason: r.reason.into(),
            fix: r.fix.into(),
            current: r.current,
        })
        .collect();
    g.set_models(ModelRc::new(VecModel::from(rows)));
    g.set_files(ModelRc::new(VecModel::from(files_rows())));
    g.set_status_state(s.state.into());
    g.set_status_words(s.words.into());
    g.set_fix_label(s.fix.label().into());
}

fn browse(ui: &App, asked: &str) {
    let dir = attach::resolve_dir(asked, &home());
    let entries: Vec<PickerFile> = attach::list(&dir)
        .unwrap_or_default()
        .into_iter()
        .map(|e| PickerFile {
            path: e.path.display().to_string().into(),
            name: e.name.into(),
            detail: if e.folder { "folder".into() } else { attach::size_words(e.size).into() },
            folder: e.folder,
        })
        .collect();
    let g = ui.global::<PickerState>();
    g.set_browse_path(dir.display().to_string().into());
    g.set_browse_entries(ModelRc::new(VecModel::from(entries)));
    *lock(&BROWSE) = Some(dir);
}

pub(crate) fn open_settings(ui: &App, section: i32) {
    ui.set_lens_open(false);
    ui.set_settings_category(section);
    ui.set_current_screen(SETTINGS_SCREEN);
    ui.invoke_navigate(SETTINGS_SCREEN);
}

/// The screen a held-back row's fix id names (`menu::Why::fix`), so pressing the row goes there.
/// "" (Private mode: no screen here switches it off) presses nowhere.
pub fn section_for_fix(fix: &str) -> Option<i32> {
    match fix {
        menu::FIX_AI_ACCOUNTS => Some(AI_SECTION),
        menu::FIX_MINDS => Some(HARNESSES_SECTION),
        _ => None,
    }
}

fn save_choices() {
    if choices::save(&choices::path(), &lock(&CHOICES)).is_err() {
        tracing::warn!("the picker's choices were not saved");
    }
}

pub fn wire(ui: &App, ctx: &AppContext) {
    let bridge = ctx.bridge.clone();
    let g = ui.global::<PickerState>();

    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_opened(move |_| {
        if let Some(ui) = w.upgrade() {
            choose::opened(&ui);
            ai_accounts::away::look_again(&b);
            *lock(&QUERY) = String::new();
            render(&ui, &b);
        }
    });
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_search(move |q| {
        *lock(&QUERY) = q.to_string();
        if let Some(ui) = w.upgrade() {
            render(&ui, &b);
        }
    });
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_choose_mind(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let attached = crate::wire::harness::host().is_some_and(|h| h.list().iter().any(|e| e.id == id.as_str()));
        if picker_choice_goes_to_choose(&id, attached, mind_seen(&id).map(|m| m.state).as_deref().unwrap_or("")) {
            // The one function every entry point calls (`wire::harness::choose_mind`), through the
            // shell's callback: remembered, started when it must be, published.
            ui.invoke_use_harness(id);
        } else {
            // Not installed: the row that installs it is the one press that helps.
            open_settings(&ui, HARNESSES_SECTION);
        }
        render(&ui, &b);
    });
    choose::wire(ui, &bridge);
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_choose_effort(move |e| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(mind) = crate::wire::harness::host().map(|h| h.active_id()) {
            lock(&CHOICES).pick_effort(&mind, &e);
            save_choices();
        }
        render(&ui, &b);
    });
    let w = ui.as_weak();
    g.on_browse(move |p| {
        if let Some(ui) = w.upgrade() {
            browse(&ui, &p);
        }
    });
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_attach(move |p| {
        let Some(ui) = w.upgrade() else { return };
        if let Err(e) = add_file(std::path::Path::new(p.as_str())) {
            crate::streaming::say(&ui.as_weak(), None, "desktop", &format!("That file was not handed over: {e}"));
        }
        render(&ui, &b);
    });
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_remove_file(move |p| {
        lock(&FILES).retain(|f| f.path != p.as_str());
        if let Some(ui) = w.upgrade() {
            render(&ui, &b);
        }
    });
    let (w, b) = (ui.as_weak(), bridge.clone());
    g.on_fix(move || {
        let Some(ui) = w.upgrade() else { return };
        let s = status_now_fresh(&minds_seen_fresh());
        match s.fix {
            Fix::SetUp => {
                let mind = crate::wire::harness::host().map(|h| h.active_id()).unwrap_or_default();
                open_settings(&ui, HARNESSES_SECTION);
                ui.invoke_plan_provider(mind.into(), crate::provider_handoff::GATEWAY_ID.into());
            }
            Fix::AddKey | Fix::Allow | Fix::TurnOn => open_settings(&ui, AI_SECTION),
            Fix::Retry => probe::forget(),
            // Back to asking each time, for the mind on screen.
            Fix::AskNextTime => crate::gateway::auto::set(&crate::wire::harness::host().map(|h| h.active_id()).unwrap_or_default(), false),
            Fix::Unlock => crate::wire::vault::ask_the_person(&ui),
            // The chip opens the model menu itself.
            Fix::PickAgain | Fix::None => {}
        }
        render(&ui, &b);
    });
    // A press of a disabled model row is not a pick; it opens the screen its reason names.
    let w = ui.as_weak();
    g.on_fix_model(move |fix| {
        let Some(ui) = w.upgrade() else { return };
        if fix == "add-account" { choose::add(&ui); return; }
        if let Some(section) = section_for_fix(&fix) {
            open_settings(&ui, section);
        }
    });

    // A file dragged from another program onto the window: the ask bar takes it.
    {
        use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
        let (w, b) = (ui.as_weak(), bridge.clone());
        ui.window().on_winit_window_event(move |_, event| {
            let Some(ui) = w.upgrade() else { return EventResult::Propagate };
            crate::setting_places::window_event(&ui, event);
            match event {
                WindowEvent::HoveredFile(_) => ui.global::<PickerState>().set_drop_hover(true),
                WindowEvent::HoveredFileCancelled => ui.global::<PickerState>().set_drop_hover(false),
                WindowEvent::DroppedFile(path) => {
                    ui.global::<PickerState>().set_drop_hover(false);
                    if let Err(e) = dropped_file(path) {
                        crate::streaming::say(&ui.as_weak(), None, "desktop", &format!("That file was not handed over: {e}"));
                    }
                    ui.set_lens_open(true);
                    render(&ui, &b);
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }

    // The status moves on its own (a probe answers, a call ends): drawn again every few seconds.
    let (w, b) = (ui.as_weak(), bridge.clone());
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(3), move || {
        crate::timer_census::tick(concat!(file!(), ":", line!()));
        if let Some(ui) = w.upgrade() {
            choose::poll(&ui);
            render(&ui, &b);
        }
    });
    std::mem::forget(timer);
    let w = ui.as_weak();
    ai_accounts::on_change(move || {
        let w = w.clone();
        let b = bridge.clone();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = w.upgrade() {
                choose::after_listing(&ui, &b);
                render(&ui, &b);
            }
        });
    });
    *REDRAW.lock().unwrap_or_else(|e| e.into_inner()) = Some((ui.as_weak(), ctx.bridge.clone()));
    browse(ui, "");
    render(ui, &ctx.bridge);
}

#[cfg(test)]
mod at_rest_tests {
    use super::*;

    /// Unit state at rest is asked for at most once in 15 s (the design's rule, #1615), and a
    /// passing caller (`minds_seen`) takes that age, not Settings' two seconds.
    #[test]
    fn a_passing_caller_takes_the_rest_age_for_units_and_a_press_takes_settings_two_seconds() {
        assert!(UNITS_AT_REST >= Duration::from_secs(15));
        assert_eq!(units_age(false), UNITS_AT_REST);
        assert_eq!(units_age(true), crate::harness_catalogue::CACHE);
        assert!(units_age(false) > units_age(true));
    }

    /// What a press does is chosen from the file, what is drawn may be a kept copy (#1615): the
    /// press path takes the fresh status and the fresh units, and only the draw path takes the kept one.
    #[test]
    fn the_fix_press_reads_the_config_fresh_and_the_draw_does_not() {
        let src = include_str!("mod.rs");
        let src = src.split("#[cfg(test)]\nmod at_rest_tests").next().unwrap();
        let press = &src[src.find("g.on_fix(").unwrap()..];
        let press = &press[..press.find("Fix::SetUp").unwrap()];
        assert!(press.contains("status_now_fresh(&minds_seen_fresh())"));
        assert!(!press.contains("status_now(") && !press.contains("minds_seen()"));
        assert!(src.contains("fn status_now(minds: &[MindSeen]) -> status::Status {\n    status_now_with(minds, false)"));
    }
}
