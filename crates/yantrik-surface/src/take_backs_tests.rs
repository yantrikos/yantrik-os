//! #1554: `describe` says which of the shell's take-backs an app has, by name, and still hides the actions.

use serde_json::{json, Value};
use yantrik_ipc_contracts::control_surface::{Action, Param};

use crate::registry::LocalRegistry;

fn app(id: &str, actions: &[Action]) -> LocalRegistry {
    let mut reg = LocalRegistry::new(id);
    for a in actions {
        reg.add(a.clone(), Box::new(|_| Ok(Value::Null)));
    }
    reg
}

#[test]
fn describe_names_the_take_back_an_app_has_and_never_lists_it_as_an_action() {
    let made = Action::new("add_event", "Put something on the calendar");
    let back = Action::new("take_back_event", "Take off one event a helper made").shell_only().arg(Param::text("id")).arg(Param::text("key"));
    let described = app("calendar", &[made.clone(), back]).describe();
    assert_eq!(described["take_backs"], json!(["take_back_event"]));
    let names: Vec<&str> = described["actions"].as_array().unwrap().iter().filter_map(|a| a["name"].as_str()).collect();
    assert_eq!(names, ["add_event"], "the take-back is named, not published as something a caller can call");
}

#[test]
fn an_app_without_the_take_back_publishes_none_and_another_apps_name_is_not_its_own_claim() {
    let made = Action::new("new_note", "Make a note");
    assert!(app("notes", &[made.clone()]).describe().get("take_backs").is_none(), "a build from before the take-back says nothing, as the SDK guide's describe does");
    // A plain published action named like a take-back is not one: only a `shell_only` action is.
    let loud = Action::new("take_back_note", "Pretends to be the take-back");
    assert!(app("notes", &[made, loud]).describe().get("take_backs").is_none());
}
