//! Selecting text with the mouse and copying it (#1652), against real shells: the pointer's
//! press, drag and release arrive as commands, as the window sends them, and the copy is what
//! the window was asked to put on the clipboard.

use std::time::Duration;

use serde_json::json;
use slint::Model as _;

use super::{open, Fixture, PROMPT};
use crate::command::{Command, Do};

impl Fixture {
    /// The active shell's screen rows, as the window draws them.
    fn rows(&self) -> Vec<String> {
        self.screen().lines().map(str::to_string).collect()
    }

    /// The screen row whose text starts with `start`.
    fn row_of(&self, start: &str) -> i32 {
        self.rows().iter().position(|r| r.starts_with(start)).unwrap_or_else(|| panic!("no row starts with {start:?}: {:?}", self.rows())) as i32
    }

    fn press(&self, pane: i32, row: i32, col: i32, clicks: u8) {
        self.app.run(Command::SelectPress { pane, row, col, clicks });
        self.quiet();
    }

    fn drag(&self, pane: i32, row: i32, col: i32) {
        self.app.run(Command::SelectDrag { pane, row, col });
        self.quiet();
    }

    fn release(&self, pane: i32) {
        self.app.run(Command::SelectRelease(pane));
        self.quiet();
    }

    /// Drags from one cell to another in pane 0 and lets go.
    fn select(&self, from: (i32, i32), to: (i32, i32)) {
        self.press(0, from.0, from.1, 1);
        self.drag(0, to.0, to.1);
        self.release(0);
    }

    /// Asks for a copy, and returns what the window was told to put on the clipboard.
    fn copy(&self) -> String {
        self.app.run(Command::Do(Do::Copy));
        self.quiet();
        self.app.model(|m| m.copy.1.clone())
    }

    fn selected(&self) -> bool {
        self.app.model(|m| m.tabs.iter().any(|t| t.selection.as_ref().is_some_and(|s| s.span().is_some())))
    }

    /// What the window was told to highlight, by pane: (row, column, columns).
    fn highlights(&self) -> Vec<Vec<(i32, i32, i32)>> {
        self.app.ui(|ui| ui.get_panes().iter().map(|p| p.highlights.iter().map(|h| (h.row, h.col, h.columns)).collect()).collect())
    }

    /// Prints `text` on a line of its own and waits for it.
    fn print(&self, command: &str, line_start: &str) {
        self.app.run(Command::Input(format!("{command}\r").into_bytes()));
        // The printed line on a row of its own, and the prompt back under it. The echoed command
        // line holds the same words and the prompt is on it, so "the screen contains them" is true
        // before the shell has run anything: on a busy machine the test then went on too early.
        self.until("the printed line and the prompt after it", |f| {
            let rows = f.rows();
            rows.iter().rposition(|r| r.starts_with(line_start)).is_some_and(|at| rows[at + 1..].iter().any(|r| r.starts_with(PROMPT)))
        });
        self.app.draw_until_still();
    }
}

#[test]
fn a_drag_selects_what_it_passes_over_and_copy_gives_that_text() {
    let f = open();
    f.print("printf 'alpha bravo charlie\\n'", "alpha bravo charlie");
    let row = f.row_of("alpha bravo charlie");
    f.select((row, 6), (row, 10));
    assert!(f.selected());
    assert_eq!(f.highlights(), vec![vec![(row, 6, 5)]], "one rectangle, over the five cells");
    assert_eq!(f.copy(), "bravo");
    assert_eq!(f.notice(), "Copied 1 line");
    // Two seconds later the sentence is gone, and nothing is armed.
    f.app.advance(Duration::from_millis(2100));
    f.quiet();
    assert_eq!(f.notice(), "");
    assert_eq!(f.app.timers_armed(), 0);
}

