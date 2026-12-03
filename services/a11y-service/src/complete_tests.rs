//! When the model says it is whole, and when it says it is not (#1257 round 5, P3), and the
//! retitle that is typing (M-D).

use super::tests::{focus_on, key, two_windows, window};
use super::*;
use crate::throttle::TEXT_COALESCE;

fn completeness_events(told: &[Kind]) -> Vec<bool> {
    told.iter().filter_map(|kind| if let Kind::CompletenessChanged { complete } = kind { Some(*complete) } else { None }).collect()
}

/// A step of the grid, and then some: what is shown has taken in what happened by `now`.
const STEPS: Duration = Duration::from_secs(4);

/// What a reader is told once the grid point after `now` has come.
fn shown(screen: &mut Screen, now: Instant) -> Vec<Kind> {
    screen.flush(now + STEPS)
}

fn whole(screen: &mut Screen, now: Instant) -> Vec<Kind> {
    screen.apply(Fact::Listing { windows: Vec::new(), unanswered: HashSet::from([":1.7".to_string()]) }, now);
    let mut told = screen.apply(Fact::Whole, now);
    told.extend(shown(screen, now));
    told
}

#[test]
fn a_model_starts_incomplete_and_a_whole_listing_makes_it_complete_and_says_so_once() {
    let now = Instant::now();
    let mut screen = Screen::starting_at(now);
    assert!(!screen.completeness().0, "until the first full listing");
    assert_eq!(completeness_events(&whole(&mut screen, now)), [true]);
    assert!(screen.completeness().0);
    screen.apply(Fact::Whole, now);
    assert!(completeness_events(&shown(&mut screen, now)).is_empty(), "no change, nothing told");
}

/// One test per source that sets it.
#[test]
fn each_thing_the_watcher_refused_or_skipped_makes_it_incomplete_and_is_counted() {
    let now = Instant::now();
    for (why, read) in [
        (Why::QuestionsRefused, (|i: Incomplete| i.questions_refused) as fn(Incomplete) -> u32),
        (Why::QuestionsUnanswered, |i| i.questions_unanswered),
        (Why::ListingFailed, |i| i.listings_failed),
        (Why::WindowsHeldBack, |i| i.windows_held_back),
        (Why::NotAsked(2), |i| i.not_asked_in_listing),
        (Why::ListingCut, |i| i.listing_cut),
        (Why::SlotsPushedOut(4), |i| i.slots_pushed_out),
        (Why::WindowsRefused(5), |i| i.windows_refused),
    ] {
        let mut screen = Screen::starting_at(now);
        whole(&mut screen, now);
        screen.apply(Fact::Missed(why), now);
        assert_eq!(completeness_events(&shown(&mut screen, now)), [false], "{why:?}");
        let (complete, incomplete) = screen.completeness();
        assert!(!complete && read(incomplete) > 0, "{why:?}: {incomplete:?}");
        screen.apply(Fact::Missed(why), now);
        assert!(completeness_events(&shown(&mut screen, now)).is_empty(), "told on the change, not on each count");
    }
}

#[test]
fn a_model_that_refuses_a_window_says_so_and_a_listing_that_refused_one_cannot_make_it_whole() {
    let now = Instant::now();
    let mut screen = Screen::starting_at(now);
    whole(&mut screen, now);
    let flood: Vec<(Key, WindowInfo)> = (0..MAX_PER_CONNECTION as u32 + 1).map(|n| (key(n), window(n, "w"))).collect();
    screen.apply(Fact::Listing { windows: flood, unanswered: HashSet::new() }, now);
    let told = shown(&mut screen, now);
    assert_eq!(completeness_events(&told), [false], "one more than a connection may have: refused");
    assert_eq!(screen.completeness().1.windows_refused, 1);
    screen.apply(Fact::Whole, now);
    assert!(completeness_events(&shown(&mut screen, now)).is_empty() && !screen.completeness().0, "that listing refused a window, so it did not hear everything");
}

#[test]
fn a_gap_a_private_time_and_a_bus_that_went_away_each_leave_it_incomplete() {
    let now = Instant::now();
    let mut screen = Screen::starting_at(now);
    whole(&mut screen, now);
    let told = screen.apply(Fact::Gap, now);
    assert!(matches!(told.as_slice(), [Kind::Gap, Kind::CompletenessChanged { complete: false }]), "the hole, then what it did: {told:?}");
    whole(&mut screen, now);
    assert_eq!(completeness_events(&screen.private_ended()), [false]);
    whole(&mut screen, now);
    assert_eq!(completeness_events(&screen.lost_track()), [false]);
    assert!(screen.lost_track().is_empty(), "once");
}

#[test]
fn while_private_the_state_follows_and_nothing_is_told() {
    let now = Instant::now();
    let mut screen = Screen::starting_at(now);
    whole(&mut screen, now);
    assert!(screen.apply_quietly(Fact::Missed(Why::ListingCut), now).is_empty());
    assert!(screen.next_due().is_some(), "the model is not whole, and a reader is told at the grid point, not by this");
}

#[test]
fn what_a_whole_model_says_when_a_window_was_closed_to_make_room() {
    let now = Instant::now();
    let mut screen = Screen::starting_at(now);
    whole(&mut screen, now);
    screen.apply(Fact::Missed(Why::WindowsRefused(1)), now);
    assert_eq!(completeness_events(&shown(&mut screen, now)), [false]);
}

