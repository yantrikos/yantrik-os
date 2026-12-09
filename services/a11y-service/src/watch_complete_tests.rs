//! What the watcher says it did not do (#1257 round 5, P3), the password prompt that is focused
//! before it is listed (M-B), and the small leftovers of the round (L-a, L-b).

use super::*;
fn complete(sight: &Sight) -> bool {
    sight.now()["complete"] == true
}

fn incomplete(sight: &Sight, kind: &str) -> u64 {
    sight.now()["incomplete"][kind].as_u64().unwrap_or(0)
}

fn changes(sight: &Sight) -> Vec<bool> {
    sight.since(0, Duration::ZERO)["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "completeness_changed")
        .filter_map(|e| e["complete"].as_bool())
        .collect()
}

/// A connection that owes more than its share, from `ago` ago.
fn owed_since(watcher: &mut Watcher<Fake>, connection: &str, took: Duration, ago: Duration) {
    // The ration's own clock starts before the charge, so what drained since is counted.
    watcher.patience = crate::budget::Patience::new(Instant::now().checked_sub(ago * 2).unwrap_or_else(Instant::now));
    watcher.patience.spent(connection, took, Instant::now().checked_sub(ago).unwrap_or_else(Instant::now));
}

// ---- P3: the model says when it is not whole ----

#[test]
fn a_watcher_starts_incomplete_and_the_first_full_listing_makes_it_complete_and_tells_a_reader() {
    let fake = Fake::default();
    with(&fake, never_private, |watcher, sight| {
        assert!(!complete(sight), "before any listing");
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(complete(sight));
        assert_eq!(changes(sight), [true]);
    });
}

#[test]
fn a_question_refused_makes_it_incomplete_counts_it_wants_a_listing_and_tells_a_reader() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(complete(sight));
        open(sight, key(":1.9", 1), info(9, "mail"));
        watcher.named.insert(":1.9".into());
        owing(watcher, ":1.9");
        watcher.take(Raw::Focused(key(":1.9", 40)));
        shown(watcher);
        assert!(!complete(sight), "a question was refused");
        assert!(incomplete(sight, "questions_refused") >= 1);
        assert!(watcher.relists.next().is_some(), "and a listing is asked for, to make it whole");
        assert_eq!(changes(sight), [true, false], "told in both directions");
    });
}

#[test]
fn a_listing_that_skipped_or_did_not_hear_an_application_does_not_make_it_complete_and_counts_it() {
    let fake = Fake::default();
    fake.apps.borrow_mut().extend([":1.7".to_string(), ":1.8".to_string()]);
    fake.unanswered.borrow_mut().push(":1.8".into());
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "not_asked_in_listing"), 1);
        assert!(changes(sight).is_empty(), "it was never complete: nothing changed");
        fake.unanswered.borrow_mut().clear();
        watcher.relists.want();
        std::thread::sleep(Duration::from_millis(1100));
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(complete(sight), "a listing that heard everyone clears it");
        assert_eq!(incomplete(sight, "not_asked_in_listing"), 0, "and the counters");
    });
}

#[test]
fn a_listing_that_was_cut_does_not_clear_it() {
    let fake = Fake::default();
    fake.listing_cut.set(true);
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "listing_cut"), 1);
    });
}

#[test]
fn a_window_still_waiting_when_a_listing_ends_keeps_it_incomplete() {
    let fake = Fake::default();
    fake.knows_window(key(":1.9", 1), info(9, "Confirm payment"));
    with(&fake, never_private, |watcher, sight| {
        watcher.named.insert(":1.9".into());
        owing(watcher, ":1.9");
        watcher.take(created(key(":1.9", 1)));
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(!sight.screen().knows(&key(":1.9", 1)), "the connection still owes: not learned");
        assert!(watcher.pending.is_asking());
        assert!(!complete(sight), "a full listing, with a window waiting, is not the whole");
    });
}

#[test]
fn windows_pushed_out_of_the_waiting_slots_are_counted() {
    let fake = Fake::default();
    with(&fake, never_private, |watcher, sight| {
        for n in 0..crate::pending::MAX_SLOTS as u32 + 3 {
            let name = format!(":1.{}", 100 + n);
            watcher.named.insert(name.clone());
            owing(watcher, &name);
            watcher.take(created(key(&name, 1)));
        }
        shown(watcher);
        assert!(incomplete(sight, "slots_pushed_out") >= 3, "{:?}", sight.now()["incomplete"]);
    });
}

#[test]
fn a_window_the_model_refuses_is_counted_through_the_watcher() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.7".into());
    for n in 0..=crate::screen::MAX_PER_CONNECTION as u32 {
        fake.listed.borrow_mut().push((key(":1.7", n), info(n, "w")));
    }
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "windows_refused"), 1);
    });
}

