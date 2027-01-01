//! Who is asked about `files_open`, mode by mode, before and after a private read (#2153, round 2).
//! A page for the browser can send what is written in it; a picture, a text or a PDF cannot.

use super::{declare, PAGE_CARD_LINE};
use crate::mind_mode::{Bypass, Declared, Decision, Mode, Modes};
use crate::taint_ask::resolve_in;
use serde_json::json;
use std::time::Instant;
use yantrik_app_runtime::control::Action;

fn verdict(mode: Mode, file: &str, read_private: bool) -> Decision {
    let action = declare(Action::new("files_open", "Open a file in the person's window."));
    let args = json!({ "path": file });
    let grade = action.grade_for_call(&args);
    let now = Instant::now();
    let mut modes = Modes::new(Mode::Ask);
    modes.person_set_mode(mode, Bypass::Hour, now, 0);
    let table = modes.decide("", grade, "shell", "files_open", Declared::default(), "dangerous", now);
    resolve_in(table, mode == Mode::Bypass, None, read_private, "shell", "files_open", &action.description_for_call(&args), false)
}

const PAGES: [&str; 3] = ["~/site/index.html", "~/site/logo.svg", "~/site/old.htm"];
const OTHERS: [&str; 6] = ["~/site/photo.png", "~/site/bill.pdf", "~/site/notes.md", "~/site/song.txt", "~/site/feed.xml", "~/site/page.xhtml"];

#[test]
fn showing_a_web_page_is_outbound_and_asks_after_a_private_read() {
    let action = crate::control_files::show_page_action();
    let args = json!({"url": "https://example.org/"});
    let grade = action.grade_for_call(&args);
    assert_eq!(grade, "sensitive");
    let description = action.description_for_call(&args);
    assert_eq!(yantrik_ipc_transport::gate::fetches_address(&description).as_deref(), Some("url"));
    for mode in [Mode::Ask, Mode::Auto] {
        let now = Instant::now();
        let mut modes = Modes::new(Mode::Ask);
        modes.person_set_mode(mode, Bypass::Hour, now, 0);
        let table = modes.decide("", grade, "shell", "show_web_page", Declared::default(), "dangerous", now);
        assert_eq!(resolve_in(table, false, None, true, "shell", "show_web_page", &description, false), Decision::Ask);
    }
}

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
fn after_a_private_read_a_page_is_a_card_and_a_picture_a_pdf_or_a_file_of_our_own_apps_is_not() {
    for mode in [Mode::Ask, Mode::Auto] {
        for page in PAGES {
            assert_eq!(verdict(mode, page, true), Decision::Ask, "{mode:?} {page}");
        }
        for other in OTHERS {
            assert_eq!(verdict(mode, other, true), verdict(mode, other, false), "{mode:?} {other}: a private read changes nothing for what sends nothing");
            assert_ne!(verdict(mode, other, true), Decision::Ask, "{mode:?} {other}");
        }
    }
}

#[test]
fn bypass_asks_nothing_and_writes_down_a_page_but_not_what_sends_nothing() {
    for page in PAGES {
        assert_eq!(verdict(Mode::Bypass, page, false), Decision::Run { unasked: true }, "{page}");
        assert_eq!(verdict(Mode::Bypass, page, true), Decision::Run { unasked: true }, "{page} after a private read");
    }
    for other in OTHERS {
        assert_eq!(verdict(Mode::Bypass, other, true), verdict(Mode::Bypass, other, false), "{other}: a private read changes nothing");
        assert!(matches!(verdict(Mode::Bypass, other, true), Decision::Run { .. }), "{other}");
    }
}

#[test]
fn every_way_of_naming_the_page_is_graded_the_same_by_the_act_the_card_and_the_bridge_table() {
    let table: serde_json::Value = serde_json::from_str(include_str!("../../yantrik-ipc-contracts/src/raised_calls.json")).unwrap();
    let action = declare(Action::new("files_open", "Open a file."));
    for call in table["calls"].as_array().unwrap() {
        let (args, raised) = (&call["args"], call["raised"].as_bool().unwrap());
        assert_eq!(action.grade_for_call(args), if raised { "sensitive" } else { "standard" }, "{}", call["say"]);
        let line = action.explainer.as_ref().unwrap().sentence(args);
        assert_eq!(line == PAGE_CARD_LINE, raised, "{}: the card's line is read by the same function", call["say"]);
        assert_eq!(yantrik_ipc_transport::gate::leaves_machine(&action.description_for_call(args)), raised, "{}", call["say"]);
    }
}

/// The types that raise a call are the ones the browser really opens: each is `Browser` by the one MIME rule, and the two
/// that open in the editor are not on the list.
#[test]
fn the_page_types_are_what_opens_in_the_browser() {
    use crate::mime_dispatch::{classify_with, FileAction, MimeDefaults};
    for t in yantrik_shell_core::show_file::PAGE_TYPES {
        assert_eq!(classify_with(&format!("a{t}"), &MimeDefaults::default(), &[]), FileAction::Browser, "{t}");
    }
    for t in [".xml", ".xhtml"] {
        assert_ne!(classify_with(&format!("a{t}"), &MimeDefaults::default(), &[]), FileAction::Browser, "{t} opens in the editor");
    }
}

#[test]
fn the_card_says_in_one_line_what_a_page_can_do() {
    let action = declare(Action::new("files_open", "Open a file."));
    let line = action.explainer.as_ref().expect("files_open explains each call").sentence(&json!({ "name": "~/site/a.html" }));
    assert_eq!(line, "Opens in your browser. The page can show the pictures beside it and can take you to another address by itself.");
    let line = action.explainer.as_ref().unwrap().sentence(&json!({ "path": "~/site/a.png" }));
    assert!(!line.contains("web page"), "{line}");
}

#[test]
fn the_act_as_published_does_not_say_it_leaves_the_machine_and_keeps_its_grade() {
    let action = declare(Action::new("files_open", "Open a file."));
    assert!(!yantrik_ipc_transport::gate::leaves_machine(&action.description), "only a call that names a page says it");
    assert_eq!(action.permission, "standard", "describe still says the grade of the act");
}

/// The card is built from the grade of this call: the shell's own surface asks the registry for it.
#[test]
fn the_card_reads_the_grade_of_the_call() {
    let src = include_str!("control_approvals.rs");
    assert!(src.contains("published_grade_for_call(action, args)"));
    assert!(src.contains("published_description_for_call(action, args)"), "and the words of this call");
}
