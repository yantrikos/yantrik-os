//! Settings → Minds: "Use a provider" and "Revert provider" on a harness row, and the same
//! two for agents (`assign_provider`, `revert_provider` in control.rs).
//!
//! What the person answers is the plan's own card (`provider_handoff::Plan::card`). Between the
//! two presses this holds only which harness, which provider and the card's text — not the plan,
//! which carries the key. Apply plans again and refuses if the card would now read differently
//! (a changed provider, address or model), so what was read is what is done; an agent's call is
//! held to its approval card's sentence the same way. The rows pick up the change on the page's
//! own refresh.

use std::path::PathBuf;
use std::sync::Mutex;

use slint::ComponentHandle;

use crate::provider_handoff::{self, Plan};
use crate::wire::settings::ProviderStore;
use crate::App;

/// The card on screen: (harness, provider id, the card's text).
static PENDING: Mutex<Option<(String, String, String)>> = Mutex::new(None);

/// What an agent's approval card said, by (harness, provider), until the call it was for runs:
/// if the provider is edited between the card and the call, the call is refused rather than
/// sending the key somewhere the person was not shown.
static EXPLAINED: Mutex<Vec<((String, String), String)>> = Mutex::new(Vec::new());

pub(crate) fn home_dir() -> PathBuf {
    home()
}

fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The model a harness on Yantrik models answers with (what `"model": "picked"` resolves to at
/// each call).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// The one the person picked, or, when they never picked, the first it may use on an account
    /// not set to Off for private context (every mind carries it: YantrikDB memory).
    Picked(String),
    /// The pick is offered by no account any more, so the default pick answers instead. Said, never
    /// silent ([`crate::answering::gone_words`]).
    Fallback { asked: String, using: String },
    /// The pick (or the default) is too small for this harness's first request, so the first model
    /// that fits answers instead; `why` is the plain sentence, never silent (#1519).
    TooSmall { asked: String, using: String, why: String },
}

impl Start {
    /// The model that answers, `<account>/<model>`.
    pub(crate) fn model(&self) -> &str {
        match self {
            Start::Picked(m) | Start::Fallback { using: m, .. } | Start::TooSmall { using: m, .. } => m,
        }
    }
}

/// Why no model can be started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unpicked {
    /// Nothing to pick from, or nothing it may use: the sentence says what to do.
    Nothing(String),
    /// Every model that could answer is too small for this harness's first request: the sentence.
    TooSmall(String),
    /// The pick is offered by no account any more, and there is no default pick to use instead.
    Gone { asked: String },
}

impl Unpicked {
    /// The sentence for the person, who is told which mind it is about.
    pub(crate) fn words(&self, harness: &str) -> String {
        match self {
            Unpicked::Nothing(why) | Unpicked::TooSmall(why) => why.clone(),
            Unpicked::Gone { asked } => crate::answering::gone_words(&crate::answering::mind_name(harness), asked, None),
        }
    }
}

/// What `"model": "picked"` means for `harness` now. A pick no account offers falls to the default
/// pick (the one every mind follows) and never to "the first model that works"; with no default
/// either it stops ([`Unpicked::Gone`]). The one exception is a pick too small for the harness: it
/// falls to the first model that fits, and says so ([`Start::TooSmall`]).
pub(crate) fn starting_model(harness: &str) -> Result<Start, Unpicked> {
    starting_model_with(harness, false, true)
}

/// [`starting_model`] for drawing the picker's row (#1615): the consent file is the kept copy
/// (`load_shown`), one `stat` when nothing changed. Nothing that sends, starts or refuses calls this.
pub(crate) fn starting_model_shown(harness: &str) -> Result<Start, Unpicked> {
    starting_model_with(harness, false, false)
}

/// [`starting_model`] for an action: the person chose "Use Yantrik models", or an install is
/// wiring a harness. The harness's request size is read from the manifests as they are on disk
/// now, so a harness upgraded by `yos`, a package or a hand edit a moment ago is not let through
/// on the size it had. Not for the picker's timer or the gateway's per-request path.
pub(crate) fn starting_model_chosen(harness: &str) -> Result<Start, Unpicked> {
    starting_model_with(harness, true, true)
}