#[test]
fn a_press_without_a_drag_selects_nothing_and_clears_what_was_selected() {
    let f = open();
    f.print("printf 'alpha bravo charlie\\n'", "alpha bravo charlie");
    let row = f.row_of("alpha bravo charlie");
    f.select((row, 0), (row, 4));
    assert!(f.selected());
    f.press(0, row, 8, 1);
    f.release(0);
    assert!(!f.selected());
    assert_eq!(f.highlights(), vec![Vec::<(i32, i32, i32)>::new()]);
}

#[test]
fn a_line_the_terminal_wrapped_is_copied_as_one_line() {
    let f = open();
    // Fifteen times ten characters is longer than the 100 columns: it takes two rows.
    f.print("yes abcdefghij | head -n 15 | tr -d '\\n'; echo", "abcdefghijabcdefghij");
    let row = f.row_of("abcdefghijabcdefghij");
    f.select((row, 95), (row + 1, 14));
    let said = f.copy();
    assert!(!said.contains('\n'), "{said:?}");
    assert_eq!(said, "abcdefghij".repeat(15)[95..115].to_string());
}

#[test]
fn a_double_press_takes_the_word_and_a_triple_press_the_line() {
    let f = open();
    f.print("printf 'see /usr/local/bin now\\n'", "see /usr/local/bin now");
    let row = f.row_of("see /usr/local/bin now");
    f.press(0, row, 9, 2);
    f.release(0);
    assert_eq!(f.copy(), "/usr/local/bin");
    f.press(0, row, 9, 3);
    f.release(0);
    assert_eq!(f.copy(), "see /usr/local/bin now");
}

#[test]
fn the_selection_follows_its_lines_when_the_view_is_scrolled() {
    let f = open();
    f.print("seq 1 200", "200");
    f.app.run(Command::Scroll(100));
    f.quiet();
    f.app.draw_until_still();
    let row = f.rows().iter().position(|r| r.trim() == "90").map(|r| r as i32).expect("90 is in view, 100 lines back");
    f.select((row, 0), (row + 2, 2));
    assert_eq!(f.copy(), "90\n91\n92");
    let before = f.highlights();
    // Scroll further back: the same lines are selected, lower on the screen.
    f.app.run(Command::Scroll(5));
    f.step();
    f.step();
    f.quiet();
    f.app.draw_until_still();
    assert_eq!(f.copy(), "90\n91\n92");
    let after = f.highlights();
    assert_ne!(before, after, "the highlight moved with its lines");
    assert_eq!(after[0][0].0, before[0][0].0 + 5);
}

#[test]
fn dragging_past_the_top_scrolls_the_history_and_reaches_further_back() {
    let f = open();
    f.print("seq 1 200", "200");
    let last = f.rows().iter().position(|r| r.trim() == "200").unwrap() as i32;
    f.press(0, last, 2, 1);
    f.drag(0, -3, 0);
    f.drag(0, -3, 0);
    f.release(0);
    let scrolled = f.app.model(|m| m.session().unwrap().snapshot().scrollback);
    assert!(scrolled >= 6, "the history went back: {scrolled}");
    let said = f.copy();
    assert!(said.starts_with(|c: char| c.is_ascii_digit()) && said.lines().count() > 20, "{said:?}");
    assert!(said.ends_with("200") || said.ends_with("20"), "{said:?}");
}

#[test]
fn output_over_the_selected_lines_drops_the_selection() {
    let f = open();
    f.print("printf 'alpha bravo charlie\\n'", "alpha bravo charlie");
    let row = f.row_of("alpha bravo charlie");
    f.select((row, 0), (row, 4));
    assert!(f.selected());
    // New output scrolls the screen: the lines it covered are the same lines, so it stays.
    f.print("printf 'more\\n'", "more");
    assert!(f.selected(), "output below does not change them");
    // Clearing the screen and drawing over them does.
    // What is waited for is only in the command's OUTPUT ("42"), never in the command as typed:
    // waiting for a word the echoed command line already holds returned before the shell had
    // run it, and on a busy machine the selection was then still there (seen in CI, 11 Dec).
    f.type_until("printf '\\033[2J\\033[H%s' $((6*7))\r", "42");
    f.until("the selection to go", |f| !f.selected());
    f.quiet();
    f.app.draw_until_still();
    assert!(!f.selected());
    assert_eq!(f.highlights(), vec![Vec::<(i32, i32, i32)>::new()]);
}

