//! Settings → AI → Free AI accounts: the card that walks a person through the free tiers' sign-up
//! pages and takes each key into the vault (components/free_ai_card.slint).
//!
//! - `rows`: what the card shows, from what is known (pure, tested).
//! - `intake`: a key from the clipboard, shaped, checked with its provider, kept (tested).
//! - `store`: the keys on the companion's worker, reached only from the UI's own bridge.
//! - `choices`: what the person chose, kept across restarts (no key in it).
//!
//! The card draws from a cache of which values are kept, refreshed off the UI thread: the worker
//! can be in the middle of an answer for tens of seconds, and a click must not wait for it.

pub mod choices;
pub mod intake;
pub mod rows;
pub mod store;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::app_context::AppContext;
use crate::bridge::CompanionBridge;
use crate::clipboard::SharedHistory;
use crate::{App, FreeAiRow, FreeAiState, FreeAiValue};
use choices::Choices;
use intake::Step;
use rows::Session;
use store::{Op, Reply};

const WORKER_TIMEOUT: Duration = Duration::from_secs(30);

static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(Default::default);
/// Which values are kept, with their tails, as last read from the vault.
static KEPT: LazyLock<Mutex<BTreeMap<String, String>>> = LazyLock::new(Default::default);
/// Whether the vault has been read into `KEPT` at all: an empty `KEPT` that was never read says
/// nothing about which keys are kept.
static KEPT_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CHOICES: LazyLock<Mutex<Choices>> = LazyLock::new(|| Mutex::new(choices::load(&choices::path())));

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Which vault values are kept, and which tiers are switched off, as last read: what the AI
/// accounts list needs to know which free tiers are usable. No key.
pub(crate) fn kept_and_off() -> (std::collections::BTreeSet<String>, std::collections::BTreeSet<String>) {
    (lock(&KEPT).keys().cloned().collect(), lock(&CHOICES).off.clone())
}

/// Removals made so far, numbered, and which value each removed: a read of the vault that began
/// before a removal may still hold the removed value.
static REMOVALS: Mutex<(u64, Vec<(u64, String)>)> = Mutex::new((0, Vec::new()));

/// Taken just before the vault is read, and handed to [`note_kept`] with what the read found.
pub(crate) fn read_began() -> u64 {
    lock(&REMOVALS).0
}

/// What the vault says is kept, as just read (`began` is [`read_began`] from before the read). The
/// one writer of `KEPT` from a read: the card's own read and the accounts listing both end here.
/// A value removed after the read began is not written back as kept.
pub(crate) fn note_kept(mut tails: BTreeMap<String, String>, began: u64) {
    for (_, id) in lock(&REMOVALS).1.iter().filter(|(n, _)| *n > began) {
        tails.remove(id);
    }
    *lock(&KEPT) = tails;
    KEPT_READ.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether `KEPT` was ever read from the vault since the shell started. Until it was, "not kept"
/// means "not known yet", not "removed".
pub(crate) fn kept_known() -> bool {
    KEPT_READ.load(std::sync::atomic::Ordering::SeqCst)
}

/// The vault values just removed are no longer kept: said at once, before the vault is read again.
pub(crate) fn forget_kept(ids: &[&str]) {
    let mut removals = lock(&REMOVALS);
    let mut kept = lock(&KEPT);
    for id in ids {
        removals.0 += 1;
        let n = removals.0;
        removals.1.push((n, id.to_string()));
        kept.remove(*id);
    }
    // Only reads that began recently can be older than a removal.
    let excess = removals.1.len().saturating_sub(256);
    removals.1.drain(..excess);
}

/// Change what was chosen and keep it (no key in it). The one place `CHOICES` is written.
pub(crate) fn change_choices(change: impl FnOnce(&mut Choices)) {
    let mut c = lock(&CHOICES);
    change(&mut c);
    if let Err(e) = choices::save(&choices::path(), &c) {
        tracing::warn!(error = %e, "the free AI card's choices were not saved");
    }
}

/// A tier switched Off becomes On, and an On one Off.
pub(crate) fn toggle_tier(id: &str) {
    change_choices(|c| { if !c.off.remove(id) { c.off.insert(id.to_string()); } });
}

#[cfg(test)]
pub(crate) fn forget_read_for_test() {
    KEPT_READ.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
pub(crate) fn set_state_for_test(kept: &[&str], off: &[&str]) {
    note_kept(kept.iter().map(|k| (k.to_string(), "…abcd".to_string())).collect(), read_began());
    lock(&CHOICES).off = off.iter().map(|o| o.to_string()).collect();
}

#[derive(Clone)]
struct Wiring {
    ui: slint::Weak<App>,
    bridge: Arc<CompanionBridge>,
    history: SharedHistory,
}

pub fn wire(ui: &App, ctx: &AppContext) {
    let w = Wiring { ui: ui.as_weak(), bridge: ctx.bridge.clone(), history: ctx.clip_history.clone() };
    let g = ui.global::<FreeAiState>();

    let x = w.clone();
    g.on_start(move |id| x.start(&id));
    let x = w.clone();
    g.on_have_key(move |id| x.open_keys(&id));
    let x = w.clone();
    g.on_open_keys(move |id| x.open_keys(&id));
    let x = w.clone();
    g.on_replace(move |id| x.open_keys(&id));
    let x = w.clone();
    g.on_paste(move |value_id| x.paste(value_id.to_string()));
    let x = w.clone();
    g.on_skip(move |id| x.choose(|c| { c.skipped.insert(id.to_string()); c.stage.remove(id.as_str()); }));
    let x = w.clone();
    g.on_unskip(move |id| x.choose(|c| { c.skipped.remove(id.as_str()); }));
    let x = w.clone();
    g.on_toggle(move |id| {
        toggle_tier(&id);
        x.sharing_changed();
    });
    let x = w.clone();
    g.on_remove(move |id| { lock(&SESSION).confirm_remove = Some(id.to_string()); x.render(); });
    let x = w.clone();
    g.on_cancel_remove(move |_| { lock(&SESSION).confirm_remove = None; x.render(); });
    let x = w.clone();
    g.on_confirm_remove(move |id| x.remove(id.to_string()));
    let x = w.clone();
    g.on_set_expanded(move |open| { if let Some(ui) = x.ui.upgrade() { ui.global::<FreeAiState>().set_expanded(open); } });
    let x = w.clone();
    g.on_chip_pressed(move || x.chip());

    // The card was first drawn while the shell was still locked; it is drawn again when the vault
    // opens, and when the screen locks it again.
    let x = w.clone();
    let redraw: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let y = x.clone();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || y.render());
    });
    watch_vault(redraw.clone());
    let _ = REDRAW.set(redraw);

    w.render();
    w.refresh();
}