fn starting_model_with(harness: &str, fresh: bool, consent_fresh: bool) -> Result<Start, Unpicked> {
    let catalogue = crate::ai_accounts::catalogue();
    if catalogue.models().next().is_none() {
        return Err(Unpicked::Nothing(
            "There are no models yet: add an account under AI & Intelligence (or switch on a free one), then press Use Yantrik models again.".into(),
        ));
    }
    let name = crate::answering::mind_name(harness);
    // The kept table: this is also reached from the picker on the UI thread and from the gateway per
    // request, neither of which may stat the disk. Up to one reload window old, and a harness's request
    // size changes only with its own upgrade; the refusal on a person's action reads fresh.
    let need = if fresh { crate::harness_request::held_need_fresh(harness) } else { crate::harness_request::held_need(harness) };
    let accounts = crate::ai_accounts::accounts();
    let room_of = |m: &str| catalogue.find(m).and_then(|cm| accounts.iter().find(|a| a.id == cm.account).map(|a| crate::gateway::accounts::room_for(a, &cm.model)));
    // The sentence when a model's provider takes fewer tokens a request than this harness sends first:
    // its first request would fail with a 413 and the harness would reset its session.
    let small = |m: &str| room_of(m).filter(|r| crate::harness_request::too_small(need, r)).map(|r| crate::harness_request::too_small_words(&name, need, &r));
    // The first model that may hear the harness's words (on this computer only, in private mode) and takes its first request. Err: every model
    // it may use is too small (the sentence says so), or none may be used at all (`None`).
    let searching = std::cell::Cell::new(false);
    let first_usable = || {
        let cpath = crate::ai_accounts::consent::path();
        let allowed = if consent_fresh { crate::ai_accounts::consent::load(&cpath) } else { crate::ai_accounts::consent::load_shown(&cpath) };
        let private = crate::private_mode::is_on();
        let answers = crate::ai_accounts::forwarded::load(&crate::ai_accounts::forwarded::path());
        let mut skipped = false;
        let found = catalogue.models().find(|m| {
            accounts.iter().any(|a| {
                if a.id != m.account { return false; }
                let j = crate::gateway::forwards::listed(a, m, &answers);
                // A model that searches by itself is never the one chosen for the person: only their own pick sends it (#2121).
                let alone = yantrik_gateway::searches_alone_at(&a.base_url, &m.model);
                let may_hear = (j.unasked || j.sharing.unwrap_or_else(|| crate::gateway::sharing(a, &allowed)) != crate::ai_accounts::consent::Sharing::Off)
                    && (!private || (a.local && !j.forwards));
                searching.set(searching.get() || (alone && may_hear));
                let usable = !alone && may_hear;
                let fits = !usable || !crate::harness_request::too_small(need, &crate::gateway::accounts::room_for(a, &m.model));
                skipped |= usable && !fits;
                usable && fits
            })
        });
        found.map(|m| m.id.clone()).ok_or_else(|| skipped.then(|| crate::harness_request::nothing_fits_words(&name, need)))
    };
    match choose(harness, crate::picker::remembered_model(harness), crate::picker::default_model(), |m| catalogue.find(m).is_some(), small, first_usable) {
        Err(Unpicked::Nothing(_)) if searching.get() => Err(Unpicked::Nothing(only_searching_words(&name))),
        start => start,
    }
}

/// Said when the only models a mind could use search the web by themselves: one of those answers only when the person picks it.
fn only_searching_words(name: &str) -> String {
    format!("The only models here for {name} search the web by themselves, so one is used only when you pick it: pick it for {name} in the ask bar, or add another account in AI & Intelligence → AI accounts.")
}

/// [`starting_model`] over what it reads: the mind's pick, the default pick, which models some
/// account offers, which are too small for the harness (with the sentence), and the first model it
/// may use. A pick or default that is too small is treated like one that has gone, with its own words.
fn choose(
    harness: &str,
    asked: Option<String>,
    default: Option<String>,
    offered: impl Fn(&str) -> bool,
    small: impl Fn(&str) -> Option<String>,
    first_usable: impl FnOnce() -> Result<String, Option<String>>,
) -> Result<Start, Unpicked> {
    let Some(asked) = asked else {
        // Nothing was picked, so nothing is being swapped: the first model it may use answers.
        return first_usable().map(Start::Picked).map_err(|fits_none| {
            match fits_none {
                Some(words) => Unpicked::TooSmall(words),
                None => Unpicked::Nothing(format!("{harness} remembers things about you, and no account may hear them yet. Set up a private lane, or allow sharing in AI & Intelligence → AI accounts, then try again.")),
            }
        });
    };
    if offered(&asked) {
        let Some(why) = small(&asked) else { return Ok(Start::Picked(asked)) };
        return match first_usable() {
            Ok(using) => Ok(Start::TooSmall { asked, using, why }),
            Err(_) => Err(Unpicked::TooSmall(why)),
        };
    }
    match default.filter(|d| offered(d)) {
        Some(using) => match small(&using) {
            None => Ok(Start::Fallback { asked, using }),
            Some(why) => first_usable().map(|using| Start::Fallback { asked, using }).map_err(|_| Unpicked::TooSmall(why)),
        },
        None => Err(Unpicked::Gone { asked }),
    }
}

