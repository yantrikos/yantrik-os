//! A tainted outward action raises the card in every mode, bar the one answer a conversation gives
//! in plain Bypass (#1521).
//!
//! The MCP bridge (`deploy/yantrik-os/yos-mcp`) knows when a conversation has read the person's
//! private state, and then a hand-off to another mind, a command, or a web address it has not
//! been to can carry that state out. It says so on `request_approval` with `tainted: true`.
//!
//! # Full bypass asks nothing
//!
//! Full bypass (`bypass_all`) answers `Run` to everything under the machine's ceiling, taint
//! included (the owner's decision D on #1353, 22 November 2026: it had been the one named
//! exception). In every other mode a tainted call that the table would run is asked instead,
//! whatever session rule or standing rule covers it, and never run unasked.
//!
//! # One answer per conversation (#1521)
//!
//! In plain Bypass the person may answer a tainted command's card with "Allow for the rest of this
//! conversation" (`conversation_allow`). From then on [`resolve_in`] runs that conversation's tainted
//! *commands* unasked, each audited with its whole arguments. It ends with the conversation or when the
//! mode leaves Bypass. Hand-offs, new web addresses, always-asked and can't-be-undone actions are
//! untouched, and so is every other mode.
//!
//! # What this cannot do
//!
//! - **Loosen anything.** It turns `Run` into `Ask` and touches nothing else. A refusal (plan
//!   mode, the machine's ceiling, a grade this OS does not define) stands; no card is raised for
//!   what no answer could allow.
//! - **Run anything.** An `Ask` meets `approvals::request`, which refuses at once when approvals
//!   are off for a test run (`never_ask`) or the card cannot be shown whole (`approval_bounds`).
//!   Those are refusals with their reasons, never a run.
//! - **Widen a grant.** The grant a card mints is the store's, bound to the exact app, action and
//!   arguments and spent once. `tainted` is not an argument of the action and is not in the grant.
//! - **Be claimed by a mind to gain anything.** A caller that sets it on its own call has asked
//!   for a card, which can only tighten. It is honoured only for the classes it is defined for
//!   ([`is_sink`]): a flag on a calendar delete is ignored, so a caller cannot raise caller-worded
//!   cards for anything it likes in full bypass.
//!
//! # The shell's own record
//!
//! The flag is the bridge's. The shell also keeps each harness's taint record (`taint_scope`), and
//! [`resolve`] ORs it in for a caller the shell follows (a believed `<harness>:main` token), so for
//! that caller the card does not depend on the caller declaring anything. A caller with no token
//! (Hermes and OpenClaw start their bridge with none) or a sub-agent is one the shell cannot place
//! in a conversation, so its record is not consulted: those get the card only from the bridge's
//! flag, and a caller that skips the bridge entirely and declares nothing gets what the mode gives.

use crate::mind_mode::Decision;
use yantrik_ipc_transport::gate::{always_asks, fetches_address, leaves_machine, open_ended};

/// Hand-offs to another mind, and commands: mirrored from `HANDOFFS` and `COMMANDS` in
/// `yos-mcp`, which the selftest holds to this list.
pub const SINKS: [(&str, &str); 8] = [
    ("shell", "new_agent"),
    ("shell", "send_to_agent"),
    ("shell", "hand_off"),
    ("shell", "send_message"),
    ("terminal", "run"),
    ("terminal", "send_input"),
    ("shell", "agent_run"),
    ("shell", "agent_input"),
];

/// Is this call one a taint is defined for: a hand-off, a command, the browser's `go`, or an action
/// that declares itself one in its published purpose (runs what it is given, leaves the machine,
/// fetches an address). `app` is the name the app publishes under.
pub fn is_sink(app: &str, action: &str, purposes: &str) -> bool {
    SINKS.contains(&(app, action))
        || (matches!(app, "browser" | "chromium") && action == "go")
        || open_ended(purposes)
        || leaves_machine(purposes)
        || fetches_address(purposes).is_some()
}

