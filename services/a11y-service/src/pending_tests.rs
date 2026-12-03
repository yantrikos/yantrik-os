
//! What the watcher keeps for later, and what it counts when it cannot.

use super::*;

fn key(connection: &str, n: u32) -> Key {
    (connection.to_string(), format!("/org/a11y/atspi/accessible/{n}"))
}

#[test]
fn a_refused_window_is_kept_and_asked_again_oldest_first() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.2", 1), true, false, t + Duration::from_millis(5));
    pending.refused(key(":1.1", 1), false, false, t);
    assert_eq!(pending.asks_due(t + Duration::from_millis(10)), [(key(":1.1", 1), false), (key(":1.2", 1), true)]);
    pending.answered(&key(":1.1", 1));
    assert_eq!(pending.asks_due(t + Duration::from_millis(10)), [(key(":1.2", 1), true)]);
    assert!(pending.is_asking());
}

/// #1257 review, L4: one slot for everyone let a throwaway connection take an honest one's.
#[test]
fn a_slot_is_a_connections_own_and_its_newest_announcement_wins() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.honest", 1), true, false, t);
    for n in 0..10 {
        pending.refused(key(":1.throwaway", n), true, false, t + Duration::from_millis(u64::from(n)));
    }
    let asks = pending.asks_due(t + Duration::from_millis(20));
    assert_eq!(asks.len(), 2);
    assert!(asks.contains(&(key(":1.honest", 1), true)));
    assert!(asks.contains(&(key(":1.throwaway", 9), true)), "the newest of its own");
}

#[test]
fn slots_are_bounded_and_the_oldest_goes_first() {
    let t = Instant::now();
    let mut pending = Pending::default();
    for n in 0..MAX_SLOTS as u64 + 10 {
        pending.refused(key(&format!(":1.{n}"), 1), false, false, t + Duration::from_millis(n));
    }
    assert_eq!(pending.len(), MAX_SLOTS);
    let asks = pending.asks_due(t + Duration::from_secs(1));
    assert!(!asks.iter().any(|(k, _)| k.0 == ":1.0") && asks.iter().any(|(k, _)| k.0 == ":1.73"));
}

#[test]
fn a_refused_question_is_not_kept_for_ever() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.1", 1), false, false, t);
    assert!(pending.asks_due(t + ASK_MAX_AGE + Duration::from_millis(1)).is_empty());
    assert!(!pending.is_asking());
}

/// #1257 review, L4: a window made front after the listing even if the person had switched.
#[test]
fn a_window_waiting_for_the_front_is_not_made_front_after_the_front_moved() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.front_when_found(key(":1.1", 1), t);
    pending.front_taken();
    assert!(pending.after_listing(t, |_| true).is_empty(), "the person switched meanwhile");
    pending.front_when_found(key(":1.1", 1), t);
    pending.deactivated(&key(":1.1", 1));
    assert!(pending.after_listing(t, |_| true).is_empty(), "and a window that deactivated is not brought back");
    pending.front_when_found(key(":1.1", 1), t);
    assert!(pending.after_listing(t + FRONT_MAX_AGE + Duration::from_millis(1), |_| true).is_empty(), "and one that waited too long");
}

#[test]
fn what_a_listing_found_takes_the_front_newest_last_and_what_it_did_not_is_forgotten() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.front_when_found(key(":1.2", 1), t + Duration::from_millis(5));
    pending.front_when_found(key(":1.1", 1), t);
    pending.front_when_found(key(":1.3", 1), t + Duration::from_millis(9));
    pending.refused(key(":1.4", 1), false, false, t);
    let front = pending.after_listing(t + Duration::from_millis(20), |k| k.0 != ":1.3" && k.0 != ":1.4");
    assert_eq!(front, [key(":1.1", 1), key(":1.2", 1)]);
    assert_eq!(pending.len(), 1, "only the refused question that is still to be asked stays");
}

/// A slot of a connection that has been quick, and one that has not.
fn put_refused(pending: &mut Pending, n: u64, light: bool, t: Instant) {
    pending.refused(key(&format!(":1.{n}"), 1), true, light, t + Duration::from_millis(n));
}

/// #1257 round 5, H-A fix 4 (PD's third test): sixty-four throwaway refusals do not push out the
/// slot of an application that has been quick.
#[test]
fn sixty_four_throwaway_refusals_do_not_push_out_a_light_applications_slot() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.honest", 1), true, true, t);
    for n in 0..MAX_SLOTS as u64 * 2 {
        put_refused(&mut pending, n + 1, false, t);
    }
    assert!(pending.asks_due(t + Duration::from_millis(500)).iter().any(|(k, _)| k.0 == ":1.honest"), "kept");
    assert_eq!(pending.len(), MAX_SLOTS);
    assert!(pending.take_lost() >= MAX_SLOTS as u32, "and what was pushed out is counted");
}

#[test]
fn a_light_newcomer_pushes_out_a_heavy_slot_and_the_oldest_light_one_when_all_are_light() {
    let t = Instant::now();
    let mut pending = Pending::default();
    put_refused(&mut pending, 0, true, t);
    for n in 1..MAX_SLOTS as u64 {
        put_refused(&mut pending, n, false, t);
    }
    put_refused(&mut pending, 1000, true, t);
    let held = pending.asks_due(t + Duration::from_millis(1100));
    assert!(held.iter().any(|(k, _)| k.0 == ":1.0") && held.iter().any(|(k, _)| k.0 == ":1.1000") && !held.iter().any(|(k, _)| k.0 == ":1.1"), "the oldest heavy one went");
    let mut all_light = Pending::default();
    for n in 0..MAX_SLOTS as u64 {
        put_refused(&mut all_light, n, true, t);
    }
    put_refused(&mut all_light, 2000, true, t);
    let held = all_light.asks_due(t + Duration::from_millis(2100));
    assert!(!held.iter().any(|(k, _)| k.0 == ":1.0") && held.iter().any(|(k, _)| k.0 == ":1.2000"), "the oldest light one, for a light newcomer");
}

#[test]
fn a_heavy_newcomer_finding_only_light_slots_is_the_one_not_kept() {
    let t = Instant::now();
    let mut pending = Pending::default();
    for n in 0..MAX_SLOTS as u64 {
        put_refused(&mut pending, n, true, t);
    }
    put_refused(&mut pending, 3000, false, t);
    assert!(!pending.asks_due(t + Duration::from_secs(3)).iter().any(|(k, _)| k.0 == ":1.3000"));
    assert_eq!(pending.take_lost(), 1, "and it is counted");
}

/// P3: a slot given up on, replaced by another window of its connection, or forgotten after its
/// time, is a window that is not told: each is counted.
#[test]
fn a_waiting_window_that_is_replaced_or_given_up_on_is_counted() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.1", 1), false, false, t);
    pending.refused(key(":1.1", 2), false, false, t + Duration::from_millis(1));
    assert_eq!(pending.take_lost(), 1, "the older window of the same connection");
    pending.asks_due(t + ASK_MAX_AGE + Duration::from_secs(1));
    assert_eq!(pending.take_lost(), 1, "and the one nobody asked about in time");
    pending.front_when_found(key(":1.5", 1), t);
    pending.front_taken();
    assert_eq!(pending.take_lost(), 0, "a front claim is not a window that was not told");
}

#[test]
fn the_connections_with_a_window_waiting_are_named() {
    let t = Instant::now();
    let mut pending = Pending::default();
    pending.refused(key(":1.1", 1), false, false, t);
    pending.front_when_found(key(":1.2", 1), t);
    assert_eq!(pending.connections(), std::collections::HashSet::from([":1.1".to_string()]));
}