/// What install-time wiring offers a harness: a token minted now, `picked` resolved at each call
/// (so it is wired even before any account exists), and the catalogue for a harness that lists
/// models (Pi, OpenClaw).
fn install_offer(harness: &str) -> Result<provider_handoff::Offer, String> {
    Ok(provider_handoff::Offer {
        token: provider_handoff::Token(yantrik_gateway::tokens::mint()?),
        model: starting_model_chosen(harness).map(|s| s.model().to_string()).unwrap_or_else(|_| yantrik_gateway::PICKED.to_string()),
        models: crate::ai_accounts::catalogue().models().cloned().collect(),
        rooms: catalogue_rooms(),
    })
}

/// The ask bar's pick changed, the shell started, or the accounts were read (any thread): Pi's
/// models.json and settings.json are written again with the rooms this build knows, under the token
/// Pi already holds, and only when they differ. Pi is not restarted: `--no-session` keeps its
/// conversation only in its process. The harness sends the running Pi `/yantrik-room` before its
/// next turn, which makes it read both files again (harnesses/lib/pi_room.py,
/// harnesses/pi/extension/yantrik-room.ts).
///
/// The shell starts locked and the accounts are an empty list until the person unlocks, so a refresh
/// then would know no room: it is skipped and says so, and runs again when the accounts are read
/// (`ai_accounts::on_change`). One `info` line says what was decided each time.
pub(crate) fn pick_changed() {
    protect_assignments();
    let rooms = catalogue_rooms();
    let no_room = rooms.values().filter(|r| r.per_request().is_none()).count();
    let readable = !crate::ai_accounts::accounts().is_empty() && !rooms.is_empty();
    let offered = |token| {
        let model = starting_model("pi").map(|s| s.model().to_string()).unwrap_or_else(|_| yantrik_gateway::PICKED.to_string());
        Ok(provider_handoff::Offer { token, model, models: crate::ai_accounts::catalogue().models().cloned().collect(), rooms })
    };
    let models = format!("{no_room} of the catalogue's models have no known room");
    match provider_handoff::pi_refresh(&home(), readable, offered) {
        Ok(provider_handoff::PiRefresh::Written(files)) => tracing::info!(files = %files.join(", "), "Pi's room files written; {models}"),
        Ok(provider_handoff::PiRefresh::Unchanged) => tracing::info!("Pi's room files are as this build writes them; {models}"),
        Ok(provider_handoff::PiRefresh::Skipped(why)) => tracing::info!("Pi's room files not written: {why}; {models}"),
        Err(e) => tracing::warn!(error = %e, "Pi was not told the room of the model now picked"),
    }
    // The same moments (the shell started, the accounts were read or shared differently, another
    // model was picked) are the ones that decide whether the default Mind can answer.
    crate::default_mind::settle_soon();
}

/// What each catalogue model takes in one request, by id: the one rule the gateway fits a call by.
fn catalogue_rooms() -> std::collections::HashMap<String, yantrik_gateway::Room> {
    crate::ai_accounts::catalogue().models().map(|m| (m.id.clone(), crate::gateway::room_of(&m.account, &m.model))).collect()
}

/// The model step of installing a harness, with no question (the install-time default): its own
/// config pointed at the gateway with a token and `"model": "picked"`, its own file kept for
/// Revert. Idempotent; a harness the person gave a saved provider or "Use its own models" is left
/// alone. What `yantrik-ui --wire-model <harness>` and Settings → Minds → Install call.
pub(crate) fn wire_installed(harness: &str) -> Result<provider_handoff::Wired, String> {
    // Only the shell's own host knows what an attached Mind announced; another process (the
    // installer's `--wire-model`) reads false, and the Mind is asked first, as before.
    let needs_model = crate::wire::harness::host().is_some_and(|h| h.needs_model(harness));
    provider_handoff::wire_at_install(&home(), harness, needs_model, || install_offer(harness))
}

