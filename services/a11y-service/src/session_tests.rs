//! The watcher's own small rules.

use super::*;

/// #1257 review, N8: with a wedged bus one more connection was left behind on every retry.
#[test]
fn connections_that_would_not_close_are_kept_but_not_without_limit() {
    let mut stuck = Vec::new();
    for connection in 0..10 {
        keep_newest(&mut stuck, connection, MAX_STUCK);
    }
    assert_eq!(stuck, [6, 7, 8, 9]);
}

/// #1257 review, N5 (M13): a gap told while private is dropped, so that the person was private is
/// kept, and the next session tells the gap when the private time is over.
#[test]
fn a_bus_that_goes_away_while_the_person_is_private_leaves_that_for_the_next_session() {
    let (sight, handles) = (Sight::idle(), handles::Shared::default());
    sight.set_listening(true);
    bus_went_away(&sight, &handles, true);
    assert!(sight.private_seen(), "the next session starts from private");
    assert!(sight.since(0, Duration::ZERO)["events"].as_array().is_some_and(Vec::is_empty), "and the gap is not told now");
    assert!(!sight.set_listening(false), "it is no longer listening");
}

#[test]
fn a_bus_that_goes_away_is_told_as_a_gap_once() {
    let (sight, handles) = (Sight::idle(), handles::Shared::default());
    sight.set_listening(true);
    bus_went_away(&sight, &handles, false);
    bus_went_away(&sight, &handles, false);
    assert_eq!(sight.since(0, Duration::ZERO)["events"].as_array().map(Vec::len), Some(1));
    assert!(!sight.private_seen());
}

fn key(connection: &str, n: u32) -> crate::screen::Key {
    (connection.to_string(), format!("/org/a11y/atspi/accessible/{n}"))
}

fn calc(id: &str) -> crate::screen::WindowInfo {
    crate::screen::WindowInfo { id: id.into(), app: "pinentry".into(), title: "Passphrase".into(), role: "dialog".into(), pid: 77 }
}

/// #1257 review, M-C (PF inverted): a password field has the focus, the accessibility bus
/// restarts, every connection has a new name, and the first listing closes the old windows. The
/// focus was forgotten, not lost, so nobody was secret and the typing was told every two seconds.
#[test]
fn a_bus_that_went_away_leaves_the_focus_unknown_for_the_next_session() {
    use crate::screen::{Fact, What};
    let (sight, handles, now) = (Sight::idle(), handles::Shared::default(), std::time::Instant::now());
    sight.set_listening(true);
    {
        let mut model = sight.screen();
        model.apply(Fact::Opened(key(":1.7", 1), calc("w1")), now);
        model.apply(Fact::Focus { source: key(":1.7", 40), window: Some(key(":1.7", 1)), role: crate::typing::PASSWORD.into(), name: String::new() }, now);
    }
    bus_went_away(&sight, &handles, false);
    let mut model = sight.screen();
    // The next session: the same program under a new name, found by the first listing.
    model.apply(Fact::Listing { windows: vec![(key(":1.8", 1), calc("w2"))], unanswered: Default::default() }, now);
    model.apply(Fact::Touched { source: key(":1.8", 40), window: Some(key(":1.8", 1)), app: "pinentry".into(), what: What::Text }, now);
    assert!(model.next_due().is_none(), "what is typed is not held to be told: nobody knows what is focused");
}

/// P3: a bus that went away leaves the model incomplete, and a reader is told.
#[test]
fn a_bus_that_went_away_makes_a_complete_model_incomplete_and_tells_a_reader_after_the_gap() {
    use crate::screen::Fact;
    let (sight, handles) = (Sight::idle(), handles::Shared::default());
    sight.set_listening(true);
    let now = std::time::Instant::now();
    sight.screen().apply(Fact::Whole, now);
    sight.screen().flush(now + Duration::from_secs(5));
    assert_eq!(sight.now()["complete"], true);
    bus_went_away(&sight, &handles, false);
    let kinds: Vec<String> = sight.since(0, Duration::ZERO)["events"].as_array().into_iter().flatten().filter_map(|e| e["kind"].as_str().map(str::to_string)).collect();
    assert_eq!(kinds, ["gap", "completeness_changed"]);
    assert_eq!(sight.now()["complete"], false);
}
