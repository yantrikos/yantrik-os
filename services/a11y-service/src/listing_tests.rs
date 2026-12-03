//! A listing asks applications together, and none of them can hold it up for long.

use std::cell::Cell;

use super::*;
use zbus::zvariant::ObjectPath;

fn app(n: usize) -> Reference {
    (format!(":1.{n}"), ObjectPath::try_from("/org/a11y/atspi/accessible/root").expect("a valid path").into())
}

fn window_of(app: &Reference) -> (Reference, WindowInfo) {
    let info = WindowInfo { id: format!("w{}", app.0), app: "app".into(), title: "t".into(), role: "frame".into(), pid: 1 };
    (app.clone(), info)
}

/// #1257 review, N2: thirteen applications that never answer cost 5.2 s one after another, which
/// is more than a whole listing is allowed.
#[tokio::test(start_paused = true)]
async fn twenty_applications_that_never_answer_cost_one_limit_not_twenty() {
    let apps: Vec<Reference> = (0..20).map(app).collect();
    let started = Instant::now();
    let listing = list_apps(apps, &Plan::default(), |_| false, |_| std::future::pending::<Vec<(Reference, WindowInfo)>>(), Duration::from_secs(5)).await;
    let took = started.elapsed();
    assert_eq!(listing.unanswered.len(), 20, "none answered, and none is said to be gone");
    assert!(listing.windows.is_empty());
    // Sixteen together and then four: two limits, not twenty.
    assert!(took <= APP_LIMIT * 2 + Duration::from_millis(50), "{took:?}");
    assert_eq!(listing.asked.len(), 20, "each is charged for what it took");
    assert!(listing.asked.iter().all(|asked| !asked.answered && asked.took >= APP_LIMIT));
}

