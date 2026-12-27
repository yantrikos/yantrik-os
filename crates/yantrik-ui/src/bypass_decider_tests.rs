//! #1687, round 2: Bypass works like Claude Code's bypass mode. The modes are Plan, Ask, Auto and
//! Bypass; Bypass asks nothing and records everything; a session rule is the agent's own; ending
//! Bypass clears the rules. The shell is the one decider (`Modes::decide`), and the bridge asks it.

use crate::mind_mode::{Bypass, Declared, Decision, Mode, Modes};
use crate::taint_ask::resolve_in;
use serde_json::json;
use std::time::{Duration, Instant};

const HERMES: &str = "hermes:main";
const PI: &str = "pi:c-7f3a91";
const DELETE: &str = "Take an event off the calendar. It is not recoverable";

/// What an agent's `terminal.run`, `send_mail` and a delete for good are to the table.
fn the_three() -> [(&'static str, &'static str, &'static str, Declared); 3] {
    [
        ("terminal", "run", "sensitive", Declared { cannot_be_undone: false, open_ended: true, take_back: false, kind: None, own: yantrik_ipc_transport::make_list::Own::NOTHING }),
        ("shell", "send_mail", "sensitive", Declared::default()),
        ("calendar", "delete_event", "sensitive", Declared::from_purpose(DELETE)),
    ]
}

fn in_mode(mode: Mode, now: Instant) -> Modes {
    let mut modes = Modes::new(Mode::Ask);
    modes.person_set_mode(mode, Bypass::Hour, now, 0);
    modes
}

/// Through the bridge: `request_approval`'s table, then the taint (`resolve_in`), as the handler runs them.
fn through_the_bridge(modes: &Modes, agent: &str, app: &str, action: &str, grade: &str, declared: Declared, tainted: bool, now: Instant) -> Decision {
    let table = modes.decide(agent, grade, app, action, declared, "dangerous", now);
    let flag = json!(tainted);
    let purposes = if declared.cannot_be_undone { DELETE } else { "" };
    resolve_in(table, modes.mode(now) == Mode::Bypass, tainted.then_some(&flag), tainted, app, action, purposes, false)
}

#[test]
fn in_bypass_terminal_run_send_mail_and_delete_for_good_run_with_no_card_and_each_is_recorded() {
    let now = Instant::now();
    let modes = in_mode(Mode::Bypass, now);
    for tainted in [false, true] {
        for (app, action, grade, declared) in the_three() {
            let got = through_the_bridge(&modes, HERMES, app, action, grade, declared, tainted, now);
            // `unasked: true` is what has the shell write the line (`unasked_audit::at_decision`), whole.
            assert_eq!(got, Decision::Run { unasked: true }, "{app}.{action} tainted={tainted}: no card, and written down");
        }
    }
    // Everything above a read is recorded; a read changes nothing and is not.
    assert_eq!(modes.decide(HERMES, "safe", "calendar", "list", Declared::default(), "dangerous", now), Decision::Run { unasked: false });
    assert_eq!(modes.decide(HERMES, "dangerous", "files", "move", Declared::default(), "dangerous", now), Decision::Run { unasked: true });
}

#[test]
fn bypass_still_stops_at_the_walls_and_raises_no_card_for_them() {
    let now = Instant::now();
    let bypass = in_mode(Mode::Bypass, now);
    // The machine's ceiling: refused, not asked.
    let over = bypass.decide(HERMES, "dangerous", "shell", "agent_run", Declared::default(), "standard", now);
    assert!(matches!(over, Decision::Refuse { ref why } if why.contains("tool_permission")), "{over:?}");
    // Plan refuses.
    let plan = in_mode(Mode::Plan, now).decide(HERMES, "sensitive", "terminal", "run", Declared::default(), "dangerous", now);
    assert!(matches!(plan, Decision::Refuse { ref why } if why.contains("plan mode")), "{plan:?}");
    // And nothing it says raises a card: the old "asked even in Bypass" path is gone.
    let source = include_str!("taint_ask.rs");
    assert!(!source.contains("pub fn asked_in_bypass_because"), "no card in Bypass says why it is one");
    assert!(!include_str!("control_approvals.rs").contains("Asked even in Bypass"));
}

#[test]
fn in_auto_routine_actions_run_and_destructive_or_outward_ones_ask() {
    let now = Instant::now();
    let auto = in_mode(Mode::Auto, now);
    let routine = through_the_bridge(&auto, HERMES, "files", "move", "sensitive", Declared::default(), false, now);
    assert!(matches!(routine, Decision::Run { .. }), "routine: {routine:?}");
    let list = through_the_bridge(&auto, HERMES, "calendar", "list", "safe", Declared::default(), false, now);
    assert_eq!(list, Decision::Run { unasked: false });
    // Destructive: the app says it cannot be undone. Outward: mail, and a command that runs anything.
    for (app, action, grade, declared) in the_three() {
        let got = through_the_bridge(&auto, HERMES, app, action, grade, declared, false, now);
        assert_eq!(got, Decision::Ask, "{app}.{action} asks in Auto");
    }
    // A tainted call asks in Auto too; Auto is not Bypass.
    let tainted = through_the_bridge(&auto, HERMES, "files", "move", "sensitive", Declared::default(), true, now);
    assert!(matches!(tainted, Decision::Run { .. }), "not a sink, so the taint does not apply: {tainted:?}");
    let command = through_the_bridge(&auto, HERMES, "shell", "agent_run", "sensitive", Declared::default(), true, now);
    assert_eq!(command, Decision::Ask);
}

#[test]
fn in_ask_allow_for_this_session_covers_that_agent_and_action_only() {
    let now = Instant::now();
    let mut ask = in_mode(Mode::Ask, now);
    let run = Declared { cannot_be_undone: false, open_ended: true, take_back: false, kind: None, own: yantrik_ipc_transport::make_list::Own::NOTHING };
    assert_eq!(ask.decide(HERMES, "sensitive", "terminal", "run", run, "dangerous", now), Decision::Ask, "before the press");
    ask.person_add_rule_at(HERMES, "terminal", "run", "sensitive", "Run a command. What it runs can do anything you can.", now).unwrap();
    assert_eq!(ask.decide(HERMES, "sensitive", "terminal", "run", run, "dangerous", now), Decision::Run { unasked: true }, "that agent, that action");
    assert_eq!(ask.decide(PI, "sensitive", "terminal", "run", run, "dangerous", now), Decision::Ask, "another agent still asks");
    assert_eq!(ask.decide("", "sensitive", "terminal", "run", run, "dangerous", now), Decision::Ask, "and so does a caller that runs as no agent");
    assert_eq!(ask.decide(HERMES, "sensitive", "terminal", "send_input", run, "dangerous", now), Decision::Ask, "another action asks");
    // The shell publishes the agent beside the rule, for the door and the bridge.
    let doc: serde_json::Value = serde_json::from_str(&crate::mind_mode::policy_json(&ask, now, 0)).unwrap();
    assert_eq!(doc["session_rules"][0]["agent"], HERMES);
    // A second agent's press makes a second rule, not a wider one.
    ask.person_add_rule_at(PI, "terminal", "run", "sensitive", "Run a command. What it runs can do anything you can.", now).unwrap();
    assert_eq!(ask.rules().len(), 2);
    assert_eq!(ask.decide(PI, "sensitive", "terminal", "run", run, "dangerous", now), Decision::Run { unasked: true });
}

#[test]
fn plan_refuses_everything_above_a_read_whoever_asks() {
    let now = Instant::now();
    let mut plan = in_mode(Mode::Plan, now);
    plan.person_add_rule_at(HERMES, "files", "move", "sensitive", "Move it.", now).ok();
    for agent in [HERMES, PI, ""] {
        for (app, action, grade, declared) in the_three() {
            let got = plan.decide(agent, grade, app, action, declared, "dangerous", now);
            assert!(matches!(got, Decision::Refuse { .. }), "{agent}/{app}.{action}: {got:?}");
        }
    }
    assert_eq!(plan.decide(HERMES, "safe", "calendar", "list", Declared::default(), "dangerous", now), Decision::Run { unasked: false });
}

#[test]
fn ending_bypass_clears_the_session_rules_and_so_does_its_time_running_out() {
    let t0 = Instant::now();
    let rule = |m: &mut Modes, now| m.person_add_rule_at(HERMES, "files", "move", "sensitive", "Move it.", now).unwrap();

    // The person's Stop (the bar's one press), landing back in Auto.
    let mut modes = in_mode(Mode::Auto, t0);
    rule(&mut modes, t0);
    modes.person_set_mode(Mode::Bypass, Bypass::Minutes15, t0, 1);
    assert_eq!(modes.rules().len(), 1, "going up keeps what the person already allowed");
    modes.person_set_mode(modes.previous(t0), Bypass::Hour, t0 + Duration::from_secs(60), 61);
    assert!(modes.rules().is_empty(), "Stop clears them, even back at Auto");
    assert_eq!(modes.mode(t0 + Duration::from_secs(60)), Mode::Auto);

    // The clock running out.
    let mut modes = in_mode(Mode::Auto, t0);
    modes.person_set_mode(Mode::Bypass, Bypass::Minutes15, t0, 1);
    rule(&mut modes, t0 + Duration::from_secs(5));
    let after = t0 + Duration::from_secs(16 * 60);
    assert!(modes.rules_at(after).is_empty(), "no rule answers once the time is up, before any tick folds it back");
    assert_eq!(modes.decide(HERMES, "sensitive", "files", "move", Declared::default(), "dangerous", after), Decision::Run { unasked: true }, "Auto runs a routine action anyway");
    assert!(modes.lapse(after));
    assert!(modes.rules().is_empty(), "the lapse clears them");
    assert!(!modes.cleared().is_empty(), "and the menu's line says which");

    // From the socket: a mind lowering Bypass to Auto ends it the same way, and can never raise.
    let mut modes = in_mode(Mode::Bypass, t0);
    rule(&mut modes, t0);
    assert_eq!(modes.lower_from_socket(Mode::Auto, t0).unwrap(), Mode::Auto);
    assert!(modes.rules().is_empty());
    assert!(modes.lower_from_socket(Mode::Bypass, t0).is_err(), "Bypass is never entered from the socket");
}

#[test]
fn the_socket_name_is_bypass_all_and_the_old_bypass_is_auto() {
    assert_eq!(Mode::parse("bypass_all"), Some(Mode::Bypass));
    assert_eq!(Mode::Bypass.as_str(), "bypass_all");
    assert_eq!(Mode::parse("bypass"), Some(Mode::Auto), "never looser than it was");
    assert_eq!(
        Mode::ALL.map(Mode::label),
        ["Plan", "Ask", "Auto", "Bypass"],
        "the words the person sees"
    );
    assert!(Mode::Bypass.is_bypass() && !Mode::Auto.is_bypass());
}