/// What `request_approval` decides once the taint is applied: the table's `decision`, made an `Ask`
/// if the call is a sink and either the caller says it is tainted (`flag`) or the shell's own record
/// of the caller's conversation (`shell_record`) says it has read private state.
pub fn resolve(
    decision: Decision,
    full_bypass: bool,
    flag: Option<&serde_json::Value>,
    shell_record: bool,
    app: &str,
    action: &str,
    purposes: &str,
) -> Decision {
    resolve_in(decision, full_bypass, flag, shell_record, app, action, purposes, false)
}

/// Is this call a command: it runs what it is given, and names no address to fetch. A hand-off to
/// another mind, a web address and an action that only sends are not (#1521).
pub fn is_command(app: &str, action: &str, purposes: &str) -> bool {
    let named = matches!((app, action), ("terminal", "run" | "send_input") | ("shell", "agent_run" | "agent_input"));
    (named || open_ended(purposes)) && fetches_address(purposes).is_none() && !matches!(app, "browser" | "chromium")
}

/// As [`resolve`], with one more answer: `conversation_allowed` is true only in plain Bypass, for a
/// conversation whose person pressed "Allow for the rest of this conversation" (#1521). A tainted
/// *command* then runs unasked and is audited, as in full bypass. Nothing else moves: a hand-off, a
/// new web address, what the app says cannot be undone and what it always asks about stay asked, and
/// `ask` and `auto` never get here with it true.
#[allow(clippy::too_many_arguments)]
pub fn resolve_in(
    decision: Decision,
    full_bypass: bool,
    flag: Option<&serde_json::Value>,
    shell_record: bool,
    app: &str,
    action: &str,
    purposes: &str,
    conversation_allowed: bool,
) -> Decision {
    // Full bypass asks nothing (#1353, decision D): the taint card is not raised there.
    let tainted = !full_bypass && (flagged(flag) || shell_record) && is_sink(app, action, purposes);
    // An action that declares itself the person's to allow every time (#1124, H1: a workshop
    // grant) is asked in every mode but full bypass on the strength of the declaration, with no conversation's
    // record needed: the same turn of `Run` into `Ask`, and nothing else changes.
    // Full bypass asks nothing, "any approvals" included (#1353, decision D and the owner's answer
    // on #1357): an action that declares it is the person's to allow every time runs there too, and
    // is always written to the audit, whatever grade its table row gave.
    // A call the caller flags as tainted is audited the same way, whatever its grade: it is the
    // bridge saying it waived its own taint refusal (a web `go` or `type`), and no unasked action
    // may go unrecorded.
    // The shell's own record of the caller's conversation too (#1357, round 4): a sink that every
    // other mode would have asked about is audited, whatever its grade.
    if full_bypass && (always_asks(purposes) || flagged(flag) || (shell_record && is_sink(app, action, purposes))) {
        return match decision {
            Decision::Run { .. } => Decision::Run { unasked: true },
            other => other,
        };
    }
    if tainted && conversation_allowed && !always_asks(purposes) && is_command(app, action, purposes) {
        return match decision {
            Decision::Run { .. } => Decision::Run { unasked: true },
            other => other,
        };
    }
    settle(decision, tainted || always_asks(purposes))
}

/// Plain Bypass asks nothing for a command in the agent's own space, tainted scope or not (#1687):
/// the conversation's answer (#1521) is no longer needed there. Every other mode still needs it.
/// Hand-offs, addresses, always-asked and cannot-be-undone actions are untouched (see [`resolve_in`]).
pub fn command_runs_unasked(plain_bypass: bool, conversation_answered: bool) -> bool {
    plain_bypass || conversation_answered
}

/// Why a card is raised in plain Bypass, in words for the card ("this sends mail"); None outside
/// Bypass, where a card is the ordinary case and needs no apology (#1687).
pub fn asked_in_bypass_because(plain_bypass: bool, app: &str, action: &str, purposes: &str, cannot_be_undone: bool) -> Option<String> {
    if !plain_bypass {
        return None;
    }
    Some(if always_asks(purposes) || yantrik_ipc_transport::always_asked::always_asked(app, action) {
        "the person allows this one every time, in every mode".to_string()
    } else if cannot_be_undone {
        "this cannot be undone".to_string()
    } else if leaves_machine(purposes) {
        "this leaves the machine".to_string()
    } else if fetches_address(purposes).is_some() {
        "this opens an address not visited before, from a session that has read private state".to_string()
    } else {
        "this hands work on from a session that has read private state".to_string()
    })
}

