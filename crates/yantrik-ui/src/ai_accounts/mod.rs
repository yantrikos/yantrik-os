//! AI accounts: the one list of the accounts the person added, and each one's models with what
//! each can do (#673). Settings → AI & Intelligence, the picker and the local model gateway all
//! read it here; none keeps a list of its own.
//!
//! - `account`: the accounts, from the saved providers and the free tiers switched on (pure).
//! - `added`: what a provider the person adds starts as for their helpers ("Let my helpers use it").
//! - `away`: looking again at a service that could not be reached (a home server that starts later).
//! - `models`: each account's models and capabilities (pure; capabilities from yantrik_ml).
//! - `keys`: an account's key and address at the moment of use (the vault, or the saved entry).
//! - `store`: the catalogue in memory and its cache file, which holds no key.
//! - `shared`: what changed in what is shared, refreshed at once; and the gateway's check at a call.
//! - `consent`: where the person's private context goes, per account: Share, Private lane or Off.
//! - `onboarding`: what the first-run AI step calls (the pick, sharing, the private lane, wiring).
//!
//! Keys stay where they are kept — the vault for the free tiers, the saved provider's entry for
//! the rest — and are read only to list an account's models and by the gateway as it forwards.
//! No file this writes, and nothing a harness can ask for, carries one.

pub mod account;
pub mod added;
pub(crate) mod away;
pub mod consent;
pub mod forwarded;
pub mod keys;
pub mod marks;
pub mod models;
pub mod onboarding;
pub mod search_paid;
pub mod shared;
pub mod store;
pub mod tight;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use account::Account;
use models::AccountModels;
use store::Catalogue;
use yantrik_ml::provider::pool::tiers::FREE_TIERS;

use crate::bridge::CompanionBridge;
use crate::wire::free_ai::store::{Op, Reply};
use crate::wire::settings::ProviderStore;

static CATALOGUE: RwLock<Option<Catalogue>> = RwLock::new(None);
static ACCOUNTS: RwLock<Vec<Account>> = RwLock::new(Vec::new());
/// The accounts have been read at least once in this run: before that the list is empty because
/// nothing was read (the shell starts locked), not because there are none.
static READ: AtomicBool = AtomicBool::new(false);
static LISTENERS: Mutex<Vec<Box<dyn Fn() + Send + Sync>>> = Mutex::new(Vec::new());
/// One refresh at a time; a second asked for while one runs is folded into it.
static REFRESHING: Mutex<bool> = Mutex::new(false);

const VAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// The catalogue as last built (or as cached from the last run, until then).
pub fn catalogue() -> Catalogue {
    if let Some(c) = CATALOGUE.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return c.clone();
    }
    let cached = store::load(&store::path());
    *CATALOGUE.write().unwrap_or_else(|e| e.into_inner()) = Some(cached.clone());
    cached
}

/// Tests only: the accounts and models the shell lists, in place of what the vault and the saved
/// providers would give.
#[cfg(test)]
pub(crate) fn set_listing_for_test(accounts: Vec<Account>, catalogue: Catalogue) {
    *ACCOUNTS.write().unwrap_or_else(|e| e.into_inner()) = accounts;
    *CATALOGUE.write().unwrap_or_else(|e| e.into_inner()) = Some(catalogue);
}

/// Whether the accounts were read yet, so that an empty [`accounts`] can be told from "none".
pub fn read() -> bool {
    READ.load(Ordering::SeqCst)
}

