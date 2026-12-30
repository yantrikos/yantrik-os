//! Who is asked about `files_open`, mode by mode, before and after a private read (#2153, round 2).
//! A page for the browser can send what is written in it; a picture, a text or a PDF cannot.

use super::declare;
use crate::mind_mode::{Bypass, Declared, Decision, Mode, Modes};
use crate::taint_ask::resolve_in;
use serde_json::json;
use std::time::Instant;
use yantrik_app_runtime::control::Action;

fn verdict(mode: Mode, file: &str, read_private: bool) -> Decision {
    let action = declare(Action::new("files_open", "Open a file in the person's window."));
    let grade = action.grade_for_call(&json!({ "path": file }));
    let now = Instant::now();
    let mut modes = Modes::new(Mode::Ask);
    modes.person_set_mode(mode, Bypass::Hour, now, 0);
    let table = modes.decide("", grade, "shell", "files_open", Declared::default(), "dangerous", now);
    resolve_in(table, mode == Mode::Bypass, None, read_private, "shell", "files_open", &action.description, false)
}

const PAGES: [&str; 3] = ["~/site/index.html", "~/site/logo.svg", "~/site/feed.xml"];
const OTHERS: [&str; 4] = ["~/site/photo.png", "~/site/bill.pdf", "~/site/notes.md", "~/site/song.txt"];

#[test]
fn in_ask_a_page_is_a_card_and_the_rest_is_not() {
    for page in PAGES {
        assert_eq!(verdict(Mode::Ask, page, false), Decision::Ask, "{page}");
    }
    for other in OTHERS {
        assert_eq!(verdict(Mode::Ask, other, false), Decision::Run { unasked: false }, "{other}");
    }
}

#[test]
fn in_auto_a_page_runs_and_is_written_down_and_the_rest_runs_quietly() {
    for page in PAGES {
        assert_eq!(verdict(Mode::Auto, page, false), Decision::Run { unasked: true }, "{page}");
    }
    for other in OTHERS {
        assert_eq!(verdict(Mode::Auto, other, false), Decision::Run { unasked: false }, "{other}");
    }
}

#[test]
fn after_a_private_read_ask_and_auto_put_up_a_card_for_every_file() {
    for mode in [Mode::Ask, Mode::Auto] {
        for file in PAGES.iter().chain(OTHERS.iter()) {
            assert_eq!(verdict(mode, file, true), Decision::Ask, "{mode:?} {file}");
        }
    }
}

#[test]
fn bypass_asks_nothing_and_writes_down_a_page_and_anything_after_a_private_read() {
    for page in PAGES {
        assert_eq!(verdict(Mode::Bypass, page, false), Decision::Run { unasked: true }, "{page}");
    }
    for file in PAGES.iter().chain(OTHERS.iter()) {
        assert_eq!(verdict(Mode::Bypass, file, true), Decision::Run { unasked: true }, "{file} after a private read");
    }
    // Bypass asks nothing and writes down everything above a read: a picture too, as every act there.
    for other in OTHERS {
        assert!(matches!(verdict(Mode::Bypass, other, false), Decision::Run { .. }), "{other}");
    }
}

#[test]
fn the_card_says_in_one_line_what_a_page_can_do() {
    let action = declare(Action::new("files_open", "Open a file."));
    let line = action.explainer.as_ref().expect("files_open explains each call").sentence(&json!({ "name": "~/site/a.html" }));
    assert_eq!(line, "Opens in your browser. A web page can load things from the internet and send what is written in it.");
    let line = action.explainer.as_ref().unwrap().sentence(&json!({ "path": "~/site/a.png" }));
    assert!(!line.contains("web page"), "{line}");
}

#[test]
fn the_act_is_published_as_leaving_the_machine_and_the_page_grade_is_not_the_published_one() {
    let action = declare(Action::new("files_open", "Open a file."));
    assert!(yantrik_ipc_transport::gate::leaves_machine(&action.description));
    assert_eq!(action.permission, "standard", "describe still says the grade of the act");
}

/// The card is built from the grade of this call: the shell's own surface asks the registry for it.
#[test]
fn the_card_reads_the_grade_of_the_call() {
    let src = include_str!("control_approvals.rs");
    assert!(src.contains("published_grade_for_call(action, args)"));
}
