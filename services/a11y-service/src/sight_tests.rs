//! What reaches the ring, and what a reader gets back.

use super::*;
use crate::screen::WindowInfo;
use zbus::zvariant::ObjectPath;

fn window(id: &str) -> WindowInfo {
    WindowInfo { app: "gedit".into(), title: "notes.md".into(), role: "frame".into(), pid: 7, id: id.into() }
}

#[test]
fn what_the_model_says_reaches_the_ring_in_order_with_a_cursor() {
    let sight = Sight::idle();
    let handles = handles::Shared::default();
    sight.record(&handles, false, vec![Kind::WindowOpened { window: window("w1") }, Kind::FrontChanged { window: Some(window("w1")) }]);
    let page = sight.since(0, Duration::ZERO);
    assert_eq!(page["next_seq"], 2);
    assert_eq!(page["missed"], 0);
    assert_eq!(page["events"][0]["kind"], "window_opened");
    assert_eq!(page["events"][0]["window"]["id"], "w1");
    assert_eq!(page["events"][1]["kind"], "front_changed");
    assert_eq!(page["events"][1]["seq"], 1);
    assert!(sight.since(2, Duration::ZERO)["events"].as_array().is_some_and(Vec::is_empty), "nothing after the cursor");
}

/// Nothing the person did while private is in the ring afterwards, and it is counted.
#[test]
fn while_the_person_is_private_nothing_is_recorded_and_the_drop_is_counted() {
    let sight = Sight::idle();
    let handles = handles::Shared::default();
    sight.record(&handles, true, vec![Kind::WindowOpened { window: window("w1") }, Kind::Gap]);
    assert!(sight.since(0, Duration::ZERO)["events"].as_array().is_some_and(Vec::is_empty));
    assert_eq!(sight.now()["counts"]["dropped_private"], 2);
    sight.record(&handles, false, vec![Kind::Gap]);
    assert_eq!(sight.since(0, Duration::ZERO)["events"].as_array().map(Vec::len), Some(1), "recording resumes");
}

#[test]
fn a_reader_far_behind_gets_a_page_and_the_cursor_for_the_next() {
    let sight = Sight::idle();
    let handles = handles::Shared::default();
    sight.record(&handles, false, (0..MAX_PAGE + 10).map(|_| Kind::Gap).collect());
    let first = sight.since(0, Duration::ZERO);
    assert_eq!(first["events"].as_array().map(Vec::len), Some(MAX_PAGE));
    assert_eq!(first["more"], true);
    assert_eq!(first["next_seq"], MAX_PAGE as u64);
    let rest = sight.since(MAX_PAGE as u64, Duration::ZERO);
    assert_eq!(rest["events"].as_array().map(Vec::len), Some(10));
    assert_eq!(rest["more"], false);
}

/// A reader whose cursor is from a service that has since restarted is told, not left waiting.
#[test]
fn a_reader_with_a_cursor_from_another_life_is_told_to_start_again() {
    let sight = Sight::idle();
    let page = sight.since(5_000, Duration::ZERO);
    assert_eq!(page["reset"], true);
    assert_eq!(page["next_seq"], 0);
    assert_eq!(sight.since(0, Duration::ZERO)["reset"], false);
}

#[test]
fn a_window_keeps_its_handle_while_open_and_loses_it_when_it_closes() {
    let sight = Sight::idle();
    let handles = handles::Shared::default();
    let path = ObjectPath::try_from("/org/a11y/atspi/accessible/7").expect("a valid path");
    let id = handles::hand_out(&handles, (":1.42".to_string(), path.into()));
    sight.record(&handles, true, vec![Kind::WindowOpened { window: window(&id) }]);
    assert!(handles::resolve(&handles, &id).is_some(), "pinned, private or not");
    sight.record(&handles, true, vec![Kind::WindowClosed { window: window(&id) }]);
    assert!(handles::resolve(&handles, &id).is_none(), "a closed window's handle resolves to nothing");
}

#[test]
fn a_model_nothing_feeds_says_it_is_not_listening() {
    let now = Sight::idle().now();
    assert_eq!(now["listening"], false);
    assert_eq!(now["seq"], 0);
    assert!(now["front"].is_null() && now["focus"].is_null());
    assert!(now["windows"].as_array().is_some_and(Vec::is_empty));
}

/// #1257 review, H5: a counter that moved once per signal would say how much was typed to
/// anyone who read `a11y.now` twice.
#[test]
fn no_counter_a_reader_can_see_counts_signals() {
    let sorted_keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        keys.sort();
        keys
    };
    let counts = Sight::idle().now()["counts"].clone();
    assert_eq!(sorted_keys(&counts), ["dropped_private", "failed_listings", "model", "overwritten", "signals_dropped", "slow_marks"]);
    assert_eq!(sorted_keys(&counts["model"]), ["gaps", "listings", "refused_windows", "told"]);
}

