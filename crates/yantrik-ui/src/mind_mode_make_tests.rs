//! #1554, make never change: each mode × a make, a change, a send and a delete.
use crate::mind_mode::{Declared, Decision, Mode, Modes, Bypass};
use std::time::Instant;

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

/// Ask me first: "Add Dentist on Tuesday at 3" is made with no card; "Move Dentist to 4" and the delete ask.
#[test]
fn in_ask_a_backed_make_runs_without_a_card_and_a_change_and_a_delete_ask() {
    let now = Instant::now();
    let ask = in_mode(Mode::Ask, now);
    assert_eq!(decide(&ask, "standard", "calendar", "add_event", Declared::default(), now), Decision::Run { unasked: false });
    assert_eq!(decide(&ask, "sensitive", "calendar", "update_event", Declared::default(), now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask);
}

/// A make whose app has no take-back asks, in the modes that ask; a session rule answers it like any other.
#[test]
fn a_make_with_no_take_back_asks_in_ask_and_auto_and_a_session_rule_answers_it() {
    let now = Instant::now();
    for (app, action) in [("notes", "new_note"), ("email", "compose")] {
        for mode in MODES {
            let modes = in_mode(mode, now);
            let d = decide(&modes, "standard", app, action, Declared::default(), now);
            match mode {
                Mode::Plan => assert!(matches!(d, Decision::Refuse { .. }), "plan: nothing is made"),
                Mode::Ask | Mode::Auto => assert_eq!(d, Decision::Ask, "{mode:?}: {app}.{action} has no take-back"),
                Mode::Bypass | Mode::BypassAll => assert!(matches!(d, Decision::Run { .. }), "{mode:?}"),
            }
        }
        let mut ruled = in_mode(Mode::Ask, now);
        ruled.person_add_rule_at(app, action, "standard", "Make one", now).unwrap();
        assert_eq!(decide(&ruled, "standard", app, action, Declared::default(), now), Decision::Run { unasked: true });
    }
}

/// In Look only nothing is made, backed or not.
#[test]
fn in_plan_nothing_is_made() {
    let now = Instant::now();
    let plan = in_mode(Mode::Plan, now);
    for (app, action) in [("calendar", "add_event"), ("notes", "new_note"), ("email", "compose")] {
        assert!(matches!(decide(&plan, "standard", app, action, Declared::default(), now), Decision::Refuse { .. }), "{app}.{action}");
    }
}

/// A change, a send and a delete ask in every mode below full bypass (plain bypass asks before what cannot be
/// undone and the always-asked list; a change graded `sensitive` is the table's own, unchanged by this rule).
#[test]
fn a_send_and_a_delete_ask_in_every_mode_below_full_bypass_and_a_change_in_ask() {
    let now = Instant::now();
    for mode in [Mode::Ask, Mode::Auto, Mode::Bypass] {
        let modes = in_mode(mode, now);
        assert_eq!(decide(&modes, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask, "{mode:?} send");
        assert_eq!(decide(&modes, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask, "{mode:?} delete");
    }
    // The make rule never quietens anything: a listed action's grade and its own words still decide first.
    let ask = in_mode(Mode::Ask, now);
    assert_eq!(decide(&ask, "sensitive", "calendar", "add_event", Declared::default(), now), Decision::Ask);
}