/// The H-A scenario through the fake: a dialog's question is refused because strangers spent the
/// budget, the dialog is not told for a while, and the model says it is not whole the whole time.
/// When the connection may be asked it is told, and a full listing makes the model whole again.
#[test]
fn a_dialog_refused_while_the_budget_is_spent_is_not_told_and_the_model_says_so_until_it_is() {
    let fake = Fake::default();
    fake.knows_window(key(":1.9", 1), info(9, "Confirm payment"));
    fake.apps.borrow_mut().push(":1.9".into());
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(complete(sight));
        fake.listed.borrow_mut().push((key(":1.9", 1), info(9, "Confirm payment")));
        // A fresh connection took 399 ms, 6.88 s ago: what strangers share has all but drained,
        // and a dialog that is a stranger itself waits for the last of it.
        owed_since(watcher, ":1.s1", Duration::from_millis(399), Duration::from_millis(6880));
        watcher.named.insert(":1.9".into());
        watcher.take(created(key(":1.9", 1)));
        assert!(!sight.screen().knows(&key(":1.9", 1)), "refused");
        shown(watcher);
        assert!(!complete(sight), "and it says so");
        for (run_for, then) in [(900, "told within the second"), (1300, "and the model is whole again once a listing has heard everyone")] {
            let (tx, rx) = mpsc::sync_channel(RAW_QUEUE);
            let closer = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(run_for));
                drop(tx);
            });
            watcher.follow(&rx);
            closer.join().expect("the timer thread");
            assert!(sight.screen().knows(&key(":1.9", 1)), "{then}");
        }
        shown(watcher);
        assert!(complete(sight), "whole again");
    });
}

/// #1257 round 5, H-A fix 3 on the watcher: who is asked first, and the cursor carried over.
#[test]
fn the_watcher_hands_the_listing_its_waiting_and_known_connections_and_carries_the_cursor() {
    let fake = Fake::default();
    fake.next_cursor.set(5);
    with(&fake, never_private, |watcher, sight| {
        open(sight, key(":1.7", 1), info(1, "notes"));
        owing(watcher, ":1.9");
        watcher.named.insert(":1.9".into());
        watcher.take(created(key(":1.9", 1)));
        follow(watcher, Vec::new());
        shown(watcher);
        let plans = fake.plans.borrow();
        assert!(plans[0].0.contains(":1.9") && plans[0].1.contains(":1.7") && plans[0].2 == 0, "{plans:?}");
        assert_eq!(watcher.cursor, 5, "the next listing starts where this one stopped");
    });
}

// ---- M-B: a password prompt that is focused before its application is listed ----

/// #1257 review, M-B (PE inverted).
#[test]
fn a_password_prompt_focused_before_its_application_was_listed_is_secret() {
    let fake = Fake::default();
    fake.listed.borrow_mut().push((key(":1.50", 1), info(50, "Passphrase")));
    fake.roles.borrow_mut().insert(key(":1.7", 40), ("text".into(), "Search".into()));
    with(&fake, never_private, |watcher, sight| {
        open(sight, key(":1.7", 1), info(1, "browser"));
        watcher.take(Raw::Focused(key(":1.7", 40)));
        // The prompt opens its window and focuses its field before any listing names it.
        watcher.take(Raw::Focused(key(":1.50", 3)));
        assert!(fake.asked.borrow().iter().all(|asked| !asked.ends_with(":1.50")), "it was not asked anything");
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(sight.screen().knows(&key(":1.50", 1)), "the listing then learns its window");
        watcher.take(Raw::Text(key(":1.50", 3)));
        assert!(sight.screen().held_due().is_none(), "and what is typed in it is not held to be told");
        assert_eq!(sight.screen().focus().map(|f| f.role.as_str()), Some(UNKNOWN_ROLE));
    });
}

// ---- Private mode ends with a listing wanted ----

#[test]
fn the_end_of_a_private_time_wants_a_listing_to_make_the_model_whole() {
    let fake = Fake::default();
    let (runtime, sight, handles) = (runtime(), Sight::idle(), handles::Shared::default());
    sight.set_private_seen(true);
    let mut watcher = Watcher::new(&runtime, &fake, &sight, &handles, read_ended, ":1.1".into());
    watcher.relists.ran(true, Duration::ZERO, Instant::now() - Duration::from_secs(5));
    assert!(watcher.relists.next().is_none());
    watcher.look_at_privacy();
    assert!(watcher.relists.next().is_some());
}

