//! What choosing a mind does (#1759): one function every entry point calls.
//!
//! Split out of `harness.rs`, which is at its size cap. `harness::choose_mind` and
//! `harness::Chosen` are re-exported from there, so callers do not change.

use yantrik_harness::Host;

use super::harness::{catalogue_within, choose};
use crate::harness_catalogue::State;

/// What choosing a mind did.
#[derive(Debug, PartialEq, Eq)]
pub enum Chosen {
    /// It is attached and answers now.
    Answering,
    /// It is installed but stopped: the choice is remembered and its service is starting; it
    /// answers once attached (the host's choice is restored from the saved one).
    Starting,
}

/// The one place that decides what choosing a mind does (#1759). The Lens picker, Settings' *Use
/// this* (both through the shell's `use-harness` callback) and the `use_harness` control action
/// all call it.
pub fn choose_mind(host: &Host, id: &str) -> Result<Chosen, String> {
    let state = unattached_state(host, id);
    decide_choice(
        id,
        &state,
        &crate::wire::settings::chosen_mind(),
        || choose(host, id),
        crate::wire::settings::set_preferred_mind,
        || crate::harness_install::apply_mind_unit_change("start"),
    )
}

/// The catalogue state key for an unattached mind, empty otherwise.
fn unattached_state(host: &Host, id: &str) -> String {
    if host.list().iter().any(|e| e.id == id) {
        return String::new();
    }
    catalogue_within(crate::harness_catalogue::CACHE)
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"].as_str() == Some(id))
        .and_then(|r| r["state"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// [`choose_mind`]'s decision, apart from the machine it acts on.
fn decide_choice(
    id: &str,
    state: &str,
    chosen: &str,
    attempt: impl FnOnce() -> Result<(), String>,
    mut remember: impl FnMut(&str),
    mut start: impl FnMut(),
) -> Result<Chosen, String> {
    match attempt() {
        Ok(()) => {
            // Remembered, because choosing a mind is a decision about the machine and not about
            // this run of the shell.
            remember(id);
            Ok(Chosen::Answering)
        }
        Err(_) if crate::picker::menu::starts_when_chosen(id, state) => {
            if chosen == id {
                // Chosen before, but its service is down: remembering again changes nothing, so start it.
                if state != State::Starting.key() {
                    start();
                }
            } else {
                // Remembering the Mind as the choice starts its service.
                remember(id);
            }
            Ok(Chosen::Starting)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `decide_choice` for a mind that has not attached; returns what it did.
    fn stopped_choice(id: &str, state: &str, chosen: &str) -> (Result<Chosen, String>, Vec<String>, u32) {
        let (mut remembered, mut started) = (Vec::new(), 0);
        let out = decide_choice(id, state, chosen, || Err("not attached".into()), |i| remembered.push(i.to_string()), || started += 1);
        (out, remembered, started)
    }

    #[test]
    fn a_stopped_installed_mind_chosen_is_remembered_which_starts_it() {
        let (out, remembered, started) = stopped_choice("mind", State::Ready.key(), "hermes");
        assert_eq!(out, Ok(Chosen::Starting));
        assert_eq!(remembered, ["mind"]);
        assert_eq!(crate::harness_install::mind_unit_change("hermes", "hermes", &remembered[0]), Some("start"));
        assert_eq!(started, 0);
    }

    #[test]
    fn a_mind_chosen_before_but_stopped_is_started_directly() {
        for state in [State::Ready, State::Failed] {
            let (out, remembered, started) = stopped_choice("mind", state.key(), "mind");
            assert_eq!(out, Ok(Chosen::Starting));
            assert!(remembered.is_empty());
            assert_eq!(started, 1);
        }
    }

    #[test]
    fn choosing_the_same_mind_while_it_is_starting_does_not_start_it_twice() {
        let (out, remembered, started) = stopped_choice("mind", State::Starting.key(), "mind");
        assert_eq!(out, Ok(Chosen::Starting));
        assert!(remembered.is_empty());
        assert_eq!(started, 0);
    }

    #[test]
    fn a_mind_not_installed_or_another_harness_is_refused_not_started() {
        for (id, state) in [("mind", State::NotInstalled.key()), ("hermes", State::Ready.key())] {
            let (out, remembered, started) = stopped_choice(id, state, "");
            assert!(out.is_err());
            assert!(remembered.is_empty() && started == 0);
        }
    }

    #[test]
    fn an_attached_mind_is_chosen_and_remembered() {
        let mut remembered = Vec::new();
        let out = decide_choice("pi", "", "", || Ok(()), |i| remembered.push(i.to_string()), || panic!("no start"));
        assert_eq!(out, Ok(Chosen::Answering));
        assert_eq!(remembered, ["pi"]);
    }

    /// Every entry point reaches the one function.
    #[test]
    fn every_entry_point_calls_choose_mind() {
        let wire = include_str!("harness.rs");
        let at = wire.find("ui.on_use_harness(").unwrap();
        assert!(wire[at..].chars().take(400).collect::<String>().contains("choose_mind(&host, &id)"), "the shell callback (Settings' Use this)");
        let control = include_str!("../control.rs").split("#[cfg(test)]").next().unwrap();
        let at = control.find("Action::new(\"use_harness\"").unwrap();
        assert!(control[at..].chars().take(2500).collect::<String>().contains("wire::harness::choose_mind(host, &id)"), "the control action");
        assert!(!control[at..].chars().take(2500).collect::<String>().contains("harness::choose(host"), "no second path");
        let picker = include_str!("../picker/mod.rs");
        let at = picker.find("g.on_choose_mind(").unwrap();
        assert!(picker[at..].chars().take(1200).collect::<String>().contains("ui.invoke_use_harness(id)"), "the Lens picker goes through the callback");
    }
}
