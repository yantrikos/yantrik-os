//! A local press can release one person's held message. No tool registration,
//! published question id, parser of chat replies or vault-open callback.
use std::cell::RefCell;
use std::sync::Arc;

use slint::ComponentHandle;
use yantrik_gateway::Sharing;

use crate::bridge::CompanionBridge;
use crate::gateway::forwards::Destination;
use crate::wire::{harness, harness_provider, settings};
use crate::{direct, held_question, provider_handoff, streaming, App};

pub const FIRST: &str = "Yantrik asks you first. Send a message from this desktop or choose in Settings under AI accounts.";
const ASSIGNED: &str = "Your message was not sent. Switch DeepSeek to Yantrik models to use your private model.";
pub(crate) const BACK: &str = "Your message was not sent.";
const ADD: &str = "Your message was not sent. Add a local model in Settings under AI accounts and choose it as your private model.";
const FAILED: &str = "Your choice could not be saved. Your message was not sent.";

struct Card {
    number: u64,
    appeared: std::time::Instant,
    mind: String,
    direct: bool,
    to: Destination,
}

thread_local! {
    static CARD: RefCell<Option<Card>> = const { RefCell::new(None) };
}

fn active() -> String {
    harness::host().map(|h| h.active_id()).unwrap_or_else(|| harness::BUILTIN_ID.into())
}

fn locked() -> bool {
    crate::session_lock::lock_asked_or_up() || crate::vault_unlock::screen_locked()
}

fn requested(mind: &str) -> Option<(Destination, bool)> {
    let home = harness_provider::home_dir();
    if mind == harness::BUILTIN_ID {
        if !direct::uses_gateway(&home) {
            return direct::destination().map(|d| (d, true));
        }
    } else if !provider_handoff::uses_gateway(&home, mind) {
        return harness_provider::assigned_destination(mind).map(|d| (d, true));
    }
    let (account, model) = crate::gateway::requested(mind)?;
    Destination::new(&account, &model).map(|d| (d, false))
}

/// An Ollama server may have come up since login. Retry a failed listing
/// once on opening chat. Until it answers the normal send guard still applies.
pub(crate) fn recheck(bridge: &Arc<CompanionBridge>) {
    use crate::ai_accounts::{self, models::Listing};
    thread_local! {
        static TRIED: RefCell<std::collections::HashSet<String>> = RefCell::new(Default::default());
    }
    if locked() || !ai_accounts::read() { return; }
    let Some((to, _)) = requested(&active()) else { return };
    if to.answer().is_some() || !ai_accounts::catalogue().accounts.iter()
        .any(|a| a.account == to.id && matches!(a.listing, Listing::Failed(_))) { return; }
    if TRIED.with(|s| s.borrow_mut().insert(to.address)) {
        ai_accounts::refresh(bridge.clone());
    }
}

pub(crate) fn pending(mind: &str) -> bool {
    requested(mind).is_some_and(|(d, _)| d.answer().is_none())
}

/// What the composer should say when the companion has no direct backend
/// or the local address would hide where the request goes.
pub(crate) fn destination_line(mind: &str) -> Option<String> {
    let (to, direct) = requested(mind)?;
    match to.answer() {
        None => Some("Yantrik asks you first.".into()),
        Some(Sharing::Share) => Some(to.line),
        Some(Sharing::Lane) if direct && mind == harness::BUILTIN_ID && direct::lane().is_some() => {
            Some("Your private model answers on this computer or your network.".into())
        }
        Some(_) if direct => Some("Nothing is sent. Choose a private model or allow sharing in Settings.".into()),
        _ => None,
    }
}

pub(crate) fn clear(ui: &App) {
    if let Some(card) = CARD.with(|c| c.take()) {
        held_question::discard(card.number);
    }
    ui.set_forward_line(Default::default());
    ui.set_forward_ticket(Default::default());
}

pub(crate) fn poll(ui: &App) {
    let Some((n, mind)) = CARD.with(|c| c.borrow().as_ref().map(|c| (c.number, c.mind.clone()))) else { return };
    if !held_question::waiting(n) || locked() || active() != mind {
        held_question::finish(n, &settings::chosen_mind(), || Some(BACK));
        clear(ui);
    }
}