/// `yantrik-ui --wire-model <harness>`: [`wire_installed`] for an installer (the ISO build, the
/// installer, harnesses/lib/install's `wire_model`), with no TTY. One line on stdout; exit 0 when
/// the harness is (or already was) on the person's model, or was left as the person chose; 1 with
/// the reason on stderr otherwise.
pub fn wire_model_cli(args: &[String]) -> i32 {
    let [harness] = args else {
        eprintln!("usage: yantrik-ui --wire-model <harness>");
        return 2;
    };
    // The person's own files, written as the person. As root (a `sudo` that kept $HOME) every
    // write would follow directories the person controls and leave root-owned files the shell
    // and the harness cannot read, so it is refused.
    // SAFETY: geteuid cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("{harness}: run this as the person whose harness it is, not as root");
        return 1;
    }
    match wire_installed(harness) {
        Ok(provider_handoff::Wired::Now) => println!("{harness} now uses your model (Revert in Settings → Minds puts its own file back)"),
        Ok(provider_handoff::Wired::Already) => println!("{harness} already uses your model"),
        Ok(provider_handoff::Wired::OwnModels) => println!("{harness} uses its own models, as you chose"),
        Ok(provider_handoff::Wired::SavedProvider(p)) => println!("{harness} uses {p}, as you chose"),
        Ok(provider_handoff::Wired::AsksFirst) => println!("{harness} keeps its own provider until you choose Use Yantrik models on its card"),
        Err(e) => {
            eprintln!("{harness}: {e}");
            return 1;
        }
    }
    0
}

/// "Use its own models" on a harness's row: its own file back and no install wires it again.
pub(crate) fn use_own_models(harness: &str) -> Result<(), String> {
    provider_handoff::set_own_models(&home(), harness, true)
}

thread_local! {
    /// The window, for the one toast a wiring after onboarding shows. Set by [`wire`].
    static UI: std::cell::RefCell<Option<slint::Weak<App>>> = const { std::cell::RefCell::new(None) };
}

/// The toast's id prefix; its one action is "undo".
pub(crate) const WIRED_TOAST: &str = "local:wired:";

/// After an install (any thread): wire the harness, and once onboarding is over, say so in one
/// toast, "<Harness> now uses your model · Undo". During onboarding its summary says it instead.
pub(crate) fn wire_after_install(harness: &str) {
    // The Mind's engine may not have opened its memory socket when the front attaches: asked again
    // for about 30 seconds before it is said that it was not wired.
    let wired = if harness == crate::default_mind::MIND { crate::default_mind::wire_with_retry() } else { wire_installed(harness) };
    match wired {
        Ok(provider_handoff::Wired::Now) if crate::onboarding::marker_path().exists() => {
            let Some(name) = provider_handoff::adapter_for(harness).map(|a| a.name()) else { return };
            let id = harness.to_string();
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                let Some(ui) = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) else { return };
                crate::wire::toast::push(
                    &ui,
                    crate::ToastData {
                        id: format!("{WIRED_TOAST}{id}").into(),
                        app_name: name.into(),
                        summary: format!("{name} now uses your model").into(),
                        body: "".into(),
                        urgency: 1,
                        icon_char: name.chars().next().unwrap_or('M').to_string().into(),
                        actions: slint::ModelRc::new(slint::VecModel::from(vec![crate::ToastActionData { id: "undo".into(), label: "Undo".into() }])),
                        thumbnail: Default::default(),
                        has_thumbnail: false,
                    },
                    1,
                );
            });
        }
        Ok(w) => tracing::info!(harness, outcome = ?w, "model step at install"),
        Err(e) => {
            tracing::warn!(harness, error = %e, "the model step at install did not run");
            // The install itself stands; the person is told it still uses its own models, why, and
            // where to try again. A harness with no model step has nothing to tell.
            let Some(name) = provider_handoff::adapter_for(harness).map(|a| a.name().to_string()) else { return };
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                let Some(ui) = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) else { return };
                crate::wire::toast::push(&ui, not_wired_toast(&name, &e), 1);
            });
        }
    }
}