static REDRAW: std::sync::OnceLock<Arc<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Draw the card again, from any thread: the screen locked, so the vault is shut.
pub fn redraw() {
    if let Some(f) = REDRAW.get() {
        f();
    }
}

/// Draw the card again each time the vault opens. Nothing here subscribed before, so the card kept
/// saying "Unlock the credential vault" and its buttons stayed off after sign-in.
fn watch_vault(redraw: Arc<dyn Fn() + Send + Sync>) {
    yantrik_foundation::vault::opening::on_open(move || redraw());
}

/// Whether the card says the vault is locked: it is protected by a passphrase and not open now.
pub(crate) fn vault_locked(status: &crate::vault_unlock::Status) -> bool {
    status.protected && !status.unlocked
}

impl Wiring {
    /// Draw from what is known now.
    fn render(&self) {
        let card = rows::card(&lock(&CHOICES), &lock(&KEPT), &lock(&SESSION));
        // The clipboard is held (history paused, the model's clipboard tools refused) while a key
        // is awaited or being checked. Not after a refusal: a refused key that was key-shaped has
        // already been cleared from the clipboard, and holding on would keep history paused and
        // the clipboard tools refused for as long as the row is left (seen on VM 520, 1 Oct 2026).
        let held = card.rows.iter().any(|r| matches!(r.state, "waiting" | "checking"));
        crate::clipboard::hold_for_a_key(held);
        let status = crate::vault_unlock::cached_status();
        let Some(ui) = self.ui.upgrade() else { return };
        let g = ui.global::<FreeAiState>();
        let rows: Vec<FreeAiRow> = card.rows.iter().map(to_slint).collect();
        let (trains, clean): (Vec<FreeAiRow>, Vec<FreeAiRow>) = rows.iter().cloned().partition(|r| r.trains);
        g.set_clean_rows(ModelRc::new(VecModel::from(clean)));
        g.set_trains_rows(ModelRc::new(VecModel::from(trains)));
        g.set_rows(ModelRc::new(VecModel::from(rows)));
        g.set_summary(card.summary.into());
        g.set_next_line(card.next_line.into());
        g.set_next_id(card.next_id.into());
        g.set_next_name(card.next_name.into());
        g.set_chip_label(card.chip_label.into());
        g.set_chip_value_id(card.chip_value_id.into());
        g.set_vault_locked(vault_locked(&status));
    }