pub(crate) fn before_send(
    mind: &str,
    weak: &slint::Weak<App>,
    bridge: &Arc<CompanionBridge>,
    text: &str,
    shown: bool,
    typed: bool,
    resume: impl FnOnce() + 'static,
) -> bool {
    let Some((to, direct)) = requested(mind) else { return false };
    let words = (!shown).then_some(text);
    if let Some(answer) = to.answer() {
        if !direct || answer == Sharing::Share {
            return false;
        }
        if mind == harness::BUILTIN_ID && answer == Sharing::Lane && direct::lane().is_some() && direct::connect(bridge).is_ok() {
            return false;
        }
        let why = if mind == harness::BUILTIN_ID { ADD } else { ASSIGNED };
        streaming::say(weak, words, "desktop", why);
        if typed && !locked() {
            if let Some(ui) = weak.upgrade() {
                ui.set_lens_input_text(text.into());
            }
        }
        return true;
    }
    if !typed || locked() {
        streaming::say(weak, words, "desktop", FIRST);
        return true;
    }
    let Some(ui) = weak.upgrade() else { return true };
    if held_question::let_go() {
        streaming::say(weak, None, "desktop", held_question::EARLIER_NOT_SENT);
    }
    streaming::say(weak, words, "desktop", "Waiting for your choice. Nothing has been sent.");
    let (weak, original) = (weak.clone(), text.to_owned());
    let number = held_question::put_for(text, &settings::chosen_mind(), true, move |instead| {
        if let Some(line) = instead {
            streaming::say(&weak, None, "desktop", line);
            if !locked() && line != held_question::OTHER_MIND && line != BACK {
                if let Some(ui) = weak.upgrade() {
                    restore_draft(&ui, &original);
                }
            }
        } else {
            resume();
        }
    });
    ui.set_forward_ticket(number.to_string().into());
    ui.set_forward_line(to.line.clone().into());
    CARD.with(|c| c.replace(Some(Card { number, appeared: std::time::Instant::now(), mind: mind.into(), direct, to })));
    true
}

fn decision(press: &str, lane: bool) -> (Option<Sharing>, Option<&'static str>) {
    match press {
        "Share" => (Some(Sharing::Share), None),
        "Keep it here" if lane => (Some(Sharing::Lane), None),
        "Keep it here" => (Some(Sharing::Off), Some(ADD)),
        _ => (None, Some("Your message is back in the composer. Nothing was sent.")),
    }
}

/// Both a dismissed permission card and a failed model change return
/// unsent words through the composer's fill path, preserving newer typing.
pub(crate) fn restore_draft(ui: &App, original: &str) {
    ui.set_lens_input_text(returned(original, &ui.get_lens_input_text()).into());
}

fn returned(original: &str, draft: &str) -> String {
    if draft.is_empty() {
        original.into()
    } else {
        format!("{original}\n{draft}")
    }
}
fn accept_after(n: u64, ticket: &str, blocked: bool, press: &str, ms: u128) -> bool {
    ms >= 300 && accept(n, ticket, blocked, press)
}

fn accept(number: u64, ticket: &str, blocked: bool, press: &str) -> bool {
    !blocked && ticket == number.to_string() && matches!(press, "Share" | "Keep it here" | "Not now")
}

pub(crate) fn wire(ui: &App, bridge: &Arc<CompanionBridge>) {
    let (weak, bridge) = (ui.as_weak(), bridge.clone());
    ui.on_forward_press(move |ticket, press| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(card) = CARD.with(|c| {
            c.borrow_mut().take_if(|card| accept_after(card.number, &ticket, locked(), &press, card.appeared.elapsed().as_millis()))
        }) else {
            return;
        };
        clear(&ui);
        held_question::finish(card.number, &settings::chosen_mind(), || {
            if locked() || card.mind != active() || crate::private_mode::is_on() {
                return Some(BACK);
            }
            let assigned = card.direct && card.mind != harness::BUILTIN_ID;
            let (choice, stop) = decision(&press, direct::lane().is_some());
            let Some(choice) = choice else { return stop };
            if card.to.remember(choice).is_err() {
                return Some(FAILED);
            }
            crate::wire::ai_accounts_card::render(&ui);
            crate::wire::runs_on_card::publish(&ui);
            crate::default_mind::settle_soon();
            // For Lane, re-enter hand_over first. It checks for a different pick and connects once.
            if assigned {
                if choice == Sharing::Lane && !provider_handoff::uses_gateway(&harness_provider::home_dir(), &card.mind) {
                    return Some(ASSIGNED);
                }
                return stop;
            }
            if card.direct && choice == Sharing::Lane {
                return stop;
            }
            if card.direct && direct::destination().as_ref() == Some(&card.to) && stop.is_none() {
                if let Err(why) = direct::connect(&bridge) {
                    return Some(why);
                }
            } else {
                direct::refresh(&bridge);
            }
            stop
        });
    });
}

#[test]
fn ask_once_only_the_live_local_press_can_send_or_save() {
    assert!(!accept(2, "2", true, "Share"));
    assert!(!accept(2, "1", false, "Share"));
    assert!(!accept(2, "agent/2", false, "Share"));
    assert!(!accept(2, "2", false, "share"));
    assert!(accept(2, "2", false, "Share"));
    assert_eq!(decision("Share", false), (Some(Sharing::Share), None));
    assert_eq!(decision("Keep it here", true), (Some(Sharing::Lane), None));
    assert_eq!(decision("Keep it here", false), (Some(Sharing::Off), Some(ADD)));
    let (write, back) = decision("Not now", true);
    assert!(write.is_none() && back.is_some());
}

#[cfg(test)]
mod ask_again {
    use super::*;
    #[test]
    fn a_fresh_card_does_not_take_the_previous_click() {
        assert!(!accept_after(1, "1", false, "Share", 299));
        assert!(accept_after(1, "1", false, "Share", 300));
    }
    #[test]
    fn a_draft_survives_not_now() {
        assert_eq!(returned("original", "new words"), "original\nnew words");
    }
}