/// What the person is told when an install's model step did not run: the harness is installed and
/// keeps its own models, with the reason and where to try again. No action: there is nothing to undo.
pub(crate) fn not_wired_toast(name: &str, why: &str) -> crate::ToastData {
    crate::ToastData {
        id: format!("local:not-wired:{name}").into(),
        app_name: name.into(),
        summary: format!("{name} still uses its own models").into(),
        body: format!("{}. Settings → Minds → Use Yantrik models tries again.", why.trim_end_matches('.')).into(),
        urgency: 1,
        icon_char: name.chars().next().unwrap_or('M').to_string().into(),
        actions: slint::ModelRc::new(slint::VecModel::<crate::ToastActionData>::default()),
        thumbnail: Default::default(),
        has_thumbnail: false,
    }
}

/// The toast's Undo: the harness goes back to its own models and its own file.
pub(crate) fn undo_wired(harness: &str) {
    if let Err(e) = use_own_models(harness) {
        tracing::warn!(harness, error = %e, "undoing the model step did not work");
    }
}

fn assigned_account(old: &provider_handoff::Marker) -> Option<crate::ai_accounts::account::Account> {
    let store = ProviderStore::load();
    let p = store.entries.iter().find(|p| p.id == old.provider_id)?;
    crate::gateway::forwards::saved(p, &store.entries)
}

pub(crate) fn assigned_destination(mind: &str) -> Option<crate::gateway::forwards::Destination> {
    if mind != "deepseek" { return None; }
    let old = provider_handoff::marker(&home(), mind).filter(|m| m.provider_id != provider_handoff::GATEWAY_ID)?;
    crate::gateway::forwards::Destination::new(&assigned_account(&old)?, &old.model)
}

/// DeepSeek is the only adapter taking a saved provider. Use the model actually
/// written to its file, which may predate a change of model in Settings.
pub(crate) fn protect_assignments() {
    use crate::provider_handoff as hand;
    let home = home();
    let id = "deepseek";
    let Some(old) = hand::marker(&home, id).filter(|m| m.provider_id != hand::GATEWAY_ID) else { return };
    if let Some(account) = assigned_account(&old) {
        use crate::ai_accounts::forwarded;
        let verdict = crate::gateway::forwards::judge(&account, &old.model, &forwarded::load(&forwarded::path()));
        let declined = !verdict.unasked && matches!(verdict.sharing, Some(yantrik_gateway::Sharing::Off | yantrik_gateway::Sharing::Lane));
        if !verdict.forwards || (verdict.unknown && !declined) { return; }
    }
    // No active pick is needed to remove a direct address. The gateway will
    // refuse a missing pick or ask for consent when a person sends a message.
    let move_now = || -> Result<bool, String> {
        let offer = hand::Offer {
            token: hand::Token(yantrik_gateway::tokens::mint()?),
            model: yantrik_gateway::PICKED.into(),
            models: Vec::new(),
            rooms: Default::default(),
        };
        let adapter = hand::adapter_for(id).ok_or("Missing DeepSeek adapter")?;
        hand::move_if_current(&home, &old, &adapter.plan_gateway(&home, &offer)?)
    };
    let summary = match move_now() {
        Ok(false) => return,
        Ok(true) => "DeepSeek now uses Yantrik models to protect your private information.",
        Err(e) => {
            tracing::warn!(error = %e, "could not move the earlier DeepSeek assignment");
            "DeepSeek could not switch to Yantrik models. Check its provider before using it."
        }
    };
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) {
            let mut toast = not_wired_toast("DeepSeek", "");
            toast.id = "local:forwarded:deepseek".into();
            toast.summary = summary.into();
            toast.body = "Review sharing in Settings under AI accounts.".into();
            crate::wire::toast::push(&ui, toast, 1);
        }
    });
}

/// The plan for pointing `harness` at the local model gateway, with a token minted for it now.
fn plan_gateway(harness: &str) -> Result<Plan, String> {
    let model = starting_model_chosen(harness).map_err(|u| u.words(harness))?.model().to_string();
    gateway_with(harness, model)
}

/// Plan against the model on the card, before either sharing or the pick changes.
pub(crate) fn plan_pick(harness: &str, model: &str) -> Result<Plan, String> {
    if !offered(harness) { return Err("This mind is unavailable or busy.".into()); }
    gateway_with(harness, model.to_owned())
}

