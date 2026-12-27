//! #1554, make never change: each mode × a make, a change, a send and a delete.
use crate::mind_mode::{Bypass, Declared, Decision, Mode, Modes};
use std::time::Instant;
use yantrik_ipc_transport::make_list::MAKES;

const GONE: Declared = Declared { cannot_be_undone: true, open_ended: false, take_back: false, kind: None, own: yantrik_ipc_transport::make_list::Own::NOTHING };
const MODES: [Mode; 5] = [Mode::Plan, Mode::Ask, Mode::Auto, Mode::Bypass, Mode::Bypass];

fn in_mode(mode: Mode, now: Instant) -> Modes {
    let mut modes = Modes::new(Mode::Ask);
    modes.person_set_mode(mode, Bypass::Hour, now, 0);
    modes
}

fn decide(modes: &Modes, grade: &str, app: &str, action: &str, declared: Declared, now: Instant) -> Decision {
    modes.decide("", grade, app, action, declared, "dangerous", now)
}

/// Every listed make whose app publishes its take-back (`Declared::take_back`) runs without a card in Ask and Auto,
/// and is refused in Look only. One whose app publishes none asks in Ask and Auto, and a session rule answers it
/// like any other `standard` ask; the bypasses run it, as they run everything not impossible to undo.
#[test]
fn a_listed_make_runs_without_a_card_only_while_its_app_publishes_the_take_back() {
    let now = Instant::now();
    let backed = Declared { take_back: true, ..Declared::default() };
    for m in &MAKES {
        for mode in MODES {
            let with = decide(&in_mode(mode, now), "standard", m.app, m.action, backed, now);
            let without = decide(&in_mode(mode, now), "standard", m.app, m.action, Declared::default(), now);
            match mode {
                Mode::Plan => assert!(matches!((&with, &without), (Decision::Refuse { .. }, Decision::Refuse { .. })), "plan: nothing is made"),
                Mode::Ask | Mode::Auto => {
                    assert_eq!(with, Decision::Run { unasked: false }, "{mode:?}: {}.{}", m.app, m.action);
                    assert_eq!(without, Decision::Ask, "{mode:?}: {}.{} publishes no take-back", m.app, m.action);
                }
                Mode::Bypass => {
                    assert!(matches!(with, Decision::Run { .. }) && matches!(without, Decision::Run { .. }), "{mode:?}");
                }
            }
        }
        let mut ruled = in_mode(Mode::Ask, now);
        ruled.person_add_rule_at("", m.app, m.action, "standard", "Make one", now).unwrap();
        assert_eq!(decide(&ruled, "standard", m.app, m.action, Declared::default(), now), Decision::Run { unasked: true }, "a session rule answers it");
    }
}

/// An action off the list is never quieted or tightened by `take_back`: a `standard` action of a table that declares no kinds runs in Ask either way,
/// and a `sensitive` one asks either way.
#[test]
fn the_take_back_flag_changes_nothing_for_an_action_off_the_list() {
    let now = Instant::now();
    let ask = in_mode(Mode::Ask, now);
    for flag in [false, true] {
        let declared = Declared { take_back: flag, ..Declared::default() };
        assert_eq!(decide(&ask, "standard", "notes", "append", declared, now), Decision::Run { unasked: false });
        assert_eq!(decide(&ask, "sensitive", "calendar", "update_event", declared, now), Decision::Ask);
    }
}

