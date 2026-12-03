//! #1511 step 1: no text from a secret field, and a flag when the tree is partial.

use super::*;

#[test]
fn a_password_field_and_a_field_of_unknown_role_give_no_text() {
    assert!(text_withheld("password text"));
    assert!(text_withheld("unknown"));
}

#[test]
fn a_plain_text_node_keeps_its_text() {
    for role in ["text", "entry", "label", "push button", "paragraph", "terminal"] {
        assert!(!text_withheld(role), "{role}");
    }
}

#[test]
fn a_whole_tree_is_not_cut() {
    assert!(!Tally::default().cut());
}

#[test]
fn shortened_text_cuts_the_tree() {
    assert!(Tally { text_cut: true, ..Tally::default() }.cut());
}

#[test]
fn a_walk_that_stopped_cuts_the_tree() {
    assert!(Tally { stopped: true, ..Tally::default() }.cut());
}

#[test]
fn secrets_left_out_alone_do_not_cut_the_tree() {
    assert!(!Tally { secrets_left_out: 2, ..Tally::default() }.cut());
}

#[test]
fn the_walk_stops_at_either_ceiling_and_not_before() {
    assert!(!must_stop(3000, 119, 3000, 120));
    assert!(must_stop(3001, 0, 3000, 120));
    assert!(must_stop(1, 120, 3000, 120));
}