fn gateway_with(harness: &str, model: String) -> Result<Plan, String> {
    let adapter = provider_handoff::adapter_for(harness)
        .ok_or_else(|| format!("{harness} cannot be pointed at Yantrik models from here yet — it keeps its own settings"))?;
    let offer = provider_handoff::Offer {
        token: provider_handoff::Token(yantrik_gateway::tokens::mint()?),
        model,
        models: crate::ai_accounts::catalogue().models().cloned().collect(),
        rooms: catalogue_rooms(),
    };
    adapter.plan_gateway(&home(), &offer)
}

/// The plan for giving `harness` the saved provider `provider` — its id, or a name only one
/// saved provider has — or, for [`provider_handoff::GATEWAY_ID`], Yantrik models.
pub(crate) fn plan(harness: &str, provider: &str) -> Result<Plan, String> {
    if provider == provider_handoff::GATEWAY_ID {
        return plan_gateway(harness);
    }
    let adapter = provider_handoff::adapter_for(harness)
        .ok_or_else(|| format!("{harness} cannot be given a provider from here yet — it keeps its own settings"))?;
    let store = ProviderStore::load();
    let chosen = match store.entries.iter().find(|e| e.id == provider) {
        Some(e) => e,
        None => {
            let named: Vec<_> = store.entries.iter().filter(|e| e.name.eq_ignore_ascii_case(provider)).collect();
            match named.as_slice() {
                [one] => *one,
                [] => return Err(format!("there is no saved provider `{provider}`")),
                _ => {
                    return Err(format!(
                        "{} saved providers are called `{provider}`; name one by its id: {}",
                        named.len(),
                        named.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join(", ")
                    ))
                }
            }
        }
    };
    // A direct config would bypass the per-model question and survive a later withdrawal.
    if crate::gateway::forwards::entry_forwards(chosen, &store.entries) {
        return plan_gateway(harness);
    }
    // The adapter reads the key from the entry it is given, so it is given a copy that holds it.
    // A shut vault is a refusal here: nothing is written with an empty key.
    let with_key = chosen.with_resolved_key().map_err(|why| why.to_use(&chosen.name))?;
    adapter.plan(&home(), &with_key)
}

/// The approval card's sentence for `assign_provider`: where the key goes and which file, or
/// what would stop it. Cheap: one small file read and one plan.
pub(crate) fn explain_assign(harness: &str, provider: &str) -> String {
    let sentence = match plan(harness, provider) {
        Ok(p) => p.sentence(&home()),
        Err(e) => return format!("This would not go ahead: {e}"),
    };
    let mut shown = EXPLAINED.lock().unwrap_or_else(|e| e.into_inner());
    let key = (harness.to_string(), provider.to_string());
    shown.retain(|(k, _)| *k != key);
    shown.push((key, sentence.clone()));
    // Bounded: a card no one answers leaves one line here, not a growing list.
    if shown.len() > 16 {
        shown.remove(0);
    }
    sentence
}

pub(crate) fn explain_revert(harness: &str) -> String {
    let said = explain_revert_to_its_own(harness);
    // The built-in companion has no settings file of its own to go back to: it goes back to the
    // primary provider, and with none saved it is stopped (`companion::reload_with`).
    if harness == provider_handoff::companion::ID && !said.is_empty() && crate::wire::settings::ProviderStore::load().primary().is_none() {
        return format!("{said} No primary provider is saved, so the companion is left with no provider until one is chosen in Settings → AI & Intelligence.");
    }
    said
}

fn explain_revert_to_its_own(harness: &str) -> String {
    if provider_handoff::uses_gateway(&home(), harness) {
        if let Some(a) = provider_handoff::adapter_for(harness) {
            return format!(
                "Withdraws {}'s gateway token and puts back its own settings, as they were before it was given Yantrik models.",
                a.name()
            );
        }
    }
    match provider_handoff::adapter_for(harness) {
        Some(a) => format!(
            "Puts back {}'s own settings file, as it was before a provider was given to it, and restarts it if it is running.",
            a.name()
        ),
        None => String::new(),
    }
}

/// Whether the harness's row offers it: installed, not mid-job, and it has an adapter.
fn offered(harness: &str) -> bool {
    crate::wire::harness::catalogue_for_describe()
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| row["id"] == harness && row["can_assign_provider"] == true)
}

