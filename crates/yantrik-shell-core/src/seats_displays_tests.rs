//! #2083: a window is the person's only when the desktop's own compositor has it. A Mind's
//! `terminal.i<N>` that draws in Mind View is named there and nowhere else, whatever the person's
//! own Terminal reports.

use std::collections::HashSet;

use super::*;

const TERM: &str = "/opt/yantrik/bin/yantrik-terminal";

fn rec(id: &str, pid: u32) -> Record {
    Record { app_id: id.into(), pid, binary: TERM.into(), since_unix: 0 }
}

/// The Terminal's report is the default instance's: the person's own windows, by its own pid.
fn report(person: u32) -> impl Fn(&str) -> Option<Report> {
    move |_| Some(Report { pid: 500, person })
}

fn ids(seats: &Seats, mind_view: &[u32], person: u32) -> Vec<String> {
    let mv: HashSet<u32> = mind_view.iter().copied().collect();
    seats.persons(&mv, |_| true, report(person)).into_iter().map(|r| r.app_id).collect()
}

fn seats(records: &[(&str, u32)]) -> Seats {
    let mut s = Seats::default();
    for (id, pid) in records {
        assert!(s.launched(rec(id, *pid), |_| true));
    }
    s
}

#[test]
fn one_instance_on_each_display_lists_the_persons_once_and_the_minds_not_at_all() {
    let s = seats(&[("terminal", 500), ("terminal.i2", 600)]);
    assert_eq!(ids(&s, &[600], 1), ["terminal"]);
}

#[test]
fn only_the_minds_instance_lists_nothing_even_when_the_persons_terminal_reports_a_window() {
    let s = seats(&[("terminal.i2", 600)]);
    assert!(ids(&s, &[600], 1).is_empty(), "the report is the person's Terminal's, not the instance's");
    assert!(ids(&s, &[600], 0).is_empty());
}

#[test]
fn two_of_the_persons_own_both_keep_their_buttons() {
    let s = seats(&[("terminal", 500), ("terminal.i3", 700)]);
    assert_eq!(ids(&s, &[], 1), ["terminal", "terminal.i3"]);
}

#[test]
fn a_second_terminal_on_the_desktop_is_listed_while_the_default_has_no_window() {
    let s = seats(&[("terminal.i3", 700)]);
    assert_eq!(ids(&s, &[], 0), ["terminal.i3"]);
}

#[test]
fn a_mind_view_pid_is_never_the_persons_for_an_app_of_the_framework() {
    let s = seats(&[("terminal", 500)]);
    assert!(ids(&s, &[500], 1).is_empty());
}

#[test]
fn an_instance_is_listed_only_when_each_record_of_its_program_has_a_window() {
    // (is a Mind's instance, windows of its program, records of its program)
    assert!(!instance_listed(true, 1, 2), "two records, one window: it cannot be told which");
    assert!(!instance_listed(true, 0, 1), "no window: a tile that stands for nothing");
    assert!(instance_listed(true, 2, 2));
    assert!(instance_listed(true, 1, 1), "one candidate: by name");
    assert!(!instance_listed(true, 2, 1), "the shell started again and has no record of the person's: it cannot be told which");
    assert!(instance_listed(false, 0, 1), "the person's own launch is listed before its window maps");
}

#[test]
fn only_a_numbered_instance_of_an_app_of_ours_is_one() {
    for (id, is) in [("terminal.i2", true), ("terminal.i9999", true), ("terminal", false), ("terminal.i1", false), ("terminal.i02", false), ("org.gnome.i3", false), ("chromium.i2", false), (".i2", false)] {
        assert_eq!(crate::seats::is_instance(id), is, "{id}");
    }
}