#[tokio::test(start_paused = true)]
async fn applications_that_answer_are_listed_in_the_order_the_registry_named_them() {
    let apps: Vec<Reference> = (0..5).map(app).collect();
    // The first answers last.
    let per_app = |app: Reference| async move {
        let n: u64 = app.0.trim_start_matches(":1.").parse().unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(50 - n * 10)).await;
        vec![window_of(&app)]
    };
    let listing = list_apps(apps, &Plan::default(), |_| false, per_app, Duration::from_secs(5)).await;
    let names: Vec<&str> = listing.windows.iter().map(|(app, _)| app.0.as_str()).collect();
    assert_eq!(names, [":1.0", ":1.1", ":1.2", ":1.3", ":1.4"]);
    assert!(listing.unanswered.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_application_known_to_be_slow_is_not_asked_and_is_listed_as_unanswered() {
    let asked = Cell::new(0);
    let per_app = |app: Reference| {
        asked.set(asked.get() + 1);
        async move { vec![window_of(&app)] }
    };
    let listing = list_apps((0..4).map(app).collect(), &Plan::default(), |name| name == ":1.2", per_app, Duration::from_secs(5)).await;
    assert_eq!(asked.get(), 3, "the slow one cost nothing");
    assert_eq!(listing.unanswered, HashSet::from([":1.2".to_string()]));
    assert_eq!(listing.windows.len(), 3);
    assert_eq!(listing.apps.len(), 4, "it is still an application the registry named");
}

#[tokio::test(start_paused = true)]
async fn no_more_than_the_cap_of_applications_are_asked_in_one_listing() {
    let asked = Cell::new(0);
    let per_app = |app: Reference| {
        asked.set(asked.get() + 1);
        async move { vec![window_of(&app)] }
    };
    let listing = list_apps((0..MAX_APPS + 44).map(app).collect(), &Plan::default(), |_| false, per_app, Duration::from_secs(5)).await;
    assert_eq!(asked.get(), MAX_APPS);
    assert_eq!(listing.not_heard, 44, "the rest are counted, so the model can say it is not whole");
    assert!(listing.unanswered.is_empty(), "and, the model holding no window of them, they are not kept in a set peers fill (#1257 round 5, L-d)");
    assert_eq!(listing.apps.len(), MAX_APPS);
    assert!(!listing.whole());
}

/// #1257 round 5, L-d: past the cap only connections the model holds windows of are named
/// unanswered, which is at most what the model can hold.
#[tokio::test(start_paused = true)]
async fn past_the_cap_only_applications_with_a_known_window_are_named_unanswered() {
    let known: HashSet<String> = (MAX_APPS + 10..MAX_APPS + 13).map(|n| format!(":1.{n}")).collect();
    let plan = Plan { known: known.clone(), ..Plan::default() };
    let listing = list_apps((0..10_000).map(app).collect(), &plan, |_| false, |app| async move { vec![window_of(&app)] }, Duration::from_secs(5)).await;
    assert!(listing.unanswered.is_empty(), "the known ones are asked first, within the cap");
    assert_eq!(listing.not_heard as usize, 10_000 - MAX_APPS);
    let crowded = Plan { known: (0..600).map(|n| format!(":1.{n}")).collect(), ..Plan::default() };
    let listing = list_apps((0..10_000).map(app).collect(), &crowded, |_| false, |app| async move { vec![window_of(&app)] }, Duration::from_secs(5)).await;
    assert_eq!(listing.unanswered.len(), 600 - MAX_APPS, "the known ones that did not fit are protected from being closed, and no others");
}

#[tokio::test(start_paused = true)]
async fn no_more_than_sixteen_are_asked_at_once() {
    let running = Cell::new(0usize);
    let most = Cell::new(0usize);
    let per_app = |app: Reference| {
        let (running, most) = (&running, &most);
        async move {
            running.set(running.get() + 1);
            most.set(most.get().max(running.get()));
            tokio::time::sleep(Duration::from_millis(10)).await;
            running.set(running.get() - 1);
            vec![window_of(&app)]
        }
    };
    let listing = list_apps((0..100).map(app).collect(), &Plan::default(), |_| false, per_app, Duration::from_secs(5)).await;
    assert_eq!(listing.windows.len(), 100);
    assert_eq!(most.get(), 16, "sixteen at once, not one by one and not all at once");
}

/// The listing's own limit is not an error: what was heard counts, the rest is unanswered.
#[tokio::test(start_paused = true)]
async fn what_was_heard_before_the_overall_limit_is_kept() {
    let per_app = |app: Reference| async move {
        if app.0 == ":1.0" {
            return vec![window_of(&app)];
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        vec![window_of(&app)]
    };
    let listing = list_apps((0..40).map(app).collect(), &Plan::default(), |_| false, per_app, Duration::from_millis(500)).await;
    assert!(listing.windows.len() >= 17, "the first sixteen and the next that began in time: {}", listing.windows.len());
    assert_eq!(listing.windows.len() + listing.unanswered.len(), 40, "everybody is either listed or unanswered");
    assert!(!listing.unanswered.is_empty());
}

use crate::budget::{Patience, CONNECTION_TIME_PER_SECOND, LISTED_SLOW_ANSWER, SLOW_ANSWER};

/// #1257 review, M1 (RX7 inverted): 256 applications that each answer in 99 ms, just under
/// slow, held every listing for 1.6 s, with the watcher blocked all the while.
#[tokio::test(start_paused = true)]
async fn a_listing_of_applications_answering_just_under_slow_is_cut_at_its_limit() {
    assert_eq!(LISTING_LIMIT, Duration::from_secs(1), "the watcher is blocked for no longer than this");
    let per_app = |app: Reference| async move {
        tokio::time::sleep(SLOW_ANSWER - Duration::from_millis(1)).await;
        vec![window_of(&app)]
    };
    let started = Instant::now();
    let listing = list_apps((0..MAX_APPS).map(app).collect(), &Plan::default(), |_| false, per_app, LISTING_LIMIT).await;
    assert!(started.elapsed() <= LISTING_LIMIT + Duration::from_millis(10), "{:?}", started.elapsed());
    assert!(!listing.windows.is_empty() && !listing.unanswered.is_empty(), "some were heard, and the rest are not said to be gone");
    assert_eq!(listing.windows.len() + listing.unanswered.len(), MAX_APPS);
}

/// #1257 review, M1: what answers a listing in 60 ms is not slow, and is not asked again until it
/// has drained.
#[tokio::test(start_paused = true)]
async fn applications_that_answer_just_under_slow_are_skipped_once_they_owe_their_share() {
    let answer = Duration::from_millis(60);
    assert!(answer < SLOW_ANSWER && answer > LISTED_SLOW_ANSWER && answer > CONNECTION_TIME_PER_SECOND);
    let start = std::time::Instant::now();
    let mut patience = Patience::new(start);
    let per_app = move |app: Reference| async move {
        tokio::time::sleep(answer).await;
        vec![window_of(&app)]
    };
    let first = list_apps((0..20).map(app).collect(), &Plan::default(), |name| patience.is_busy(name, start), per_app, LISTING_LIMIT).await;
    assert_eq!(first.windows.len(), 20, "none was skipped the first time");
    for asked in &first.asked {
        patience.listed(&asked.connection, asked.took, start);
    }
    let again = list_apps((0..20).map(app).collect(), &Plan::default(), |name| patience.is_busy(name, start), per_app, LISTING_LIMIT).await;
    assert!(again.windows.is_empty(), "each owes more than its share of time, so none is asked");
    assert_eq!(again.unanswered.len(), 20, "and none is said to be gone");
    let drained = start + Duration::from_secs(1);
    let later = list_apps((0..20).map(app).collect(), &Plan::default(), |name| patience.is_busy(name, drained), per_app, LISTING_LIMIT).await;
    assert_eq!(later.windows.len(), 20, "a second on, they have drained and are asked again");
}

// ---- #1257 round 5, H-A fix 3 and M-A: who is asked, and from where ----

fn name_of(n: usize) -> String {
    format!(":1.{n}")
}

/// Waiting windows first, then the connections the model holds windows of, then the rest from the
/// cursor, in the order the registry named them.
#[tokio::test(start_paused = true)]
async fn a_listing_asks_the_waiting_then_the_known_then_the_rest_from_the_cursor() {
    let order = std::cell::RefCell::new(Vec::new());
    let per_app = |app: Reference| {
        order.borrow_mut().push(app.0.clone());
        async move { vec![] }
    };
    let plan = Plan { waiting: HashSet::from([name_of(7)]), known: HashSet::from([name_of(3)]), cursor: 5 };
    list_apps((0..10).map(app).collect(), &plan, |_| false, per_app, Duration::from_secs(5)).await;
    let wanted: Vec<String> = [7, 3, 5, 6, 8, 9, 0, 1, 2, 4].into_iter().map(name_of).collect();
    assert_eq!(*order.borrow(), wanted);
}

/// A cut listing says where it stopped: the next starts there, not at the beginning again.
#[tokio::test(start_paused = true)]
async fn a_cut_listing_leaves_the_cursor_where_it_stopped() {
    let listing = list_apps((0..100).map(app).collect(), &Plan::default(), |_| false, |_| std::future::pending::<Vec<(Reference, WindowInfo)>>(), LISTING_LIMIT).await;
    assert!(listing.cut && !listing.whole());
    assert_eq!(listing.next_cursor, 2 * AT_ONCE, "two batches of sixteen gave up at their limit, the third was cut");
    let next = list_apps((0..100).map(app).collect(), &Plan { cursor: listing.next_cursor, ..Plan::default() }, |_| false, |_| std::future::pending::<Vec<(Reference, WindowInfo)>>(), LISTING_LIMIT).await;
    assert!(next.unanswered.contains(&name_of(2 * AT_ONCE)) && next.asked.iter().any(|asked| asked.connection == name_of(2 * AT_ONCE)), "it was the first asked");
}

#[tokio::test(start_paused = true)]
async fn a_listing_that_heard_everyone_asked_is_whole_and_one_that_skipped_or_was_cut_is_not() {
    let whole = list_apps((0..5).map(app).collect(), &Plan::default(), |_| false, |app| async move { vec![window_of(&app)] }, LISTING_LIMIT).await;
    assert!(whole.whole() && whole.not_heard == 0);
    let skipped = list_apps((0..5).map(app).collect(), &Plan::default(), |name| name == ":1.2", |app| async move { vec![window_of(&app)] }, LISTING_LIMIT).await;
    assert!(!skipped.whole() && skipped.not_heard == 1 && !skipped.cut);
    let silent = list_apps((0..5).map(app).collect(), &Plan::default(), |_| false, |app| async move {
        if app.0 == ":1.3" {
            std::future::pending::<()>().await;
        }
        vec![]
    }, LISTING_LIMIT).await;
    assert!(!silent.whole() && silent.not_heard == 1, "an application that did not answer was not heard");
}

/// What the watcher does with each listing, as a test can: skip those that are busy, charge those
/// that were asked, carry the cursor.
async fn rounds(apps: usize, slow: usize, how_many: usize) -> (Vec<usize>, usize) {
    let start = std::time::Instant::now();
    let mut patience = Patience::new(start);
    let (mut cursor, mut now) = (0, start);
    let (mut heard_in, mut per_listing) = (Vec::new(), 0);
    let per_app = move |app: Reference| async move {
        let n: usize = app.0.trim_start_matches(":1.").parse().unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(if n < slow { 399 } else { 1 })).await;
        vec![window_of(&app)]
    };
    for round in 1..=how_many {
        let plan = Plan { cursor, ..Plan::default() };
        let listing = list_apps((0..apps).map(app).collect(), &plan, |name| patience.is_busy(name, now), per_app, LISTING_LIMIT).await;
        for asked in &listing.asked {
            patience.listed(&asked.connection, asked.took, now);
            if !asked.answered {
                patience.timed_out(&asked.connection, now);
            }
        }
        if round == 1 {
            per_listing = listing.asked.len();
        }
        if listing.windows.iter().any(|(app, _)| app.0 == name_of(apps - 1)) {
            heard_in.push(round);
        }
        cursor = listing.next_cursor;
        // The next listing waits three times as long as this one took, and at least a second.
        now += Duration::from_secs(3);
    }
    (heard_in, per_listing)
}

/// #1257 round 5, H-A (PD inverted): an application registered after two hundred that answer in
/// 399 ms was heard in none of thirty listings, because each stopped at the same place. Now it is
/// heard within ⌈N ÷ heard per listing⌉ listings, plus one for the ones that were busy.
#[tokio::test(start_paused = true)]
async fn an_application_registered_after_two_hundred_slow_ones_is_heard_within_the_rotation_bound() {
    let (heard_in, per_listing) = rounds(201, 200, 30).await;
    assert!(per_listing >= AT_ONCE, "{per_listing} asked in the first listing");
    let bound = 200usize.div_ceil(per_listing) + 1;
    assert!(heard_in.first().is_some_and(|first| *first <= bound), "heard in listings {heard_in:?}, bound {bound}");
}

/// #1257 round 5, M-A: an application registered after 256 others that answer at once, with no
/// windows, is named by a later listing, and its window is in it.
#[tokio::test(start_paused = true)]
async fn an_application_registered_after_256_others_is_named_by_a_later_listing() {
    let per_app = |app: Reference| async move { if app.0 == name_of(299) { vec![window_of(&app)] } else { vec![] } };
    let first = list_apps((0..300).map(app).collect(), &Plan::default(), |_| false, per_app, LISTING_LIMIT).await;
    assert!(!first.apps.contains(&name_of(299)) && first.windows.is_empty(), "the 300th is not reached by the first");
    assert_eq!(first.next_cursor, MAX_APPS, "but the next listing starts with those that were not");
    let second = list_apps((0..300).map(app).collect(), &Plan { cursor: first.next_cursor, ..Plan::default() }, |_| false, per_app, LISTING_LIMIT).await;
    assert!(second.apps.contains(&name_of(299)), "named");
    assert_eq!(second.windows.len(), 1, "and its window found");
}

/// #1257 round 5, L-c (A1): ten thousand children are not all walked.
#[test]
fn an_application_announcing_ten_thousand_windows_is_asked_about_sixty_four() {
    assert_eq!(windows_kept((0..10_000).collect::<Vec<u32>>()).len(), MAX_PER_CONNECTION);
    assert_eq!(windows_kept(vec![1, 2, 3]).len(), 3);
}

/// #1257 round 6, H2 (fix 6): an application whose children could not all be read is heard in
/// part: what it gave is kept, the rest is not taken to be gone, and the listing is not whole.
#[tokio::test(start_paused = true)]
async fn an_application_whose_children_could_not_be_read_is_not_heard_and_keeps_its_windows() {
    let (apps, plan) = (vec![app(1), app(2)], Plan::default());
    let listing = list_apps(
        apps,
        &plan,
        |_| false,
        |app| async move {
            let windows = vec![window_of(&app)];
            Heard { whole: app.0 != ":1.1", windows }
        },
        LISTING_LIMIT,
    )
    .await;
    assert_eq!(listing.windows.len(), 2, "what it gave is kept");
    assert!(listing.unanswered.contains(":1.1") && !listing.unanswered.contains(":1.2"), "its other windows are not closed");
    assert_eq!(listing.not_heard, 1);
    assert!(!listing.whole());
}

/// #1257 round 7, L3: an application is heard whole only if every child was read, none was past
/// what the model keeps, and every window could be asked about.
#[test]
fn an_application_is_heard_whole_only_when_nothing_was_left_out() {
    assert!(heard_whole(Some(0), false));
    assert!(heard_whole(Some(MAX_PER_CONNECTION), false));
    assert!(!heard_whole(Some(MAX_PER_CONNECTION + 1), false), "more children than the model keeps");
    assert!(!heard_whole(None, false), "its children could not be read");
    assert!(!heard_whole(Some(2), true), "a window could not be asked about");
}