/// For agents: plan and apply in one call. The action is graded sensitive and its card carries
/// `explain_assign`'s sentence, so the person has answered knowing where the key goes.
pub(crate) fn assign(harness: &str, provider: &str) -> Result<String, String> {
    if !offered(harness) {
        return Err(format!("{harness} is not installed, is busy, or cannot be given a provider"));
    }
    let plan = plan(harness, provider)?;
    let home = home();
    let key = (harness.to_string(), provider.to_string());
    let shown = {
        let mut shown = EXPLAINED.lock().unwrap_or_else(|e| e.into_inner());
        let at = shown.iter().position(|(k, _)| *k == key);
        at.map(|i| shown.remove(i).1)
    };
    if let Some(shown) = shown {
        if shown != plan.sentence(&home) {
            return Err("The provider or the harness changed after the approval card was shown; nothing was written. Ask again to see what it would do now.".into());
        }
    }
    let card = plan.card(&home);
    let marker = provider_handoff::apply(&home, &plan)?;
    Ok(match marker.replaced_note() {
        Some(note) => format!("{card} {note}"),
        None => card,
    })
}

/// `Some(sentence)` names a copy of the person's newer config that Apply kept; say it.
pub(crate) fn revert(harness: &str) -> Result<Option<String>, String> {
    provider_handoff::revert(&home(), harness)
}

