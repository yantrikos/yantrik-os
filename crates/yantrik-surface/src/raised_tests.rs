//! A call that names a page for the browser is graded higher than one that names a picture (#2153):
//! in Ask mode the first needs the person's grant, the second runs as it always did.

use std::cell::Cell;
use std::rc::Rc;

use serde_json::json;
use yantrik_ipc_contracts::control_surface::{Action, Param};
use yantrik_ipc_transport::gate::{Authority, Mode};

use crate::registry::LocalRegistry as Registry;

const OPEN: &str = "dangerous";

fn files(ran: Rc<Cell<bool>>) -> Registry {
    let mut reg = Registry::new("shell");
    yantrik_ipc_transport::unasked::write_with(|_| Ok(()));
    reg.add(
        Action::new("files_open", "Open a file")
            .arg(Param::text("path").optional())
            .raised_for_types(&["path"], &[".html", ".svg"], "sensitive"),
        Box::new(move |_: &serde_json::Value| -> Result<serde_json::Value, String> {
            ran.set(true);
            Ok(json!({ "opened": true }))
        }),
    );
    reg
}

fn authority(mode: &str, granted: bool) -> Authority {
    Authority { ceiling: OPEN.into(), mode: Mode::named(mode), granted, asks_above: None }
}

#[test]
fn a_page_needs_the_persons_grant_in_ask_mode_and_a_picture_does_not() {
    let ran = Rc::new(Cell::new(false));
    let reg = files(ran.clone());
    let err = reg.act("files_open", &json!({ "path": "~/site/index.html" }), None, "shell#1", &authority("ask", false)).unwrap_err();
    assert!(err.starts_with("GRANT:") && err.contains("sensitive"), "{err}");
    assert!(!ran.get(), "nothing opened");
    reg.act("files_open", &json!({ "path": "~/site/index.html" }), None, "shell#1", &authority("ask", true)).expect("a grant lets it run");
    assert!(ran.get());
    ran.set(false);
    reg.act("files_open", &json!({ "path": "~/site/a.png" }), None, "shell#1", &authority("ask", false)).expect("a picture needs no card");
    assert!(ran.get());
}

#[test]
fn the_grade_a_call_is_checked_at_is_the_raised_one() {
    let reg = files(Rc::new(Cell::new(false)));
    assert_eq!(reg.check_call("files_open", &json!({ "path": "~/a.svg" })).unwrap(), "sensitive");
    assert_eq!(reg.check_call("files_open", &json!({ "path": "~/a.pdf" })).unwrap(), "standard");
    assert_eq!(reg.published_grade("files_open"), Some("standard"), "describe still says the grade of the act");
}
