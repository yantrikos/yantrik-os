//! A call that names a page for the browser is graded higher than one that names a picture, however the file is named (#2153):
//! in Ask mode the first needs the person's grant, the second runs as it always did, and only the first says what it is given may
//! leave the machine. One table of calls, shared with the other two readers (`yantrik-ipc-contracts/src/raised_calls.json`).

use std::cell::Cell;
use std::rc::Rc;

use serde_json::{json, Value};
use yantrik_ipc_contracts::control_surface::{leaves_machine, Action, Param};
use yantrik_ipc_transport::gate::{Authority, Mode};

use crate::registry::LocalRegistry as Registry;

const OPEN: &str = "dangerous";
const TABLE: &str = include_str!("../../yantrik-ipc-contracts/src/raised_calls.json");
const PAGES: &[&str] = &[".html", ".htm", ".svg"];

fn files(ran: Rc<Cell<bool>>) -> Registry {
    let mut reg = Registry::new("shell");
    yantrik_ipc_transport::unasked::write_with(|_| Ok(()));
    reg.add(
        Action::new("files_open", "Open a file")
            .arg(Param::text("path").optional())
            .arg(Param::text("name").optional())
            .arg(Param::text("parent").optional())
            .raised_for_types(PAGES, "sensitive"),
        Box::new(move |_: &Value| -> Result<Value, String> {
            ran.set(true);
            Ok(json!({ "opened": true }))
        }),
    );
    reg
}

fn authority(mode: &str, granted: bool) -> Authority {
    Authority { ceiling: OPEN.into(), mode: Mode::named(mode), granted, asks_above: None }
}

fn calls() -> Vec<Value> {
    let table: Value = serde_json::from_str(TABLE).unwrap();
    assert_eq!(table["types"], json!(PAGES), "the table and the act name the same types");
    table["calls"].as_array().unwrap().clone()
}

#[test]
fn every_call_of_the_table_is_graded_as_the_table_says() {
    let reg = files(Rc::new(Cell::new(false)));
    for call in calls() {
        let (say, args, raised) = (call["say"].as_str().unwrap(), &call["args"], call["raised"].as_bool().unwrap());
        if call["refused"].as_bool() == Some(true) {
            assert!(reg.check_call("files_open", args).is_err(), "{say}: refused");
            continue;
        }
        let grade = reg.check_call("files_open", args).unwrap_or_else(|e| panic!("{say}: {e}"));
        assert_eq!(grade, if raised { "sensitive" } else { "standard" }, "{say}");
    }
    assert_eq!(reg.published_grade("files_open"), Some("standard"), "describe still says the grade of the act");
}

#[test]
fn a_page_needs_the_persons_grant_in_ask_mode_and_a_picture_does_not() {
    for call in calls().into_iter().filter(|c| c["refused"].as_bool() != Some(true)) {
        let (say, args, raised) = (call["say"].as_str().unwrap(), &call["args"], call["raised"].as_bool().unwrap());
        let ran = Rc::new(Cell::new(false));
        let reg = files(ran.clone());
        let ungranted = reg.act("files_open", args, None, "shell#1", &authority("ask", false));
        if raised {
            assert!(ungranted.as_ref().is_err_and(|e| e.starts_with("GRANT:") && e.contains("sensitive")), "{say}: {ungranted:?}");
            assert!(!ran.get(), "{say}: nothing opened");
            reg.act("files_open", args, None, "shell#1", &authority("ask", true)).expect("a grant lets it run");
            assert!(ran.get(), "{say}");
        } else {
            ungranted.unwrap_or_else(|e| panic!("{say}: {e}"));
            assert!(ran.get(), "{say}");
        }
    }
}

#[test]
fn only_a_page_says_that_what_it_is_given_may_leave_the_machine() {
    let reg = files(Rc::new(Cell::new(false)));
    assert!(!leaves_machine(&reg.published_description("files_open").unwrap()), "the act as published says nothing of it");
    for call in calls() {
        let said = reg.published_description_for_call("files_open", &call["args"]).unwrap();
        assert_eq!(leaves_machine(&said), call["raised"].as_bool().unwrap(), "{}", call["say"]);
    }
}