// ---- L-a: the retry wake ----

/// #1257 review, L-a (W9): a refused window is asked about again within 100 ms of the connection
/// being allowed, with no signal arriving to wake the loop.
#[test]
fn a_refused_window_is_asked_about_again_without_a_signal_arriving() {
    let fake = Fake::default();
    fake.knows_window(key(":1.9", 1), info(9, "Confirm payment"));
    with(&fake, never_private, |watcher, sight| {
        watcher.named.insert(":1.9".into());
        owing(watcher, ":1.9");
        watcher.take(created(key(":1.9", 1)));
        assert!(watcher.pending.is_asking());
        assert!(watcher.wait(Instant::now()) <= RETRY, "the loop sleeps at most that long while a window is waiting");
        let (tx, rx) = mpsc::sync_channel(RAW_QUEUE);
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            drop(tx);
        });
        watcher.follow(&rx);
        closer.join().expect("the timer thread");
        assert!(sight.screen().knows(&key(":1.9", 1)), "learned inside 600 ms: the connection was allowed after about 200");
    });
}

// ---- L-b: a listing answer that never came ----

/// #1257 review, L-b (W10): an application a listing asked and did not hear from is left alone at
/// once, not after three strikes.
#[test]
fn an_application_that_did_not_answer_a_listing_is_busy_at_once() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.7".into());
    fake.silent_in_listing.borrow_mut().push(":1.7".into());
    with(&fake, never_private, |watcher, _| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(watcher.patience.is_busy(":1.7", Instant::now()));
    });
}

// ---- #1257 round 6 ----

/// A watcher that has had its first full listing, and whose reader has been shown it.
fn whole_and_shown(watcher: &mut Watcher<Fake>, sight: &Sight) {
    follow(watcher, Vec::new());
    shown(watcher);
    assert!(complete(sight));
}

/// Wait out the spacing between listings, and have one.
fn list_again(watcher: &mut Watcher<Fake>) {
    watcher.relists.want();
    std::thread::sleep(Duration::from_millis(1100));
    follow(watcher, Vec::new());
    shown(watcher);
}

/// H1 (PQ and PR inverted): a password field is focused, its connection owes, and twelve keys are
/// typed. Nothing is asked, so nothing is refused, and what a reader can see does not move.
#[test]
fn refused_questions_in_a_password_field_move_nothing_a_reader_can_see() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    fake.roles.borrow_mut().insert(key(":1.9", 40), (crate::typing::PASSWORD.into(), "Password".into()));
    fake.listed.borrow_mut().push((key(":1.9", 1), info(9, "login")));
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        watcher.named.insert(":1.9".into());
        watcher.take(Raw::Focused(key(":1.9", 40)));
        owing(watcher, ":1.9");
        shown(watcher);
        let (before, seq) = (sight.now().to_string(), kinds(sight).len());
        for n in 0..12 {
            // A key typed from the focused element itself, and from a new one each time.
            watcher.take(Raw::Text(key(":1.9", 40)));
            watcher.take(Raw::Text(key(":1.9", 100 + n)));
        }
        shown(watcher);
        assert_eq!(sight.now().to_string(), before, "byte for byte");
        assert_eq!(kinds(sight).len(), seq, "and no event");
    });
}

/// H1, fix 3: in an ordinary field a refusal is still counted, but a step is one, however many
/// keys fell in it.
#[test]
fn twelve_refused_keystrokes_in_an_ordinary_field_are_counted_as_one_step() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    fake.roles.borrow_mut().insert(key(":1.9", 40), ("text".into(), "Search".into()));
    fake.listed.borrow_mut().push((key(":1.9", 1), info(9, "browser")));
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        watcher.named.insert(":1.9".into());
        watcher.take(Raw::Focused(key(":1.9", 40)));
        owing(watcher, ":1.9");
        for n in 0..12 {
            watcher.take(Raw::Text(key(":1.9", 100 + n)));
        }
        shown(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "questions_refused"), 1, "{:?}", sight.now()["incomplete"]);
    });
}

/// H2 (PS inverted): an ordinary application that is frozen while it opens a dialog.
#[test]
fn a_window_question_that_timed_out_keeps_it_incomplete_and_wants_a_listing() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    fake.silent.borrow_mut().push(":1.9".into());
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        watcher.named.insert(":1.9".into());
        watcher.relists.ran(true, Duration::ZERO, Instant::now() - Duration::from_secs(5));
        watcher.take(created(key(":1.9", 1)));
        shown(watcher);
        assert!(!sight.screen().knows(&key(":1.9", 1)));
        assert!(watcher.pending.is_asking(), "the window is kept");
        assert!(watcher.relists.next().is_some(), "and a listing is wanted");
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "questions_unanswered"), 1);
    });
}