/// The accounts as last read. No keys.
pub fn accounts() -> Vec<Account> {
    ACCOUNTS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Called after every rebuild, on the refresh thread.
pub fn on_change(f: impl Fn() + Send + Sync + 'static) {
    LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
}

/// One value from the vault, for the gateway and the listing only. On the UI's own bridge, never
/// on a socket.
pub fn vault_value(bridge: &CompanionBridge, id: &str) -> Option<String> {
    match bridge.provider_keys(Op::Value { id: id.to_string() }, VAULT_TIMEOUT) {
        Ok(Reply::Value(v)) => v,
        _ => None,
    }
}

/// Read the accounts again and ask each for its models, off the UI thread. An account whose key
/// could not be read because the vault was shut is listed again when the vault opens, once.
pub fn refresh(bridge: Arc<CompanionBridge>) {
    refresh_some(bridge, false);
}

/// [`refresh`]; with `only_away`, only the services that could not be reached are asked, the others keep the list they have.
fn refresh_some(bridge: Arc<CompanionBridge>, only_away: bool) {
    if !claim_or_ask_again() {
        // A listing is running and may have read what was shared before this change: it lists
        // again when it ends. Until then its stale list can stand; the gateway's check at each
        // call holds meanwhile.
        return;
    }
    let _ = std::thread::Builder::new().name("ai-accounts".into()).spawn(move || {
        let mut waits = rebuild(&bridge, only_away);
        // The wait for the vault is queued before the slot is freed, so a listing that is seen to
        // be over has already queued it (`wait_idle_for_test` relies on that).
        while again_or_release(|| {
            if waits && !WAITING_FOR_THE_VAULT.swap(true, Ordering::SeqCst) {
                let bridge = bridge.clone();
                crate::provider_vault::after_open(move || {
                    WAITING_FOR_THE_VAULT.store(false, Ordering::SeqCst);
                    refresh(bridge);
                });
            }
        }) {
            waits |= rebuild(&bridge, false);
        }
        away::after_a_listing(&bridge);
    });
}

/// The vault is open and the accounts are being read from it, or about to be: a key that reads as
/// missing now may only not be read yet (#1430). False while the vault is shut.
pub fn reading_after_unlock() -> bool {
    yantrikdb_core::vault::is_unlocked()
        && (*REFRESHING.lock().unwrap_or_else(|e| e.into_inner())
            || AGAIN.load(Ordering::SeqCst)
            || WAITING_FOR_THE_VAULT.load(Ordering::SeqCst))
}

/// A refresh was asked for while one ran.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Whether a listing again is already waiting for the vault to open, so refreshes made while it
/// is shut leave one, not one each.
static WAITING_FOR_THE_VAULT: AtomicBool = AtomicBool::new(false);

/// [`refresh`], waited for: an account added a moment ago is in the catalogue when this returns,
/// so it can be picked from (the first run's model step). A refresh already running is waited
/// out first, since it may have read the accounts before the new one was saved. Off the UI thread.
pub fn refresh_now(bridge: &Arc<CompanionBridge>) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !claim() {
        if std::time::Instant::now() > deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = rebuild(bridge, false);
    while again_or_release(|| {}) {
        let _ = rebuild(bridge, false);
    }
    away::after_a_listing(bridge);
}

/// Take the one refresh slot; false when a refresh is already running.
fn claim() -> bool {
    let mut busy = REFRESHING.lock().unwrap_or_else(|e| e.into_inner());
    if *busy {
        return false;
    }
    *busy = true;
    true
}

/// [`claim`], and when the slot is taken, leave a note for its holder to list again. Both under
/// the slot's lock, so a holder that is just finishing either sees the note or has already freed
/// the slot for this caller: a request is never lost between the two.
fn claim_or_ask_again() -> bool {
    let mut busy = REFRESHING.lock().unwrap_or_else(|e| e.into_inner());
    if *busy {
        AGAIN.store(true, Ordering::SeqCst);
        return false;
    }
    *busy = true;
    true
}

/// The end of a listing: true when another was asked for meanwhile (the slot stays held and the
/// caller lists again), else `finishing` runs and the slot is freed. One step under the lock, so
/// there is no moment at which the slot is free and a listing is still to begin, or still to
/// finish ([`wait_idle_for_test`] relies on that).
fn again_or_release(finishing: impl FnOnce()) -> bool {
    let mut busy = REFRESHING.lock().unwrap_or_else(|e| e.into_inner());
    if AGAIN.swap(false, Ordering::SeqCst) {
        return true;
    }
    finishing();
    *busy = false;
    false
}

/// List every account again, or `only_away` the ones that could not be reached. True when some account's key could not be read from the
/// vault.
fn rebuild(bridge: &CompanionBridge, only_away: bool) -> bool {
    let saved = ProviderStore::load().entries;
    // Which free tiers have their values kept: asked of the vault now, since the card's own
    // read may not have come back yet at start. What is read is kept where the card and the
    // gateway's check read it, so there is one answer.
    let began = crate::wire::free_ai::read_began();
    if let Ok(Reply::Tails(tails)) = bridge.provider_keys(Op::Tails, VAULT_TIMEOUT) {
        crate::wire::free_ai::note_kept(tails, began);
    }
    let (kept, off) = crate::wire::free_ai::kept_and_off();
    let list = account::accounts(&saved, FREE_TIERS, &kept, &off);
    // The accounts are known now; their models follow, which can take a while. This list can be
    // older than a change made while the vault was read: the second pass (`AGAIN`) corrects it,
    // and the gateway's check at each call (`shared::refusal`) holds in the meantime.
    *ACCOUNTS.write().unwrap_or_else(|e| e.into_inner()) = list.clone();
    let vault = |id: &str| vault_value(bridge, id);
    let before = catalogue();
    let as_it_was = |a: &Account| before.accounts.iter().find(|old| only_away && !old.away && old.account == a.id && old.endpoint == models::endpoint(a));
    let (built, waits): (Vec<AccountModels>, Vec<bool>) =
        list.iter().map(|a| as_it_was(a).map_or_else(|| list_one(a, &saved, &vault), |old| (old.clone(), false))).unzip();
    let catalogue = Catalogue { accounts: built, at: chrono::Utc::now().timestamp() };
    if let Err(e) = store::save(&store::path(), &catalogue) {
        tracing::warn!(error = %e, "the model catalogue was not cached");
    }
    tracing::info!(accounts = catalogue.accounts.len(), models = catalogue.models().count(), "AI accounts listed");
    install(list, catalogue);
    waits.into_iter().any(|w| w)
}

/// Put a list and its catalogue where every surface reads them, and tell the listeners. The
/// listing's last step and [`shared::prune_to_shared`] end here; `rebuild` also writes the list
/// once, early, before the models are listed.
pub(crate) fn install(list: Vec<Account>, catalogue: Catalogue) {
    READ.store(true, Ordering::SeqCst);
    *ACCOUNTS.write().unwrap_or_else(|e| e.into_inner()) = list;
    *CATALOGUE.write().unwrap_or_else(|e| e.into_inner()) = Some(catalogue);
    for f in LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        f();
    }
}