    /// Read which values are kept from the vault, off the UI thread, then draw.
    fn refresh(&self) {
        let x = self.clone();
        let _ = std::thread::Builder::new().name("free-ai-refresh".into()).spawn(move || {
            let began = read_began();
            if let Ok(Reply::Tails(tails)) = x.bridge.provider_keys(Op::Tails, WORKER_TIMEOUT) {
                note_kept(tails, began);
            }
            let y = x.clone();
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || y.render());
        });
    }

    fn choose(&self, change: impl FnOnce(&mut Choices)) {
        change_choices(change);
        self.render();
    }

    /// A tier switched, a key kept or removed: the account list, the catalogue, the picker and the
    /// runs-on line are refreshed now (`ai_accounts::shared`), and the card is drawn again.
    fn sharing_changed(&self) {
        crate::ai_accounts::shared::sharing_changed(self.bridge.clone());
        self.render();
    }

    fn start(&self, id: &str) {
        let Some(s) = yantrik_ml::provider::pool::signup::signup(id) else { return };
        // Where the sign-up page is the key page too (Google's), there is nothing between them.
        let same = s.values.first().is_some_and(|v| v.url == s.signup_url);
        if let Err(e) = crate::open_url::open_apart(s.signup_url) {
            tracing::warn!(provider = id, error = %e, "the sign-up page could not be opened");
        }
        let stage = if same { "waiting" } else { "sign-up-opened" };
        self.choose(|c| { c.stage.insert(id.to_string(), stage.to_string()); c.skipped.remove(id); });
    }

    fn open_keys(&self, id: &str) {
        let Some(s) = yantrik_ml::provider::pool::signup::signup(id) else { return };
        let kept = lock(&KEPT).clone();
        let pending = lock(&SESSION).pending_account.is_some();
        let next = s.values.iter().find(|v| !kept.contains_key(v.id) && !(v.id == "cloudflare_account" && pending)).or(s.values.last());
        if let Some(v) = next {
            if let Err(e) = crate::open_url::open_apart(v.url) {
                tracing::warn!(provider = id, error = %e, "the key page could not be opened");
            }
        }
        lock(&SESSION).rejected.remove(id);
        self.choose(|c| { c.stage.insert(id.to_string(), "waiting".to_string()); c.skipped.remove(id); });
    }

    fn paste(&self, value_id: String) {
        let Some((s, value)) = intake::value_of(&value_id) else { return };
        let provider = s.id.to_string();
        {
            let mut session = lock(&SESSION);
            if session.checking.is_some() {
                return; // one at a time
            }
            session.checking = Some(provider.clone());
            session.rejected.remove(&provider);
        }
        self.render();
        let x = self.clone();
        let spawned = std::thread::Builder::new().name("free-ai-paste".into()).spawn(move || {
            // However this ends, a panic included, the row stops saying "checking".
            let _done = Checking(x.clone());
            let Some(pasted) = intake::read_clipboard() else {
                lock(&SESSION).rejected.insert(
                    provider.clone(),
                    "The clipboard holds more than a key, or did not answer in time. Copy the key again, then press Paste. Nothing was sent or saved.".into(),
                );
                return;
            };
            let pending = lock(&SESSION).pending_account.clone();
            let step = intake::decide(&value_id, &pasted, pending.as_deref(), intake::check, |id, value| {
                x.bridge
                    .provider_keys(Op::Store { id: id.to_string(), value: value.to_string() }, WORKER_TIMEOUT)
                    .unwrap_or(Reply::NoAnswer)
            });
            // What was a key, kept or not, leaves history and the clipboard: history exactly, and
            // the clipboard only if it still holds that key (the person may have copied since).
            let was_a_key = yantrik_ml::provider::pool::signup::shape(value, &pasted).is_ok();
            if was_a_key {
                if let Ok(mut h) = x.history.lock() {
                    h.forget(&pasted);
                }
                if intake::read_clipboard().is_some_and(|now| now.trim() == pasted.trim()) {
                    intake::clear_clipboard();
                }
            }
            drop(pasted);
            {
                let mut session = lock(&SESSION);
                match &step {
                    Step::Kept { resting } => {
                        session.pending_account = None;
                        if *resting {
                            tracing::info!(provider = %provider, "a free AI key was kept; its provider is at its limit right now");
                        }
                    }
                    Step::AccountHeld(account) => session.pending_account = Some(account.clone()),
                    Step::NotKept(why) => {
                        session.rejected.insert(provider.clone(), why.clone());
                    }
                }
            }
            if matches!(step, Step::Kept { .. }) {
                lock(&CHOICES).stage.remove(&provider);
                let _ = choices::save(&choices::path(), &lock(&CHOICES));
                tracing::info!(provider = %provider, "a free AI key was checked with its provider and kept in the vault");
                // Offered at once, not at the next restart.
                crate::ai_accounts::shared::sharing_changed(x.bridge.clone());
            }
        });
        if spawned.is_err() {
            lock(&SESSION).checking = None;
            self.render();
        }
    }

    fn remove(&self, id: String) {
        lock(&SESSION).confirm_remove = None;
        let x = self.clone();
        let _ = std::thread::Builder::new().name("free-ai-remove".into()).spawn(move || {
            let ids: Vec<&str> = yantrik_ml::provider::pool::signup::signup(&id).map(|s| s.values.iter().map(|v| v.id).collect()).unwrap_or_default();
            let all_ids = ids.clone();
            let mut failed = None;
            for value_id in ids {
                match x.bridge.provider_keys(Op::Remove { id: value_id.to_string() }, WORKER_TIMEOUT) {
                    Ok(Reply::Done) => {}
                    Ok(Reply::Locked) => failed = Some("The key was not removed: the vault is locked. Unlock it, then remove it again."),
                    _ => failed = Some("The key may not have been removed: the vault did not answer. This row says Ready while it is still kept."),
                }
            }
            match failed {
                None => {
                    tracing::info!(provider = %id, "a free AI key was removed from the vault");
                    forget_kept(&all_ids);
                }
                Some(why) => {
                    tracing::warn!(provider = %id, "a free AI key could not be removed");
                    lock(&SESSION).rejected.insert(id.clone(), why.to_string());
                }
            }
            // Some values may be gone even when one failed: the vault is read, not assumed.
            crate::ai_accounts::shared::sharing_changed(x.bridge.clone());
            x.refresh();
        });
        self.render();
    }

    /// The status bar's chip: bring the card forward and paste what it named.
    fn chip(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let value_id = ui.global::<FreeAiState>().get_chip_value_id().to_string();
        if let Err(e) = crate::windows::raise_shell() {
            tracing::debug!(error = %e, "the shell could not be raised for the paste chip");
        }
        ui.set_settings_category(1);
        ui.set_current_screen(7);
        ui.invoke_navigate(7);
        if !value_id.is_empty() {
            self.paste(value_id);
        }
    }
}