/// Whether the request says its call is tainted. Only a boolean `true` (or the text `true`, as a
/// command line spells it) counts; anything else is an untainted call, decided exactly as before.
pub fn flagged(value: Option<&serde_json::Value>) -> bool {
    match value {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// The table's decision, with the taint applied: a tainted `Run` is an `Ask`.
pub fn settle(decision: Decision, tainted: bool) -> Decision {
    match decision {
        Decision::Run { .. } if tainted => Decision::Ask,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind_mode::{Bypass, Declared, Mode, Modes};
    use serde_json::json;
    use std::time::Instant;

    const GRADES: [&str; 4] = ["safe", "standard", "sensitive", "dangerous"];

    fn in_mode(mode: Mode, now: Instant) -> Modes {
        let mut modes = Modes::new(Mode::Ask);
        modes.person_set_mode(mode, Bypass::Hour, now, 0);
        // A session rule that covers the action, to show a rule does not answer a tainted call.
        modes.person_add_rule_at("shell", "agent_run", "standard", "Run a command.", now).unwrap();
        modes
    }

    #[test]
    fn a_tainted_run_with_no_conversation_answer_is_asked_in_every_mode_and_nothing_else_changes() {
        let now = Instant::now();
        for mode in Mode::ALL {
            let modes = in_mode(mode, now);
            for grade in GRADES {
                for declared in [Declared::default(), Declared { cannot_be_undone: false, open_ended: true, take_back: false, kind: None }] {
                    let table = modes.decide(grade, "shell", "agent_run", declared, "dangerous", now);
                    // Not tainted: exactly the table.
                    assert_eq!(settle(table.clone(), false), table, "{mode:?}/{grade}");
                    let settled = settle(table.clone(), true);
                    match table {
                        Decision::Refuse { .. } | Decision::Ask => {
                            assert_eq!(settled, table, "{mode:?}/{grade}: a refusal and an ask stand")
                        }
                        Decision::Run { .. } => {
                            assert_eq!(settled, Decision::Ask, "{mode:?}/{grade}: never run unasked")
                        }
                    }
                    assert!(!matches!(settled, Decision::Run { .. }), "{mode:?}/{grade}: a tainted call is never a Run");
                }
            }
        }
    }

    /// #1521: plain Bypass, a tainted command, and the conversation's one answer.
    #[test]
    fn the_conversations_answer_runs_tainted_commands_in_plain_bypass_and_nothing_else() {
        let now = Instant::now();
        let yes = json!(true);
        let bypass = in_mode(Mode::Bypass, now);
        for grade in ["safe", "standard", "sensitive"] {
            let table = bypass.decide(grade, "shell", "agent_run", Declared::default(), "dangerous", now);
            assert_eq!(resolve_in(table, false, Some(&yes), false, "shell", "agent_run", "", false), Decision::Ask, "{grade}: before the answer");
            for (app, action, purposes) in [
                ("shell", "agent_run", ""),
                ("terminal", "run", ""),
                ("terminal", "send_input", ""),
                ("shell", "agent_input", ""),
                ("scripts", "run", "Run it. What it runs can do anything you can."),
            ] {
                let table = bypass.decide(grade, app, action, Declared::default(), "dangerous", now);
                assert_eq!(resolve_in(table, false, Some(&yes), false, app, action, purposes, true), Decision::Run { unasked: true }, "{app}.{action}/{grade}: after the answer, audited");
            }
            // Still asked after the answer: a hand-off, a new web address, an action that only sends.
            for (app, action, purposes) in [
                ("shell", "new_agent", ""),
                ("shell", "send_to_agent", ""),
                ("shell", "hand_off", ""),
                ("shell", "send_message", ""),
                ("browser", "go", ""),
                ("download-manager", "add", "Download a URL. It fetches the address in `url`."),
                ("shell", "report_problem", "Send it. What it is given may leave this machine."),
            ] {
                let table = bypass.decide(grade, app, action, Declared::default(), "dangerous", now);
                assert_eq!(resolve_in(table, false, Some(&yes), false, app, action, purposes, true), Decision::Ask, "{app}.{action}/{grade}");
            }
        }
        // What cannot be undone and what always asks stay asked, answer or not.
        let table = bypass.decide("sensitive", "terminal", "run", Declared { cannot_be_undone: true, open_ended: true, take_back: false, kind: None }, "dangerous", now);
        assert_eq!(resolve_in(table, false, Some(&yes), false, "terminal", "run", "", true), Decision::Ask);
        let always = yantrik_ipc_transport::gate::ALWAYS_ASKS;
        let table = bypass.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert_eq!(resolve_in(table, false, Some(&yes), false, "shell", "agent_run", always, true), Decision::Ask);
        // The Pi path: no flag from the bridge, only the shell's own record of the Lens conversation.
        let table = bypass.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert_eq!(resolve_in(table.clone(), false, None, true, "shell", "agent_run", "", false), Decision::Ask, "Pi, before the answer");
        assert_eq!(resolve_in(table, false, None, true, "shell", "agent_run", "", true), Decision::Run { unasked: true }, "Pi, after it");
        // An untainted call is the table's answer, and a refusal stands.
        let table = bypass.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert_eq!(resolve_in(table.clone(), false, None, false, "shell", "agent_run", "", true), table);
        let plan = in_mode(Mode::Plan, now).decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert!(matches!(resolve_in(plan, false, Some(&yes), true, "shell", "agent_run", "", true), Decision::Refuse { .. }));
    }

    /// Ask and Auto never take the answer, whatever is passed: the flag is only ever true in plain Bypass.
    #[test]
    fn the_answer_does_not_loosen_a_tainted_command_in_ask_or_auto() {
        let now = Instant::now();
        let yes = json!(true);
        for mode in [Mode::Ask, Mode::Auto] {
            let table = in_mode(mode, now).decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
            // The table asks or runs per mode; a tainted run is asked unless the answer is given, and
            // the answer is only ever given in plain Bypass (`conversation_allow::allowed_now`).
            assert_eq!(resolve(table, false, Some(&yes), false, "shell", "agent_run", ""), Decision::Ask, "{mode:?}");
        }
    }

    #[test]
    fn full_bypass_runs_a_tainted_call_and_plan_still_refuses_it() {
        let now = Instant::now();
        let full = in_mode(Mode::BypassAll, now);
        let table = full.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert!(matches!(table, Decision::Run { .. }), "what bypass_all did: {table:?}");
        assert_eq!(resolve(table, true, None, true, "shell", "agent_run", ""), Decision::Run { unasked: true }, "full bypass asks nothing (#1353)");
        // A call tainted only by the shell's own record is audited at a grade that would not ask (#1357, round 4)...
        let low = full.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert_eq!(resolve(low, true, None, true, "shell", "agent_run", ""), Decision::Run { unasked: true });
        // ...and one that is no sink, with no flag, is an ordinary run, as before.
        let calm = full.decide("safe", "calendar", "list", Declared::default(), "dangerous", now);
        assert_eq!(resolve(calm, true, None, true, "calendar", "list", "Lists events."), Decision::Run { unasked: false });
        let plan = in_mode(Mode::Plan, now);
        let refused = settle(plan.decide("standard", "shell", "agent_run", Declared::default(), "dangerous", now), true);
        assert!(matches!(refused, Decision::Refuse { ref why } if why.contains("plan mode")), "{refused:?}");
        // The machine's ceiling stands too: nothing a card could not satisfy is shown.
        let over = settle(full.decide("dangerous", "shell", "agent_run", Declared::default(), "standard", now), true);
        assert!(matches!(over, Decision::Refuse { ref why } if why.contains("tool_permission")), "{over:?}");
    }

    /// #1124 H1: `workshop_create` raises a card in every mode but full bypass (#1357), a session rule covering it or
    /// not, with no taint and no flag: the declaration alone does it. The card offers no session rule.
    #[test]
    fn a_workshop_grant_is_asked_in_every_mode_but_full_bypass_whatever_rule_covers_it() {
        let now = Instant::now();
        let action = crate::control_workshop::specs().into_iter().find(|a| a.name == "workshop_create").unwrap();
        for mode in [Mode::Ask, Mode::Auto, Mode::Bypass, Mode::BypassAll] {
            let mut modes = Modes::new(Mode::Ask);
            modes.person_set_mode(mode, Bypass::Hour, now, 0);
            modes.person_add_rule_at("shell", "workshop_create", "sensitive", "Ask for a workshop.", now).ok();
            let table = modes.decide("sensitive", "shell", "workshop_create", Declared::default(), "dangerous", now);
            if mode == Mode::BypassAll {
                continue; // asked nothing: see below
            }
            assert_eq!(resolve(table, false, None, false, "shell", "workshop_create", &action.description), Decision::Ask, "{mode:?}");
        }
        // The same action without the declaration would have run in bypass: the declaration is what asks.
        assert!(matches!(
            resolve(full_bypass_run(), false, None, false, "shell", "workshop_create", "Ask for a workshop."),
            Decision::Run { .. }
        ));
        assert!(!crate::approvals::may_offer_session_rule("sensitive", &action.description), "no standing yes is offered");
        // Full bypass asks nothing: the declaration runs there, and is audited even at a grade that
        // would not have asked in `ask` mode (#1357, round 3).
        for grade in ["standard", "sensitive"] {
            let table = in_mode(Mode::BypassAll, now).decide(grade, "shell", "workshop_create", Declared::default(), "dangerous", now);
            assert_eq!(resolve(table, true, None, false, "shell", "workshop_create", &action.description), Decision::Run { unasked: true }, "{grade}");
        }
    }

    #[test]
    fn only_a_true_flag_is_a_taint() {
        assert!(flagged(Some(&json!(true))));
        assert!(flagged(Some(&json!("true"))));
        assert!(!flagged(Some(&json!(false))));
        assert!(!flagged(Some(&json!("false"))));
        assert!(!flagged(Some(&json!(1))));
        assert!(!flagged(Some(&json!(null))));
        assert!(!flagged(None));
    }

    fn full_bypass_run() -> Decision {
        let now = Instant::now();
        in_mode(Mode::BypassAll, now).decide("sensitive", "shell", "agent_run", Declared::default(), "dangerous", now)
    }

    /// The behaviour of the handler's decision: a flagged sink asks everywhere but full bypass,
    /// which asks nothing (#1353, decision D), and anything short of a true flag does not.
    #[test]
    fn resolve_asks_a_flagged_sink_except_in_full_bypass() {
        assert!(matches!(full_bypass_run(), Decision::Run { .. }), "what bypass_all did");
        let yes = json!(true);
        for (app, action, purposes) in [
            ("shell", "agent_run", ""),
            ("terminal", "run", ""),
            ("shell", "send_to_agent", ""),
            ("browser", "go", ""),
            ("scripts", "run", "Run it. What it runs can do anything you can."),
            ("shell", "report_problem", "Send it. What it is given may leave this machine."),
            ("download-manager", "add", "Download a URL. It fetches the address in `url`."),
        ] {
            assert_eq!(resolve(full_bypass_run(), false, Some(&yes), false, app, action, purposes), Decision::Ask, "{app}.{action}");
            assert_eq!(resolve(full_bypass_run(), false, None, true, app, action, purposes), Decision::Ask, "{app}.{action} by the shell's own record");
            assert_eq!(resolve(full_bypass_run(), true, Some(&yes), true, app, action, purposes), full_bypass_run(), "{app}.{action}: full bypass runs it");
        }
        // Not tainted, or not a sink: the table's answer, unchanged.
        assert_eq!(resolve(full_bypass_run(), false, None, false, "shell", "agent_run", ""), full_bypass_run());
        assert_eq!(resolve(full_bypass_run(), false, Some(&json!(false)), false, "shell", "agent_run", ""), full_bypass_run());
        assert_eq!(resolve(full_bypass_run(), false, Some(&yes), true, "calendar", "delete_event", "Delete it."), full_bypass_run(), "a flag on a calendar delete is ignored");
        assert_eq!(resolve(full_bypass_run(), false, Some(&yes), false, "notes", "append", "Add text."), full_bypass_run());
        // And plan mode still refuses a flagged sink.
        let now = Instant::now();
        let plan = in_mode(Mode::Plan, now).decide("sensitive", "shell", "agent_run", Declared::default(), "dangerous", now);
        assert!(matches!(resolve(plan, false, Some(&yes), true, "shell", "agent_run", ""), Decision::Refuse { .. }));
    }

    /// The handler calls `resolve` before it branches, with the request's own `tainted` argument and
    /// the shell's record of the caller, and declares the argument. Read from the source as the other
    /// wiring tests here are: `resolve` itself is covered by behaviour above, and this holds the one
    /// line that connects it (a different key, `settle(.., false)` or a dropped record changes the line).
    #[test]
    fn request_approval_is_wired_to_resolve() {
        let source = include_str!("control_approvals.rs");
        let wired = "crate::taint_ask::resolve_in(table, full_bypass, args.get(\"tainted\"), crate::control_taint_scope::caller_has_read_private(), &app, &action, &published_purpose, crate::taint_ask::command_runs_unasked(crate::mind_mode::current() == crate::mind_mode::Mode::Bypass, crate::conversation_allow::allowed_now()))";
        let call = source.find(wired).expect("request_approval must call taint_ask::resolve as written here");
        let branch = source.find("match decision {").expect("the handler branches on the decision");
        assert!(call < branch, "the taint must be applied before the handler branches on the decision");
        assert!(source.contains("Param::flag(\"tainted\")"), "the argument must be declared on request_approval");
        assert!(!source.contains("taint_ask::settle("), "the handler goes through resolve, never settle directly");
    }

    #[test]
    fn the_sink_list_is_what_the_bridge_names() {
        let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
        for (app, action) in SINKS {
            assert!(bridge.contains(&format!("(\"{app}\", \"{action}\")")), "{app}.{action} is a sink in yos-mcp too");
        }
    }

    #[test]
    fn bypass_asks_nothing_for_a_tainted_command_and_still_asks_for_the_rest() {
        let flag = json!(true);
        let run = Decision::Run { unasked: false };
        // 1687: plain Bypass, tainted scope, a command: runs, audited, no conversation answer needed.
        let allowed = command_runs_unasked(true, false);
        assert!(allowed);
        for (app, action) in [("terminal", "run"), ("terminal", "send_input"), ("shell", "agent_run")] {
            assert_eq!(resolve_in(run.clone(), false, Some(&flag), true, app, action, "", allowed), Decision::Run { unasked: true });
        }
        // Another mode with no answer: still asked.
        assert_eq!(resolve_in(run.clone(), false, Some(&flag), true, "terminal", "run", "", command_runs_unasked(false, false)), Decision::Ask);
        // Hand-offs and always-asked actions still ask in Bypass.
        assert_eq!(resolve_in(run.clone(), false, Some(&flag), true, "shell", "send_to_agent", "", allowed), Decision::Ask);
        assert_eq!(resolve_in(run.clone(), false, None, false, "x", "y", "The person allows each one on a card, in every mode.", allowed), Decision::Ask);
        // Plan refuses regardless.
        let refuse = Decision::Refuse { why: "plan".into() };
        assert_eq!(resolve_in(refuse.clone(), false, Some(&flag), true, "terminal", "run", "", allowed), refuse);
    }

    #[test]
    fn the_card_in_bypass_says_why() {
        assert!(asked_in_bypass_because(false, "mail", "send", "", false).is_none());
        assert!(asked_in_bypass_because(true, "calendar", "delete_event", "It is not recoverable.", true).unwrap().contains("cannot be undone"));
        assert!(asked_in_bypass_because(true, "shell", "send_to_agent", "", false).unwrap().contains("private state"));
    }
}