/// Tests only: no wait for the vault is pending, after its job was dropped from the queue.
#[cfg(test)]
pub(crate) fn forget_vault_wait_for_test() {
    WAITING_FOR_THE_VAULT.store(false, Ordering::SeqCst);
}

/// Wait until no listing is running or waiting to run again.
#[cfg(test)]
pub(crate) fn wait_idle_for_test() {
    let end = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if !*REFRESHING.lock().unwrap_or_else(|e| e.into_inner()) && !AGAIN.load(Ordering::SeqCst) {
            return;
        }
        assert!(std::time::Instant::now() < end, "the listing did not end");
    }
}

/// One account's models, and whether its key was waiting on a shut vault.
fn list_one(a: &Account, saved: &[crate::wire::settings::ProviderStoreEntry], vault: &dyn Fn(&str) -> Option<String>) -> (AccountModels, bool) {
    if models::needs_no_listing(a, FREE_TIERS) {
        return (models::build(a, FREE_TIERS, None), false);
    }
    let (mut out, waits) = match keys::resolve(a, saved, vault) {
        Ok(r) => {
            let auth = keys::auth_for(a, r.key.as_deref());
            let listed = crate::wire::provider_models::list_with_source(&a.provider_type, &r.base_url, r.key.as_deref(), auth);
            let native = matches!(listed, Ok((_, true)));
            let mut out = models::build(a, FREE_TIERS, Some(listed.map(|(models, _)| models)));
            out.ollama |= native;
            (out, false)
        }
        Err(why) => {
            let mut out = models::build(a, FREE_TIERS, None);
            out.listing = models::Listing::Failed(why.to_string());
            (out, why == keys::Missing::Vault)
        }
    };
    if a.local || out.away || waits {
        if let Some(old) = catalogue().accounts.iter().find(|old| old.account == a.id) {
            if out.away || waits {
                out.keep(old);
            }
            if a.local {
                out.carry_origins(old);
            }
        }
    }
    (out, waits)
}

/// Native evidence only. Neither a missing cache nor a saved pick is a listing.
pub(crate) fn origin(account: &Account, model: &str) -> (bool, Option<bool>) {
    let known = |c: &Catalogue| {
        let Some(group) = c.accounts.iter().find(|a| a.account == account.id) else { return (false, None) };
        if group.endpoint != models::endpoint(account) { return (false, None); }
        let name = models::ollama_name(model);
        let remote = group.models.iter().find_map(|m| (models::ollama_name(&m.model) == name).then_some(m.remote).flatten())
            .or_else(|| group.remembered.get(name).copied().flatten());
        (group.ollama, remote)
    };
    if let Some(c) = CATALOGUE.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return known(c);
    }
    known(&catalogue())
}

#[cfg(test)]
mod ask_again;