/// Ask: "Add Dentist on Tuesday at 3" is made with no card; "Move Dentist to 4", the delete and "Send it
/// to Priya" ask.
#[test]
fn in_ask_a_make_runs_and_a_change_a_delete_and_a_send_ask() {
    let now = Instant::now();
    let ask = in_mode(Mode::Ask, now);
    let backed = Declared { take_back: true, ..Declared::default() };
    assert_eq!(decide(&ask, "standard", "calendar", "add_event", backed, now), Decision::Run { unasked: false });
    assert_eq!(decide(&ask, "sensitive", "calendar", "update_event", Declared::default(), now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask);
    assert_eq!(decide(&ask, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask);
}

/// A delete and a send ask in every mode below full bypass; the make rule never quietens anything: a listed
/// action's grade and its own words still decide first.
#[test]
fn a_send_and_a_delete_ask_in_every_mode_below_full_bypass() {
    let now = Instant::now();
    for mode in [Mode::Ask, Mode::Auto] {
        let modes = in_mode(mode, now);
        assert_eq!(decide(&modes, "sensitive", "shell", "send_mail", Declared::default(), now), Decision::Ask, "{mode:?} send");
        assert_eq!(decide(&modes, "sensitive", "calendar", "delete_event", GONE, now), Decision::Ask, "{mode:?} delete");
    }
    assert_eq!(decide(&in_mode(Mode::Ask, now), "sensitive", "calendar", "add_event", Declared { take_back: true, ..Declared::default() }, now), Decision::Ask);
}

/// The bridge reads the same vectors (`yos-mcp-selftest-makes.py`): the shell and the bridge are held to one answer for
/// a listed make with and without its take-back, and the list in the file is the one the shell publishes.
#[test]
fn the_shell_answers_the_make_vectors_the_bridge_is_held_to() {
    let file: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/make-vectors.json")).unwrap();
    assert_eq!(file["make_list"], yantrik_ipc_transport::make_list::published(), "the vectors' list is the shell's");
    assert_eq!(crate::mind_mode::snapshot()["make_list"], file["make_list"], "and `describe shell` publishes it");
    let now = Instant::now();
    let mut covered = std::collections::BTreeSet::new();
    for v in file["vectors"].as_array().unwrap() {
        let (app, action) = (v["app"].as_str().unwrap(), v["action"].as_str().unwrap());
        let mode = Mode::parse(v["mode"].as_str().unwrap()).expect("a mode");
        let take_back = v["take_back"].as_bool().unwrap();
        let declared = Declared { take_back, ..Declared::default() };
        let mut modes = in_mode(mode, now);
        // The person's "Allow for this session", granted first: a fail-closed ask is answered like any other `standard` ask.
        let rule = v["rule"].as_bool().unwrap_or(false);
        if rule {
            modes.person_add_rule_at("", app, action, "standard", "Make one", now).unwrap();
        } else {
            covered.insert((app.to_string(), action.to_string(), mode.as_str(), take_back));
        }
        let got = match decide(&modes, v["grade"].as_str().unwrap(), app, action, declared, now) {
            Decision::Run { .. } => "run",
            Decision::Ask => "ask",
            Decision::Refuse { .. } => "refuse",
        };
        assert_eq!(got, v["expect"], "{}", v["id"]);
    }
    // The vectors cover every listed make in every mode, with and without its take-back: a make added to the list
    // without vectors fails here, not in a person's Ask.
    let mut wanted = std::collections::BTreeSet::new();
    for m in &MAKES {
        for mode in MODES {
            for take_back in [true, false] {
                wanted.insert((m.app.to_string(), m.action.to_string(), mode.as_str(), take_back));
            }
        }
    }
    assert_eq!(covered, wanted, "make-vectors.json must cover MAKES x every mode x take_back true and false");
}

/// #1576: what Ask does by the kind an action declares, held to the vectors the bridge answers
/// (`yos-mcp-selftest-kinds.py`). Both read one kind from the app's `describe`; neither keeps a list.
#[test]
fn the_shell_answers_the_kind_vectors_the_bridge_is_held_to() {
    use yantrik_ipc_contracts::action_kind::ActionKind;
    let file: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/kind-vectors.json")).unwrap();
    let now = Instant::now();
    let vectors = file["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 36);
    assert!(yantrik_ipc_contracts::action_kind::NOT_YET_DECLARED.contains(&"weather") && crate::mind_mode::snapshot()["kinds_not_declared"].as_array().is_some_and(|l| l.len() == yantrik_ipc_contracts::action_kind::NOT_YET_DECLARED.len()), "the shell publishes the list the vectors rely on");
    for v in vectors {
        let mode = Mode::parse(v["mode"].as_str().unwrap()).expect("a mode");
        let kind = v["kind"].as_str().map(|k| if k == "absent" { ActionKind::Change } else { ActionKind::parse(k).expect("a kind this OS defines") }); // "absent": declared nothing, counts as a change
        let declared = Declared { take_back: v["take_back"].as_bool().unwrap(), kind, ..Declared::default() };
        let got = match decide(&in_mode(mode, now), v["grade"].as_str().unwrap(), v["app"].as_str().unwrap(), v["action"].as_str().unwrap(), declared, now) {
            Decision::Run { .. } => "run",
            Decision::Ask => "ask",
            Decision::Refuse { .. } => "refuse",
        };
        assert_eq!(got, v["expect"], "{}", v["id"]);
    }
}

/// #2031: what Ask and Auto do with a correction by the facts the machine established, held to `own-vectors.json` (the
/// bridge, which asks the shell for them, is held to the same file in `yos-mcp-selftest-own.py`). A correction runs without
/// a card only with every fact true; plan refuses it, and the bypasses run it as they run any change.
#[test]
fn the_shell_answers_the_own_correction_vectors() {
    use yantrik_ipc_contracts::action_kind::ActionKind;
    use yantrik_ipc_transport::make_list::Own;
    let file: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/own-vectors.json")).unwrap();
    let now = Instant::now();
    let vectors = file["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 10);
    for v in vectors {
        let flag = |k: &str| v[k].as_bool().unwrap();
        let own = Own { made_here: flag("made_here"), untouched: flag("untouched"), inside: flag("inside"), persons_turn: flag("persons_turn"), untainted: flag("untainted") };
        let declared = Declared { take_back: flag("take_back"), own, kind: Some(ActionKind::Change), ..Declared::default() };
        let (app, action) = (v["app"].as_str().unwrap(), v["action"].as_str().unwrap());
        let runs = v["expect"] == "run";
        let in_ask = decide(&in_mode(Mode::Ask, now), "standard", app, action, declared, now);
        assert_eq!(in_ask, if runs { Decision::Run { unasked: false } } else { Decision::Ask }, "{} in Ask", v["id"]);
        // Auto runs a `standard` change as it always did, and writes down the ones Ask would have put a card up for.
        let in_auto = decide(&in_mode(Mode::Auto, now), "standard", app, action, declared, now);
        assert_eq!(in_auto, Decision::Run { unasked: !runs }, "{} in Auto", v["id"]);
        assert!(matches!(decide(&in_mode(Mode::Plan, now), "standard", app, action, declared, now), Decision::Refuse { .. }), "{}: plan is a setting, not a rule to correct under", v["id"]);
        assert!(matches!(decide(&in_mode(Mode::Bypass, now), "standard", app, action, declared, now), Decision::Run { unasked: true }), "{}: a bypass is as it was", v["id"]);
    }
    // The list and the facts are the whole of it: the grade does not move it, and `update_event` (sensitive) is never exempt.
    let all = Own { made_here: true, untouched: true, inside: true, persons_turn: true, untainted: true };
    let ask = in_mode(Mode::Ask, now);
    let declared = Declared { take_back: true, own: all, kind: Some(ActionKind::Change), ..Declared::default() };
    assert_eq!(decide(&ask, "sensitive", "calendar", "update_own_event", declared, now), Decision::Ask, "a sensitive grade still asks");
    assert_eq!(decide(&ask, "sensitive", "calendar", "update_event", declared, now), Decision::Ask);
    assert_eq!(decide(&ask, "standard", "calendar", "delete_own_event", Declared { kind: Some(ActionKind::Delete), ..declared }, now), Decision::Ask, "every delete asks");
    assert_eq!(decide(&ask, "standard", "calendar", "update_own_event", Declared { cannot_be_undone: true, ..declared }, now), Decision::Ask, "what cannot be undone asks");
}

/// An undeclared kind in a declared table reaches the shell as `change` (`table_kind`), so it asks in Ask.
#[test]
fn an_action_with_no_kind_in_a_declared_table_asks_in_ask() {
    let reply = serde_json::json!({ "actions": [{ "name": "search", "kind": "read" }, { "name": "append" }] }); // a table that declares kinds, and one action in it that does not
    let now = Instant::now();
    for (action, expect) in [("search", Decision::Run { unasked: false }), ("append", Decision::Ask)] {
        let facts = yantrik_ipc_transport::make_list::published_facts("notes", &reply, action);
        let declared = Declared { take_back: false, kind: facts.kind, ..Declared::default() };
        assert_eq!(decide(&in_mode(Mode::Ask, now), "standard", "notes", action, declared, now), expect, "{action}");
    }
}

/// #1576: the words of Ask say only what is true while apps are on `NOT_YET_DECLARED`, and the mode menu's own
/// copy (a literal in `mind_mode_menu.slint`) is the sentence the list chooses: when the list empties this fails until the
/// menu says the stronger one.
#[test]
fn the_ask_words_everywhere_are_the_one_the_list_chooses() {
    use yantrik_ipc_contracts::action_kind::{ask_line, ask_meaning, NOT_YET_DECLARED};
    assert_eq!(Mode::Ask.meaning(), ask_meaning());
    assert_eq!(crate::assistant_words::mode_words("ask").1, ask_line());
    let menu = include_str!("../../yantrik-ui-slint/ui/components/mind_mode_menu.slint");
    assert!(menu.contains(&format!("means: \"{}\";", ask_meaning())), "the mode menu's Ask line is not the one the list chooses");
    assert_eq!(NOT_YET_DECLARED.is_empty(), ask_meaning().starts_with("It asks before it changes"));
    assert!(!ask_meaning().contains("anything sensitive") || !NOT_YET_DECLARED.is_empty());
}