/// #1257 review, N1 and M2: an event with text in it says the step it was told in, not the
/// millisecond, because one text change is one keystroke. That holds when the event says more:
/// the first test asserted the opposite for `["text", "children"]` (RX1b).
#[test]
fn an_event_with_text_in_it_says_no_more_than_the_step() {
    let text = Kind::ContentChanged { window: Some("w1".into()), app: "gedit".into(), what: vec!["text"] };
    assert_eq!(stamp(&text, 1_700_000_123_456, false), 1_700_000_122_000, "the 2 s step it fell in");
    let merged = Kind::ContentChanged { window: Some("w1".into()), app: "gedit".into(), what: vec!["text", "children"] };
    assert_eq!(stamp(&merged, 1_700_000_123_456, false), 1_700_000_122_000, "and the same when the event says more");
    let children = Kind::ContentChanged { window: Some("w1".into()), app: "gedit".into(), what: vec!["children", "name"] };
    assert_eq!(stamp(&children, 1_700_000_123_456, false), 1_700_000_123_456, "a change with no text in it keeps its time");
    assert_eq!(stamp(&Kind::Gap, 1_700_000_123_456, false), 1_700_000_123_456);

    let sight = Sight::idle();
    let handles = handles::Shared::default();
    for _ in 0..5 {
        sight.record(&handles, false, vec![text.clone()]);
        std::thread::sleep(Duration::from_millis(7));
    }
    let page = sight.since(0, Duration::ZERO);
    for event in page["events"].as_array().into_iter().flatten() {
        assert_eq!(event["at_ms"].as_u64().map(|ms| ms % 2000), Some(0), "{event}");
    }
}

/// #1257 review, N5: that the person was private is kept for the next session to tell.
#[test]
fn that_the_person_was_private_outlives_a_session() {
    let sight = Sight::idle();
    assert!(!sight.private_seen());
    sight.set_private_seen(true);
    assert!(sight.clone().private_seen(), "the next session reads the same flag");
    sight.set_private_seen(false);
    assert!(!sight.private_seen());
}

#[test]
fn marking_a_connection_slow_is_counted_where_a_reader_can_see_it() {
    let sight = Sight::idle();
    sight.set_slow_marks(3);
    assert_eq!(sight.now()["counts"]["slow_marks"], 3);
}

// ---- #1257 round 5, P3 ----

/// `a11y.now` and every page of `a11y.since` say whether the model is whole, and what kinds of
/// thing it was not told.
#[test]
fn now_and_since_carry_complete_and_incomplete() {
    use crate::completeness::Why;
    use crate::screen::Fact;
    let sight = Sight::idle();
    let now = std::time::Instant::now();
    assert_eq!(sight.now()["complete"], false);
    assert_eq!(sight.since(0, Duration::ZERO)["complete"], false);
    sight.screen().apply(Fact::Whole, now);
    sight.screen().apply(Fact::Missed(Why::ListingCut), now);
    sight.screen().flush(now + Duration::from_secs(5));
    for answer in [sight.now(), sight.since(0, Duration::ZERO)] {
        assert_eq!(answer["complete"], false);
        assert_eq!(answer["incomplete"]["listing_cut"], 1);
        assert_eq!(answer["incomplete"]["questions_refused"], 0);
        let counters = answer["incomplete"].as_object().map(|o| o.len());
        assert_eq!(counters, Some(8), "small counters, and nothing else: no names, no times");
    }
}

/// A change of `complete` is told at the text step, as typing is, and not to the millisecond: a
/// refusal can follow what a person does.
#[test]
fn a_change_of_completeness_is_stamped_to_the_text_step() {
    let sight = Sight::idle();
    sight.record(&handles::Shared::default(), false, vec![Kind::CompletenessChanged { complete: true }]);
    let at = sight.since(0, Duration::ZERO)["events"][0]["at_ms"].as_u64().unwrap_or(1);
    assert_eq!(at % TEXT_COALESCE.as_millis() as u64, 0);
}

/// #1257 round 8, R6a-c: the end of a private time tells a `gap` and that the model is not whole.
/// The second is stamped to a 2 s step, and the start of a step can fall before the private time
/// began: it would then be an event dated inside it. Told with a gap, it is dated as the gap is.
#[test]
fn a_completeness_change_told_with_a_gap_is_not_dated_before_it() {
    let step = TEXT_COALESCE.as_millis() as u64;
    let kind = Kind::CompletenessChanged { complete: false };
    assert_eq!(stamp(&kind, 2 * step + 1_999, true), 2 * step + 1_999, "with a gap: when it is told");
    assert_eq!(stamp(&kind, 2 * step + 1_999, false), 2 * step, "alone: the step it is in");
    let sight = Sight::idle();
    let handles = handles::Shared::default();
    sight.record(&handles, false, vec![Kind::Gap, kind]);
    let page = sight.since(0, Duration::ZERO);
    assert_eq!(page["events"][0]["at_ms"], page["events"][1]["at_ms"], "one moment: the gap's");
}