/// H2, fix 3: a climb that ran out of answers is a question that went unanswered.
#[test]
fn a_climb_that_timed_out_is_counted_as_unanswered() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.7".into());
    fake.listed.borrow_mut().push((key(":1.7", 1), info(1, "notes")));
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        fake.silent.borrow_mut().push(":1.7".into());
        watcher.take(Raw::Text(key(":1.7", 50)));
        shown(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "questions_unanswered"), 1);
    });
}

/// H2 (PT inverted).
#[test]
fn a_window_announced_by_an_unnamed_connection_makes_it_incomplete_until_a_listing_learns_it() {
    let fake = Fake::default();
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        watcher.take(created(key(":1.50", 1)));
        shown(watcher);
        assert!(!complete(sight), "a window the model does not know of is announced");
        assert_eq!(incomplete(sight, "windows_held_back"), 1);
        assert!(watcher.relists.next().is_some());
        fake.apps.borrow_mut().push(":1.50".into());
        fake.listed.borrow_mut().push((key(":1.50", 1), info(50, "Confirm")));
        list_again(watcher);
        assert!(sight.screen().knows(&key(":1.50", 1)));
        assert!(complete(sight), "and a listing that learned it makes it whole");
    });
}

/// H2 (PT, second half): when that listing fails the model stays incomplete.
#[test]
fn a_failed_listing_makes_a_complete_model_incomplete() {
    let fake = Fake::default();
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        fake.listing_fails.set(true);
        list_again(watcher);
        assert!(!complete(sight));
        assert_eq!(incomplete(sight, "listings_failed"), 1);
        fake.listing_fails.set(false);
        std::thread::sleep(Duration::from_millis(1100));
        list_again(watcher);
        assert!(complete(sight), "a listing that works makes it whole again");
    });
}

/// L1 (M23): applications heard slowly in a listing are not charged to the questions' total, so a
/// connection that is quick and owes nothing is still let in at once.
#[test]
fn a_listing_that_hears_slow_applications_does_not_shut_out_a_quick_connection() {
    let fake = Fake::default();
    fake.heard_slowly.borrow_mut().extend((0..3).map(|n| (format!(":1.{n}0"), Duration::from_millis(400))));
    with(&fake, never_private, |watcher, _| {
        let now = Instant::now();
        watcher.patience.listed(":1.5", Duration::from_millis(2), now);
        follow(watcher, Vec::new());
        assert!(watcher.patience.allows(":1.5", Instant::now()), "1200 ms of listing spent nothing of the total");
    });
}

// ---- #1257 round 7 ----

/// H1: a completeness grid point that falls due while the person is private is let pass, so the
/// loop sleeps. A point already due when the private time began is let pass too.
#[test]
fn a_private_time_does_not_make_the_loop_spin_on_a_completeness_grid_point() {
    let fake = Fake::default();
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        // Already due as the private time begins.
        let long_ago = Instant::now() - Duration::from_secs(10);
        sight.screen().apply(Fact::Missed(crate::completeness::Why::ListingCut), long_ago);
        assert!(sight.screen().next_due().is_some_and(|due| due <= Instant::now()), "a grid point is due");
        watcher.private = true;
        sight.screen().private_began();
        // And one scheduled while private.
        sight.screen().apply_quietly(Fact::Missed(crate::completeness::Why::ListingFailed), long_ago);
        watcher.flush();
        let now = Instant::now();
        assert!(sight.screen().next_due().is_none_or(|due| due > now), "nothing is left in the past");
        assert!(watcher.wait(now) > Duration::ZERO, "so the loop sleeps");
    });
}

/// L2: a window whose question was refused, and whose retry then goes unanswered, stays waiting.
#[test]
fn a_waiting_window_whose_retry_goes_unanswered_stays_waiting() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    with(&fake, never_private, |watcher, sight| {
        whole_and_shown(watcher, sight);
        watcher.named.insert(":1.9".into());
        owing(watcher, ":1.9");
        watcher.take(created(key(":1.9", 1)));
        assert!(watcher.pending.is_asking(), "refused first");
        watcher.patience = crate::budget::Patience::new(Instant::now());
        fake.silent.borrow_mut().push(":1.9".into());
        watcher.retry_pending();
        watcher.said_what_was_refused();
        shown(watcher);
        assert!(watcher.pending.is_asking(), "still waiting");
        assert!(watcher.relists.next().is_some(), "a listing is wanted");
        assert!(incomplete(sight, "questions_unanswered") >= 1);
    });
}