#[test]
fn a_resize_drops_the_selection() {
    let f = open();
    f.print("printf 'alpha bravo\\n'", "alpha bravo");
    let row = f.row_of("alpha bravo");
    f.select((row, 0), (row, 4));
    assert!(f.selected());
    f.app.run(Command::Resized(30, 90));
    f.until("the selection to go", |f| !f.selected());
}

#[test]
fn copy_with_nothing_selected_copies_the_screen_and_says_so() {
    let f = open();
    f.print("printf 'alpha bravo\\n'", "alpha bravo");
    let said = f.copy();
    assert!(said.contains("alpha bravo") && said.contains(PROMPT), "{said:?}");
    assert_eq!(f.notice(), "Copied the screen");
}

#[test]
fn select_all_takes_the_history_and_the_screen() {
    let f = open();
    f.print("seq 1 100", "100");
    f.app.run(Command::Do(Do::SelectAll));
    f.quiet();
    assert!(f.selected());
    let said = f.copy();
    assert!(said.contains("\n1\n2\n") && said.contains("\n99\n100\n"), "the scrollback is in it");
    assert!(said.contains(PROMPT));
    assert_eq!(f.notice().starts_with("Copied "), true);
}

#[test]
fn a_selection_is_one_panes_and_starting_another_clears_it() {
    let f = open();
    f.act("set_layout", json!({ "panes": 2 })).unwrap();
    f.until("two panes", |f| f.app.model(|m| m.pane_count()) == 2 && f.app.model(|m| m.active_group().map(|g| m.panes_of(g).all(|t| t.session.snapshot().text.contains(PROMPT))).unwrap_or(false)));
    f.press(0, 0, 0, 1);
    f.drag(0, 0, 5);
    f.release(0);
    assert_eq!(f.app.model(|m| m.tabs.iter().filter(|t| t.selection.is_some()).count()), 1);
    f.press(1, 0, 0, 1);
    f.drag(1, 0, 3);
    f.release(1);
    let owners: Vec<bool> = f.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.selection.is_some()).collect()).unwrap_or_default());
    assert_eq!(owners, vec![false, true], "pane 0's selection went when pane 1 began one");
    let drawn = f.highlights();
    assert!(drawn[0].is_empty() && !drawn[1].is_empty(), "{drawn:?}");
    assert_eq!(f.app.model(|m| m.active_group().map_or(0, |g| g.focus_index())), 1, "and the pressed pane has the keyboard");
}

#[test]
fn describe_says_whether_something_is_selected_and_never_what() {
    let f = open();
    f.print("printf 'alpha SECRET-77\\n'", "alpha SECRET-77");
    assert_eq!(f.state()["selection"], json!(false));
    let row = f.row_of("alpha SECRET-77");
    f.select((row, 6), (row, 15));
    let d = f.state();
    assert_eq!(d["selection"], json!(true));
    assert!(!d.to_string().contains("selection\":\"") && !d["selection"].is_string());
}

#[test]
fn the_selection_costs_nothing_at_rest() {
    let f = open();
    f.print("printf 'alpha bravo\\n'", "alpha bravo");
    let row = f.row_of("alpha bravo");
    f.select((row, 0), (row, 4));
    f.app.draw_until_still();
    f.app.advance(Duration::from_secs(5));
    f.quiet();
    assert_eq!(f.app.timers_armed(), 0);
    let rest = f.app.at_rest(Duration::from_secs(600), Duration::from_secs(1));
    assert_eq!(rest, yantrik_testing::AtRest::default());
}
