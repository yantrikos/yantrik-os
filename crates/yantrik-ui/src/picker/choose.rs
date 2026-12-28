//! Only local picker presses can take a model and change sharing together.
use super::{
    decision::{Pick, CHANGED},
    *,
};
use crate::wire::{harness, settings::ProviderStoreEntry};
use std::cell::{Cell, RefCell};

thread_local! {
    static TICKET: Cell<u64> = const { Cell::new(0) };
    static QUESTION: RefCell<Option<(u64, Instant, Pick)>> = const { RefCell::new(None) };
    static STARTING: Cell<Option<Instant>> = const { Cell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static WAITING: Cell<u32> = const { Cell::new(0) };
    static RETURN: RefCell<Option<Added>> = const { RefCell::new(None) };
}

pub(crate) fn changing() -> bool {
    BUSY.get()
}

/// No change is running and nothing waits for one any more: the queue's message, which came later, may go.
pub(crate) fn settled() -> bool {
    !BUSY.get() && WAITING.get() == 0
}

/// Words that were on their way to a mind when its change began. They go once, to the mind they were for and never behind a lock;
/// otherwise nothing is sent, that is said, and what the person typed is back in the box. A New chat lets them go, as the queue does.
pub(crate) fn wait_out(ui: &slint::Weak<App>, text: &str, shown: bool, typed: bool, send: impl FnOnce() + 'static) {
    let (ui, text, mind, transcript) = (ui.clone(), text.to_string(), active_id(), crate::streaming::transcript());
    WAITING.set(WAITING.get() + 1);
    slint::Timer::single_shot(Duration::from_millis(200), move || {
        WAITING.set(WAITING.get().saturating_sub(1));
        match after_wait(transcript == crate::streaming::transcript(), mind == active_id(), locked()) {
            Waited::Send => send(),
            Waited::LetGo => {}
            Waited::Back => {
                crate::streaming::say(&ui, (!shown).then_some(text.as_str()), "desktop", crate::forward_question::BACK);
                if let Some(ui) = ui.upgrade().filter(|_| typed && !locked()) {
                    crate::forward_question::restore_draft(&ui, &text);
                }
            }
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
enum Waited {
    Send,
    LetGo,
    Back,
}

fn after_wait(same_chat: bool, same_mind: bool, locked: bool) -> Waited {
    match (same_chat, same_mind && !locked) {
        (false, _) => Waited::LetGo,
        (true, true) => Waited::Send,
        (true, false) => Waited::Back,
    }
}

pub(crate) fn locked() -> bool {
    crate::session_lock::lock_asked_or_up() || crate::vault_unlock::screen_locked()
}

fn active_id() -> Option<String> {
    harness::host().map(|host| host.active_id())
}

pub(super) fn on_gateway(home: &std::path::Path, id: &str) -> bool {
    crate::provider_handoff::uses_gateway(home, id)
        && (id != "mind" || crate::provider_handoff::still_on_gateway(id, harness::host().and_then(|h| h.announced_detail(id)).as_deref()))
}

pub(super) fn live(id: &str) -> Result<Pick, String> {
    let active = active_id().ok_or(CHANGED)?;
    let mut mind = minds_for_render().into_iter().find(|m| m.id == active && m.attached).ok_or(CHANGED)?;
    mind.on_gateway = if active == harness::BUILTIN_ID { crate::direct::uses_gateway(&home()) } else { on_gateway(&home(), &active) };
    Pick::read(&mind, id)
}

fn clear(ui: &App) {
    QUESTION.with(|q| q.take());
    let g = ui.global::<PickerState>();
    g.set_pick_ticket("".into());
    g.set_pick_title("".into());
    g.set_pick_words("".into());
}

fn begin(ui: &App, bridge: &Arc<CompanionBridge>, id: &str, from_save: bool) {
    if locked() || BUSY.get() {
        return;
    }
    clear(ui);
    let g = ui.global::<PickerState>();
    g.set_legacy(false);
    g.set_pick_notice("".into());
    let pick = match live(id) {
        Ok(p) => p,
        Err(e) => {
            if from_save {
                g.set_pick_notice(e.into());
            } else {
                g.set_pick_title("Choose another model".into());
                g.set_pick_words(e.into());
            }
            return;
        }
    };
    if pick.words.is_empty() {
        run(ui, bridge, pick);
        return;
    }
    let n = TICKET.get().wrapping_add(1);
    TICKET.set(n);
    g.set_pick_title(pick.title.clone().into());
    g.set_pick_words(pick.words.clone().into());
    g.set_pick_ticket(n.to_string().into());
    QUESTION.with(|q| q.replace(Some((n, Instant::now(), pick))));
    if from_save {
        g.set_show_question_id(g.get_show_question_id().wrapping_add(1));
    }
}

fn accept(n: u64, ticket: &str, elapsed: Duration, locked: bool, active: Option<&str>, mind: &str) -> bool {
    !locked && active == Some(mind) && elapsed >= Duration::from_millis(300) && ticket == n.to_string()
}

/// Every message waits while a change runs, so a change always ends: one that breaks is one that failed.
fn to_its_end(change: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(change)).unwrap_or_else(|_| Err("The model could not be changed. Try again.".into()))
}

fn run(ui: &App, bridge: &Arc<CompanionBridge>, pick: Pick) {
    if BUSY.replace(true) {
        return;
    }
    let g = ui.global::<PickerState>();
    g.set_pick_notice(format!("{} is changing to {}…", pick.name, yantrik_invisible::shown_text(&pick.model.name)).into());
    let (weak, bridge) = (ui.as_weak(), bridge.clone());
    std::thread::spawn(move || {
        let result = to_its_end(|| {
            pick.execute()?;
            *lock(&SEEN) = Some((Instant::now(), minds_seen_fresh()));
            crate::wire::harness_provider::pick_changed();
            Ok(())
        });
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            BUSY.set(false);
            let Some(ui) = weak.upgrade() else { return };
            let g = ui.global::<PickerState>();
            match result {
                Ok(()) => {
                    g.set_pick_notice("".into());
                    if !locked() && active_id().as_deref() == Some(&pick.mind) {
                        g.set_focus_after_pick(g.get_focus_after_pick().wrapping_add(1));
                    }
                }
                Err(reason) => {
                    crate::wire::lens_queue::switch_failed(&ui);
                    g.set_pick_notice(reason.into());
                }
            }
            crate::wire::runs_on_card::publish(&ui);
            crate::wire::ai_accounts_card::render(&ui);
            render(&ui, &bridge);
        });
    });
}

pub(super) fn opened(ui: &App) {
    RETURN.with(|r| r.take());
    clear(ui);
    ui.global::<PickerState>().set_legacy(false);
    if !BUSY.get() {
        ui.global::<PickerState>().set_pick_notice("".into());
    }
}

pub(super) fn wire(ui: &App, bridge: &Arc<CompanionBridge>) {
    let g = ui.global::<PickerState>();
    let (weak, b) = (ui.as_weak(), bridge.clone());
    g.on_choose_model(move |id| {
        if let Some(ui) = weak.upgrade() {
            begin(&ui, &b, &id, false);
        }
    });
    let (weak, b) = (ui.as_weak(), bridge.clone());
    g.on_answer_pick(move |ticket, yes| {
        let Some(ui) = weak.upgrade() else { return true };
        if !yes || locked() {
            clear(&ui);
            return true;
        }
        let chosen =
            QUESTION.with(|q| q.borrow_mut().take_if(|(n, at, p)| accept(*n, &ticket, at.elapsed(), locked(), active_id().as_deref(), &p.mind)));
        let Some((_, _, pick)) = chosen else { return false };
        clear(&ui);
        run(&ui, &b, pick);
        true
    });
}

pub(super) fn add(ui: &App) {
    if locked() || BUSY.get() {
        return;
    }
    RETURN.with(|r| r.take());
    ui.invoke_add_provider();
    ui.global::<crate::ProviderForm>().set_from_chat(true);
    ui.set_settings_provider_panel_open(true);
}

struct Added {
    mind: String,
    entry: String,
    address: String,
    model: String,
    at: Instant,
}

impl Added {
    fn saved(entry: &ProviderStoreEntry, mind: &str) -> Self {
        Self {
            mind: mind.into(),
            entry: entry.id.clone(),
            address: crate::wire::provider_models::openai_base(&entry.base_url),
            model: entry.model.clone(),
            at: Instant::now(),
        }
    }

    fn expired(&self) -> bool {
        locked() || active_id().as_deref() != Some(self.mind.as_str()) || self.at.elapsed() > Duration::from_secs(90)
    }

    fn listed(&self) -> Option<String> {
        let a = ai_accounts::accounts().into_iter().find(|a| a.entry.as_deref() == Some(self.entry.as_str()) && a.base_url == self.address)?;
        let id = ai_accounts::models::gateway_id(&a.id, &self.model);
        ai_accounts::catalogue().find(&id).map(|_| id)
    }
}

pub(crate) fn saved(ui: &App, entry: &ProviderStoreEntry, mind: &str, share: bool) {
    if locked() || active_id().as_deref() != Some(mind) {
        return;
    }
    let g = ui.global::<PickerState>();
    if !share {
        g.set_pick_notice(if crate::direct::uses_gateway(&home()) {
            "Account saved without sharing. The built-in companion uses Yantrik models.".into()
        } else {
            "Account saved for the built-in companion only.".into()
        });
        return;
    }
    g.set_pick_notice("Account saved. Checking the model…".into());
    if !menu::chat_model(&entry.model) || entry.model.is_empty() {
        g.set_pick_notice("Account saved. Choose a chat model from the model menu.".into());
        return;
    }
    RETURN.with(|r| r.replace(Some(Added::saved(entry, mind))));
}

pub(super) fn after_listing(ui: &App, bridge: &Arc<CompanionBridge>) {
    let Some(added) = RETURN.with(|r| r.take()) else { return };
    // Saving first prunes the previous list, which also notifies listeners.
    // Wait for the actual listing containing this entry, endpoint and model.
    if added.expired() {
        ui.global::<PickerState>().set_pick_notice(CHANGED.into());
    } else if let Some(id) = added.listed() {
        begin(ui, bridge, &id, true);
    } else {
        RETURN.with(|r| r.replace(Some(added)));
    }
}

pub(crate) fn chat_opened(ui: &App) {
    let g = ui.global::<PickerState>();
    g.set_legacy(false);
    if locked()
        || active_id().as_deref() != Some("mind")
        || on_gateway(&home(), "mind")
        || crate::provider_handoff::uses_own_models(&home(), "mind")
    {
        return;
    }
    let shown = choices::path().with_file_name("mind-connection-shown");
    if crate::private_file::write(&shown, b"1\n", crate::private_file::Publish::CreateOnly, || Ok(())).is_ok() {
        g.set_legacy(true);
    }
}

pub(crate) fn starting(ui: &App) {
    STARTING.set(Some(Instant::now()));
    ui.global::<PickerState>().set_pick_notice("Starting Yantrik Mind\u{2026}".into());
}

pub(crate) fn poll(ui: &App) {
    if RETURN.with(|r| r.borrow_mut().take_if(|added| added.expired())).is_some() {
        ui.global::<PickerState>().set_pick_notice("Account saved. Choose a model when it is available.".into());
    }
    if let Some(at) = STARTING.get() {
        let g = ui.global::<PickerState>();
        if g.get_pick_notice() != "Starting Yantrik Mind\u{2026}" {
            STARTING.set(None);
        } else if active_id().as_deref() == Some("mind") || at.elapsed() > Duration::from_secs(45) {
            STARTING.set(None);
            g.set_pick_notice(if active_id().as_deref() == Some("mind") {
                "".into()
            } else {
                "Yantrik Mind has not started yet. Check Minds in Settings.".into()
            });
        }
    }
    if locked() || QUESTION.with(|q| q.borrow().as_ref().is_some_and(|(_, _, p)| active_id().as_deref() != Some(&p.mind))) {
        clear(ui);
    }
    let g = ui.global::<PickerState>();
    if g.get_legacy() && active_id().as_deref() != Some("mind") {
        g.set_legacy(false);
    }
}

#[test]
fn choose_here_only_a_live_local_confirmation_counts() {
    let press = |ticket, ms, locked, mind| accept(7, ticket, Duration::from_millis(ms), locked, Some(mind), "mind");
    assert!(press("7", 300, false, "mind"));
    assert!(!press("7", 299, false, "mind"));
    assert!(!press("7", 301, true, "mind"));
    assert!(!press("7", 301, false, "mind2"));
    assert!(!press("6", 301, false, "mind"));
    assert!(!press("Use it", 301, false, "mind"));
}

#[test]
fn choose_here_ignore_old_listing_and_other_endpoints_after_save() {
    let _home = crate::test_home::Home::new("picker_add_wait");
    let (catalogue, accounts) = super::tests::fixture();
    let mut added =
        Added { mind: "mind".into(), entry: "a1".into(), address: accounts[0].base_url.clone(), model: "o4-mini".into(), at: Instant::now() };
    ai_accounts::set_listing_for_test(vec![], Default::default());
    assert!(added.listed().is_none());
    ai_accounts::set_listing_for_test(accounts, catalogue);
    assert_eq!(added.listed().as_deref(), Some("openai/o4-mini"));
    added.address.push_str("/other");
    assert!(added.listed().is_none());
    ai_accounts::set_listing_for_test(vec![], Default::default());
}

#[test]
fn choose_here_a_change_that_breaks_is_one_that_failed() {
    assert_eq!(to_its_end(|| Ok(())), Ok(()));
    assert_eq!(to_its_end(|| Err("no".into())), Err("no".into()));
    assert!(to_its_end(|| panic!("broke")).unwrap_err().contains("could not be changed"));
}

#[test]
fn choose_here_a_typed_stop_does_not_wait_for_the_change() {
    use crate::wire::lens_queue::{waits_for_the_change as waits, Enter};
    assert!(waits(&Enter::Send, true, "hello") && waits(&Enter::Queue, true, "hello"));
    assert!(!waits(&Enter::Stop, true, "stop"));
    assert!(!waits(&Enter::Send, true, " /new") && !waits(&Enter::Send, false, "hello"));
    // Every road to a mind: the composer, the hand-over behind the lane and the cards, and Try again.
    let chat = include_str!("../wire/chat.rs");
    let hand_over = chat.split_once("fn hand_over(").unwrap().1;
    assert!(hand_over.find("choose::changing()").unwrap() < hand_over.find("harness::host()").unwrap());
    assert!(hand_over.split_once("harness::host()").unwrap().0.contains("starts_with('/')"), "a command never waits");
    let retry = include_str!("../wire/agents.rs").split_once("fn press_retry(").unwrap().1;
    assert!(retry.find("choose::changing()").unwrap() < retry.find("retry::press(").unwrap());
}

#[test]
fn choose_here_words_on_their_way_go_to_the_mind_they_were_for_and_never_behind_a_lock() {
    assert_eq!(after_wait(true, true, false), Waited::Send);
    assert_eq!(after_wait(true, false, false), Waited::Back);
    assert_eq!(after_wait(true, true, true), Waited::Back);
    assert_eq!(after_wait(false, true, false), Waited::LetGo);
    // What waits here came first: the queue's message waits for it.
    let mut q = crate::wire::lens_queue::Queue::default();
    q.hold("later", &crate::agents::AgentId::new("mind", crate::agents::AgentId::MAIN), "Yantrik Mind", 3, true, || 0);
    WAITING.set(1);
    assert!(q.due(|_| false, 3).is_none());
    WAITING.set(0);
    assert!(q.due(|_| false, 3).is_some());
}

#[test]
fn choose_here_messages_wait_for_the_switch_and_never_fall_back_to_the_previous_provider() {
    use crate::agents::AgentId;
    let mut q = crate::wire::lens_queue::Queue::default();
    let agent = AgentId::new("mind", AgentId::MAIN);
    for success in [true, false] {
        BUSY.set(true);
        q.hold("hello", &agent, "Yantrik Mind", 3, true, || 0);
        assert!(q.due(|_| false, 3).is_none());
        BUSY.set(false);
        if success {
            assert_eq!(q.due(|_| false, 3).unwrap().text, "hello");
        } else {
            assert_eq!(q.after_failed_switch().unwrap().text, "hello");
        }
        assert!(q.due(|_| false, 3).is_none());
    }
    q.hold("another turn", &agent, "Yantrik Mind", 3, true, || 0);
    assert!(q.after_failed_switch().is_none());
    assert!(q.held().is_some());
}
