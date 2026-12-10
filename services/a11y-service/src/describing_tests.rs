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

// ---- #1513 round 2, H3: no crossing onto another program's tree ----

fn at(conn: &str, path: &str) -> Reference {
    (conn.to_string(), zbus::zvariant::ObjectPath::try_from(path.to_string()).unwrap().into())
}

#[test]
fn a_window_on_another_connection_is_not_listed() {
    let mine = at(":1.7", "/org/a11y/atspi/accessible/1");
    let theirs = at(":1.99", "/org/a11y/atspi/accessible/root");
    let (kept, dropped) = own_windows(":1.7", vec![mine.clone(), theirs]);
    assert_eq!((kept, dropped), (vec![mine], 1));
    assert_eq!(own_windows(":1.7", Vec::new()), (Vec::new(), 0));
}

#[test]
fn the_walk_does_not_follow_a_child_onto_another_connection() {
    let own = at(":1.7", "/a/1");
    let hostile = at(":1.99", "/org/a11y/atspi/accessible/root");
    let pids = HashMap::from([(":1.99".to_string(), 500u32)]);
    // Another program's pid: not walked, and counted.
    let (kept, skipped) = walkable(":1.7", 100, vec![own.clone(), hostile.clone()], &pids);
    assert_eq!((kept, skipped), (vec![own.clone()], 1));
    // A pid the bus would not give is nobody's, the root's own 0 included.
    let unknown = HashMap::from([(":1.99".to_string(), 0u32)]);
    assert_eq!(walkable(":1.7", 100, vec![hostile.clone()], &unknown).1, 1);
    assert_eq!(walkable(":1.7", 0, vec![hostile.clone()], &unknown).1, 1);
    assert_eq!(walkable(":1.7", 100, vec![hostile.clone()], &HashMap::new()).1, 1, "not looked up: not followed");
}

#[test]
fn a_child_of_the_same_process_on_another_connection_is_followed() {
    // A toolkit that gives each window its own connection: the pid is the same.
    let sibling = at(":1.8", "/a/1");
    let pids = HashMap::from([(":1.8".to_string(), 100u32)]);
    assert_eq!(walkable(":1.7", 100, vec![sibling.clone()], &pids), (vec![sibling], 0));
}

#[test]
fn a_skipped_child_cuts_the_tree() {
    let hostile = at(":1.99", "/r");
    let (_, skipped) = walkable(":1.7", 100, vec![hostile], &HashMap::new());
    let tally = Tally { stopped: skipped > 0, ..Tally::default() };
    assert!(tally.cut());
}

#[test]
fn only_other_connections_are_looked_up() {
    let children = vec![at(":1.7", "/a"), at(":1.9", "/b"), at(":1.9", "/c"), at(":1.3", "/d")];
    assert_eq!(other_connections(":1.7", &children), vec![":1.9".to_string(), ":1.3".to_string()]);
}

#[test]
fn the_bus_code_uses_both_checks() {
    // The walk and the listing are bus-bound, so what can be held is that they ask the checks.
    let src = include_str!("atspi.rs");
    let walk = &src[src.find("async fn walk(").unwrap()..src.find("async fn text_of(").unwrap()];
    assert!(walk.contains("walkable(") && walk.contains("tally.stopped |= skipped > 0"), "walk follows only walkable children");
    let windows_of = &src[src.find("async fn windows_of(").unwrap()..src.find("pub async fn window(").unwrap()];
    assert!(windows_of.contains("own_windows(&app_ref.0, children)") && windows_of.contains("windows_failed = foreign > 0"));
}

#[test]
fn a_well_known_name_is_not_followed_even_with_the_roots_pid() {
    // N7: a well-known name resolves to whoever owns it at that moment; the walk's later calls
    // would go to whoever owns it then. Only a unique name (`:…`) is followed.
    let named = at("org.example.Reader", "/a/1");
    let pids = HashMap::from([("org.example.Reader".to_string(), 100u32)]);
    assert_eq!(walkable(":1.7", 100, vec![named.clone()], &pids), (Vec::new(), 1));
    // The same pid on a unique name is followed.
    let unique = at(":1.8", "/a/1");
    let pids = HashMap::from([(":1.8".to_string(), 100u32)]);
    assert_eq!(walkable(":1.7", 100, vec![unique.clone()], &pids), (vec![unique], 0));
}
