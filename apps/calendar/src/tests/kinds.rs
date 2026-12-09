//! #1576: every action in Calendar's table declares what it does, and Ask me first follows from it.
use yantrik_app::intents::Intents;
use yantrik_app::App;
use yantrik_ipc_contracts::action_kind::ActionKind;
use crate::Calendar;

fn table() -> Vec<yantrik_app::control::Action> {
    let mut table = Intents::<Calendar>::new();
    Calendar::intents(&mut table);
    table.specs() // the shell's own take-backs included: they are in the table though `describe` leaves them out
}

#[test]
fn every_action_has_a_kind_and_the_ask_decision_follows_from_it() {
    let specs = table();
    assert!(!specs.is_empty());
    assert_eq!(yantrik_ipc_transport::make_list::kind_problems("calendar", &specs), Vec::<String>::new());
}

#[test]
fn the_kinds_are_published_in_describe_and_a_kind_less_action_would_count_as_a_change() {
    for spec in table().iter().filter(|s| !s.shell_only) {
        let kind = spec.kind.expect("declared");
        assert_eq!(spec.schema()["kind"], kind.as_str(), "{}", spec.name);
    }
    let none = yantrik_app::control::Action::new("x", "A made-up action with no kind at all");
    assert!(none.schema().get("kind").is_none());
    let published = vec![none.schema()];
    assert_eq!(yantrik_ipc_contracts::action_kind::table_kind("calendar", &published, "x"), Some(ActionKind::Change), "no kind is a change");
    let mixed = vec![none.schema(), yantrik_app::control::Action::new("y", "Another made-up action").kind(ActionKind::Read).schema()];
    assert_eq!(yantrik_ipc_contracts::action_kind::table_kind("calendar", &mixed, "x"), Some(ActionKind::Change));
}