pub(crate) fn wire(ui: &App) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    {
        let weak = ui.as_weak();
        ui.on_plan_provider(move |harness, provider| {
            let Some(ui) = weak.upgrade() else { return };
            match plan(&harness, &provider) {
                Ok(p) => {
                    let card = p.card(&home());
                    ui.set_settings_handoff_card_title(format!("Give {} {}?", p.harness_name, p.provider_name).into());
                    ui.set_settings_handoff_card_body(card.clone().into());
                    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((harness.to_string(), provider.to_string(), card));
                    ui.set_settings_handoff_card_open(true);
                }
                Err(e) => ui.set_harness_error(e.into()),
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_apply_provider(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_settings_handoff_card_open(false);
            ui.set_settings_assigning_harness("".into());
            let Some((harness, provider, shown)) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return;
            };
            let outcome = plan(&harness, &provider).and_then(|p| {
                if p.card(&home()) != shown {
                    return Err("The provider or the harness's file changed since the card was shown; nothing was written. Choose again to see what it would do now.".to_string());
                }
                provider_handoff::apply(&home(), &p).map(|m| m.replaced_note())
            });
            ui.set_harness_notice("".into());
            match outcome {
                Ok(Some(note)) => ui.set_harness_notice(note.into()),
                Ok(None) => {}
                Err(e) => ui.set_harness_error(e.into()),
            }
            // "Use Yantrik models connects it", says the row of a default Mind that has no model.
            crate::default_mind::settle_soon();
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_cancel_provider(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_settings_handoff_card_open(false);
            PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_revert_provider(move |harness| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_harness_notice("".into());
            let reverted = revert(&harness);
            // The desktop gives its default Mind the person's model again at the next start; not after this press.
            if reverted.is_ok() && harness == crate::default_mind::MIND {
                if let Err(e) = use_own_models(&harness) {
                    tracing::warn!(error = %e, "the Mind may be given the person's model again at the next start");
                }
            }
            match reverted {
                Ok(Some(note)) => ui.set_harness_notice(note.into()),
                Ok(None) => {}
                Err(e) => ui.set_harness_error(e.into()),
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_use_own_models(move |harness| {
            let Some(ui) = weak.upgrade() else { return };
            if let Err(e) = use_own_models(&harness) {
                ui.set_harness_error(e.into());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_model_step_that_did_not_run_is_said_with_its_reason_and_where_to_try_again() {
        let t = super::not_wired_toast("Yantrik Mind", "The Mind did not take it (HTTP 422): it may not take Yantrik models this way yet.");
        assert_eq!(t.summary.as_str(), "Yantrik Mind still uses its own models");
        assert_eq!(
            t.body.as_str(),
            "The Mind did not take it (HTTP 422): it may not take Yantrik models this way yet. Settings → Minds → Use Yantrik models tries again."
        );
        assert_eq!(slint::Model::row_count(&t.actions), 0, "nothing to undo");
    }

    use super::{choose, Start, Unpicked};

    fn offered(m: &str) -> bool {
        matches!(m, "aig/qwen3.8:27b" | "ollama-cloud/deepseek-v4.1-flash" | "free-groq/openai/gpt-oss-20b")
    }
    fn some(m: &str) -> Option<String> {
        Some(m.to_string())
    }
    fn none_small(_: &str) -> Option<String> {
        None
    }
    fn groq_small(m: &str) -> Option<String> {
        m.starts_with("free-groq/").then(|| "Too small for Hermes: test.".to_string())
    }

    #[test]
    fn a_pick_that_is_offered_answers_and_a_dead_one_falls_to_the_default_not_to_the_first_usable() {
        let first = || Ok("ollama-cloud/deepseek-v4.1-flash".to_string());
        assert_eq!(choose("hermes", some("aig/qwen3.8:27b"), some("ollama-cloud/deepseek-v4.1-flash"), offered, none_small, first), Ok(Start::Picked("aig/qwen3.8:27b".into())));
        let dead = choose("hermes", some("included-model/qwen3.5:27b"), some("aig/qwen3.8:27b"), offered, none_small, first).unwrap();
        assert_eq!(dead, Start::Fallback { asked: "included-model/qwen3.5:27b".into(), using: "aig/qwen3.8:27b".into() });
        assert_eq!(dead.model(), "aig/qwen3.8:27b", "the default answers, though another model is listed first");
    }

    #[test]
    fn a_dead_pick_with_no_usable_default_stops_instead_of_choosing() {
        let first = || -> Result<String, Option<String>> { panic!("the first usable model is never chosen for a pick that has gone") };
        let gone = Err(Unpicked::Gone { asked: "included-model/qwen3.5:27b".into() });
        assert_eq!(choose("hermes", some("included-model/qwen3.5:27b"), None, offered, none_small, first), gone);
        assert_eq!(choose("hermes", some("included-model/qwen3.5:27b"), some("also/gone"), offered, none_small, first), gone);
    }

    #[test]
    fn a_mind_that_never_picked_gets_the_first_model_it_may_use_or_is_told_why_not() {
        assert_eq!(choose("hermes", None, None, offered, none_small, || Ok("aig/qwen3.8:27b".into())), Ok(Start::Picked("aig/qwen3.8:27b".into())));
        let Err(Unpicked::Nothing(why)) = choose("hermes", None, None, offered, none_small, || Err(None)) else { panic!("a sentence was expected") };
        assert!(why.starts_with("hermes remembers things about you"), "{why}");
    }

    #[test]
    fn when_every_usable_model_is_too_small_the_sentence_says_so_not_that_sharing_is_off() {
        let Err(Unpicked::TooSmall(why)) = choose("hermes", None, None, offered, groq_small, || Err(Some("None of your models can take Hermes's requests.".into()))) else { panic!() };
        assert!(why.starts_with("None of your models can take Hermes"), "{why}");
        assert!(!why.contains("remembers things"));
    }

    #[test]
    fn onboardings_pick_for_every_mind_never_starts_hermes_on_a_model_too_small_for_it() {
        // 4 Dec: onboarding picked free-groq/openai/gpt-oss-20b for every mind.
        let groq = "free-groq/openai/gpt-oss-20b";
        let started = choose("hermes", some(groq), some(groq), offered, groq_small, || Ok("aig/qwen3.8:27b".into())).unwrap();
        assert_eq!(started.model(), "aig/qwen3.8:27b");
        assert!(matches!(&started, Start::TooSmall { asked, why, .. } if asked == groq && why.starts_with("Too small for Hermes")), "{started:?}");
        // A dead pick whose default is the too-small model is no better.
        let dead = choose("hermes", some("gone/x"), some(groq), offered, groq_small, || Ok("aig/qwen3.8:27b".into())).unwrap();
        assert_eq!(dead.model(), "aig/qwen3.8:27b");
        // The Mind is held to no size: the same pick stays its model, and nobody looks for another account.
        let stays = choose("mind", some(groq), some(groq), offered, none_small, || panic!("no other model is looked for")).unwrap();
        assert_eq!(stays, Start::Picked(groq.into()));
        // Nothing else fits: refused with the too-small words, never started on it.
        let Err(Unpicked::TooSmall(why)) = choose("hermes", some(groq), some(groq), offered, groq_small, || Err(None)) else { panic!() };
        assert!(why.starts_with("Too small for Hermes"), "{why}");
    }
}