/// Clears "checking" when a paste ends, however it ends, and redraws.
struct Checking(Wiring);

impl Drop for Checking {
    fn drop(&mut self) {
        lock(&SESSION).checking = None;
        self.0.refresh();
    }
}

fn to_slint(r: &rows::Row) -> FreeAiRow {
    let s = |t: &str| SharedString::from(t);
    FreeAiRow {
        id: s(&r.id),
        name: s(&r.name),
        state: s(r.state),
        state_words: s(&r.state_words),
        offer: s(&r.offer),
        needs: s(&r.needs),
        detail: s(&r.detail),
        trains: r.trains,
        on: r.on,
        values: ModelRc::new(VecModel::from(
            r.values.iter().map(|v| FreeAiValue { id: s(&v.id), label: s(&v.label), r#where: s(&v.where_), done: v.done }).collect::<Vec<_>>(),
        )),
        opt_out: s(&r.opt_out),
    }
}


#[cfg(test)]
mod card_source_tests {
    const CARD: &str = include_str!("../../../../yantrik-ui-slint/ui/components/free_ai_card.slint");

    /// A key never enters the card: every callback carries one id (or a bool) and nothing else,
    /// and no row field is a key.
    #[test]
    fn no_callback_on_the_card_can_carry_a_key() {
        let callbacks: Vec<&str> = CARD.lines().map(str::trim).filter(|l| l.starts_with("callback ")).collect();
        assert!(callbacks.len() >= 12, "{callbacks:?}");
        for c in callbacks {
            let args = c.split_once('(').and_then(|(_, rest)| rest.split_once(')')).map_or("", |(a, _)| a);
            assert!(matches!(args, "" | "string" | "bool"), "{c} carries more than an id");
        }
        let row = CARD.split("export struct FreeAiRow").nth(1).and_then(|s| s.split('}').next()).unwrap();
        for line in row.lines().map(str::trim).filter(|l| !l.starts_with("//") && l.contains(':')) {
            let field = line.split(':').next().unwrap().trim();
            assert!(!field.contains("key") && !field.contains("secret") && !field.contains("token"), "FreeAiRow has a field {field}");
        }
    }
}

#[cfg(test)]
mod vault_banner_tests {
    use super::*;
    use crate::vault_unlock::Status;

    fn status(protected: bool, unlocked: bool) -> Status {
        Status { protected, unlocked, why: None }
    }

    #[test]
    fn the_banner_is_for_a_protected_vault_that_is_shut() {
        assert!(vault_locked(&status(true, false)));
        assert!(!vault_locked(&status(true, true)), "open after sign-in: no banner");
        assert!(!vault_locked(&status(false, false)), "nothing to unlock");
    }

    #[test]
    fn the_card_is_drawn_again_when_the_vault_opens() {
        let drawn = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let d = drawn.clone();
        watch_vault(Arc::new(move || {
            d.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        crate::provider_vault::opened();
        assert!(drawn.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    }
}
