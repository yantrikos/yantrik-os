//! #1554, make never change: each mode × a make, a change, a send and a delete.
use crate::mind_mode::{Bypass, Declared, Decision, Mode, Modes};
use std::time::Instant;
use yantrik_ipc_transport::make_list::MAKES;

const GONE: Declared = Declared { cannot_be_undone: true, open_ended: false };
const MODES: [Mode; 5] = [Mode::Plan, Mode::Ask, Mode::Auto, Mode::Bypass, Mode::BypassAll];

fn in_mode(mode: Mode, now: Instant) -> Modes {
    let mut modes = Modes::new(Mode::Ask);
    modes.person_set_mode(mode, Bypass::Hour, now, 0);
    modes
}

fn decide(modes: &Modes, grade: &str, app: &str, action: &str, declared: Declared, now: Instant) -> Decision {
    modes.decide(grade, app, action, declared, "dangerous", now)
}

/// Every listed make runs without a card in Ask and Auto, and is refused in Look only. A make whose app returns
/// no take-back asks (`unbacked`, tested end to end at the door in `yantrik-ipc-transport`, which the shell
/// reads the same way): the `take_back: false` arm below is live the day a flag in the list is turned off.
#[test]
fn every_listed_make_runs_without_a_card_in_ask_and_auto_while_it_has_a_take_back() {
    let now = Instant::now();
    for m in &MAKES {
        for mode in MODES {
            let d = decide(&in_mode(mode, now), "standard", m.app, m.action, Declared::default(), now);
            match (mode, m.take_back) {
                (Mode::Plan, _) => assert!(matches!(d, Decision::Refuse { .. }), "plan: nothing is made"),
                (Mode::Ask | Mode::Auto, true) => assert_eq!(d, Decision::Run { unasked: false }, "{mode:?}: {}.{}", m.app, m.action),
                (Mode::Ask | Mode::Auto, false) => assert_eq!(d, Decision::Ask, "{mode:?}: {}.{} has no take-back", m.app, m.action),
                (_, true) => assert_eq!(d, Decision::Run { unasked: false }),
                (_, false) => assert!(matches!(d, Decision::Run { .. })),
            }
        }
    }
}

/// Ask me first: "Add Dentist on Tuesday at 3" is made with no card; "Move Dentist to 4", the delete and "Send it
/// to Priya" ask.
#[test]
fn in_ask_a_make_runs_and_a_change_a_delete_and_a_send_ask() {
    let now = Instant::now();
    let ask = in_mode(Mode::Ask, now);
    assert_eq!(decide(&ask, "standard", "calendar", "add_event", Declared::default(), now), Decision::Run { unasked: false });
    assert_eq!(decide(&ask, "sensitive", "calendar", "update_event", Declared::default(), now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask);
}

/// A delete and a send ask in every mode below full bypass; the make rule never quietens anything: a listed
/// action's grade and its own words still decide first.
#[test]
fn a_send_and_a_delete_ask_in_every_mode_below_full_bypass() {
    let now = Instant::now();
    for mode in [Mode::Ask, Mode::Auto, Mode::Bypass] {
        let modes = in_mode(mode, now);
        assert_eq!(decide(&modes, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask, "{mode:?} send");
        assert_eq!(decide(&modes, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask, "{mode:?} delete");
    }
    assert_eq!(decide(&in_mode(Mode::Ask, now), "sensitive", "calendar", "add_event", Declared::default(), now), Decision::Ask);
}