// ---- M-D: a retitle from an application whose editor is focused is typing ----

/// #1257 review, M-D: gedit and others put a `*` in the title on the first edit after a save,
/// told at once, which is the first keystroke to the millisecond.
#[test]
fn a_retitle_from_an_application_with_an_editor_focused_falls_on_the_grid() {
    let t0 = Instant::now();
    let mut screen = two_windows(t0);
    screen.apply(focus_on(40, 1, "text", "body"), t0);
    let at = t0 + Duration::from_millis(300);
    assert!(screen.apply(Fact::Renamed(key(1), "*notes.md".into()), at).is_empty(), "not told at once");
    assert_eq!(screen.windows().next().map(|w| w.title.as_str()), Some("*notes.md"), "but the model has it");
    assert_eq!(screen.next_due(), Some(t0 + TEXT_COALESCE * 2), "on the grid the text lane falls due on");
    assert!(screen.flush(t0 + TEXT_COALESCE * 2 - Duration::from_millis(1)).is_empty());
    let told = screen.flush(t0 + TEXT_COALESCE * 2);
    assert!(matches!(told.as_slice(), [Kind::WindowRenamed { window }] if window.title == "*notes.md"), "a rename, and no text change it did not see: {told:?}");
}

#[test]
fn a_retitle_from_an_application_with_no_editor_focused_is_still_told_at_once() {
    let t0 = Instant::now();
    let mut screen = two_windows(t0);
    screen.apply(focus_on(40, 1, "push button", "OK"), t0);
    let told = screen.apply(Fact::Renamed(key(1), "notes (2).md".into()), t0 + Duration::from_millis(300));
    assert!(matches!(told.as_slice(), [Kind::WindowRenamed { .. }]));
}

#[test]
fn a_retitle_and_typing_on_the_grid_are_one_pair_of_events_at_the_same_instant() {
    let t0 = Instant::now();
    let mut screen = two_windows(t0);
    screen.apply(focus_on(40, 1, "text", "body"), t0);
    screen.apply(Fact::Touched { source: key(940), window: Some(key(1)), app: "gedit".into(), what: What::Text }, t0 + Duration::from_millis(100));
    screen.apply(Fact::Renamed(key(1), "*notes.md".into()), t0 + Duration::from_millis(900));
    let told = screen.flush(t0 + TEXT_COALESCE * 2);
    assert!(matches!(told.as_slice(), [Kind::WindowRenamed { .. }, Kind::ContentChanged { what, .. }] if what == &["text"]), "{told:?}");
}

// ---- #1257 round 6 ----

/// H1, fix 2: the model says it is not whole at a point of the grid, wherever in the step the
/// refusal fell, and not before; the ring is told then and not at the refusal.
#[test]
fn completeness_changed_is_recorded_only_on_the_grid() {
    let t0 = Instant::now();
    for offset_ms in [0, 1, 700, 1999, 2000, 2001, 3999] {
        let mut screen = Screen::starting_at(t0);
        whole(&mut screen, t0);
        let at = t0 + Duration::from_secs(10) + Duration::from_millis(offset_ms);
        assert!(screen.apply(Fact::Missed(Why::QuestionsRefused), at).is_empty(), "not told at the refusal ({offset_ms} ms)");
        assert!(screen.completeness().0, "and not shown yet");
        let due = screen.next_due().expect("it is waiting for a grid point");
        let grid = due.duration_since(t0).as_millis() % TEXT_COALESCE.as_millis();
        assert!(grid == 0 && due >= at + TEXT_COALESCE, "{offset_ms} ms: due on the grid and a step after: {:?}", due.duration_since(t0));
        assert!(screen.flush(due - Duration::from_millis(1)).is_empty());
        assert_eq!(completeness_events(&screen.flush(due)), [false], "{offset_ms} ms");
        assert!(!screen.completeness().0);
    }
}

/// H1: a refusal and the model being made whole again inside one step is told as nothing.
#[test]
fn a_refusal_made_good_inside_one_step_is_not_told() {
    let t0 = Instant::now();
    let mut screen = Screen::starting_at(t0);
    whole(&mut screen, t0);
    let at = t0 + Duration::from_secs(10);
    screen.apply(Fact::Missed(Why::QuestionsRefused), at);
    screen.apply(Fact::Whole, at + Duration::from_millis(300));
    assert!(screen.flush(at + TEXT_COALESCE * 2).is_empty());
    assert!(screen.completeness().0);
}

/// M1 (PU inverted): after a gap the focus is not known, which is secret, which is typing.
#[test]
fn a_retitle_while_the_focus_is_not_known_falls_on_the_grid() {
    let t0 = Instant::now();
    let mut screen = two_windows(t0);
    screen.apply(Fact::Gap, t0);
    let at = t0 + Duration::from_millis(300);
    assert!(screen.apply(Fact::Renamed(key(1), "*notes.md".into()), at).is_empty(), "not told at once");
    assert_eq!(screen.windows().next().map(|w| w.title.as_str()), Some("*notes.md"), "but the model has it");
    assert_eq!(screen.held_due(), Some(t0 + TEXT_COALESCE * 2));
    let told = screen.flush(t0 + TEXT_COALESCE * 2);
    assert!(told.iter().any(|kind| matches!(kind, Kind::WindowRenamed { window } if window.title == "*notes.md")), "{told:?}");
}
