use super::*;
use crate::toplevel_watch::TopWindow;

fn window(app_id: &str) -> TopWindow {
    TopWindow { id: 1, title: String::new(), app_id: app_id.into() }
}

#[test]
fn what_is_ys_today_is_what_was_made_and_not_taken_back() {
    let rows = [
        ("calendar", State::Done, Some("ev-1")),
        ("calendar", State::Done, Some("ev-1")),
        ("calendar", State::TakenBack, Some("ev-2")),
        ("calendar", State::Gone, Some("ev-3")),
        ("notes", State::Sent, Some("n-9")),
        ("notes", State::Done, None),
        ("weather", State::TakenBack, Some("w-1")),
    ];
    let got = collect(rows.into_iter());
    assert_eq!(got.get("calendar"), Some(&vec!["ev-1".to_string()]), "once, and not what was taken back or is gone");
    assert_eq!(got.get("notes"), Some(&vec!["n-9".to_string()]), "a receipt with no object names nothing to keep lit");
    assert!(!got.contains_key("weather"), "an app with nothing of Y's has no ids; its header says so");
}

#[test]
fn only_our_apps_with_a_window_are_called_once_each() {
    let open = [window("yantrik-notes"), window("yantrik-calendar"), window("yantrik-notes"), window("firefox"), window("yantrik-weather")];
    assert_eq!(open_apps(&open), vec!["notes", "calendar", "weather"]);
}

#[test]
fn every_app_is_called_on_its_own_thread_and_a_slow_one_does_not_hold_the_rest() {
    let started = Instant::now();
    let reached = call_all_with(&["notes", "calendar", "slow"], Duration::from_millis(200), |app| {
        if app == "slow" {
            std::thread::sleep(Duration::from_millis(1500));
        }
        Ok(1)
    });
    assert!(started.elapsed() < Duration::from_millis(600), "bounded by the limit, not by the slowest app: {:?}", started.elapsed());
    let by = |name: &str| reached.iter().find(|r| r.app == name).unwrap().windows.clone();
    assert_eq!(by("notes"), Ok(1));
    assert_eq!(by("calendar"), Ok(1));
    assert_eq!(by("slow"), Err("too slow".into()), "named, so the log can say it did not answer in time");
}

#[test]
fn calls_overlap() {
    let started = Instant::now();
    let reached = call_all_with(&["a", "b", "c"], Duration::from_millis(200), |_| {
        std::thread::sleep(Duration::from_millis(100));
        Ok(0)
    });
    assert!(started.elapsed() < Duration::from_millis(250), "100 ms each, in parallel: {:?}", started.elapsed());
    assert!(reached.iter().all(|r| r.windows.is_ok()));
}

#[test]
fn stamps_only_rise_even_within_one_millisecond_and_after_a_restart() {
    let mut clock = Clock::default();
    let (_, a) = clock.begin(1_000);
    let (_, b) = clock.begin(1_000);
    let (_, c) = clock.begin(900);
    assert!(a < b && b < c, "{a} {b} {c}");
    // A new life of the shell starts from the wall clock, above every stamp of the one before.
    let mut later = Clock::default();
    assert!(later.begin(2_000).1 > c);
}

#[test]
fn a_hold_renews_only_until_the_release_begins() {
    let mut clock = Clock::default();
    let (held, first) = clock.begin(10);
    let second = clock.renew(held, 11).expect("still held");
    assert!(second > first);
    let (_, off) = clock.begin(12);
    assert_eq!(clock.renew(held, 13), None, "the release ended the hold: no on is stamped after the off");
    assert!(off > second, "the off is newer than every on, so a late on is dropped by the app");
}

#[test]
fn an_on_carries_its_lease_and_an_off_has_no_deadline() {
    let on = order(true, 5, &["a".into()], 9);
    assert_eq!((on["on"].as_bool(), on["seq"].as_u64(), on["lasts_ms"].as_u64()), (Some(true), Some(9), Some(3_000)));
    assert_eq!(on["ids"], json!(["a"]));
    let off = order(false, 5, &[], 10);
    assert_eq!(off["on"], false);
    assert!(off.get("lasts_ms").is_none(), "an off has no deadline: it is safe to repeat");
    assert!(RENEW * 2 < LEASE, "a renewal can be missed once and the lease still holds");
}

#[test]
fn describe_says_on_count_and_apps_told() {
    *SHOWN.lock().unwrap() = Some(Shown { on: true, count: 4, apps_told: 2, told: BTreeSet::new() });
    assert_eq!(describe(), json!({ "on": true, "count": 4, "apps_told": 2 }));
    *SHOWN.lock().unwrap() = None;
    assert_eq!(describe(), json!({ "on": false, "count": 0, "apps_told": 0 }));
}

#[test]
fn a_hold_ends_by_itself_after_max_hold() {
    let mut clock = Clock::default();
    let max = MAX_HOLD.as_millis() as u64;
    let (held, _) = clock.begin(1_000);
    assert!(clock.renew(held, 1_000 + max - 1).is_some(), "still within the longest hold");
    assert_eq!(clock.renew(held, 1_000 + max), None, "30 s: the shell stops renewing, the apps' leases end the dim");
    assert_eq!(clock.renew(held, 1_000 + max + 5_000), None);
    assert!(clock.is_current(held), "no release came, so the turn is still the latest");
}

#[test]
fn a_round_in_flight_cannot_write_over_the_release() {
    let mut clock = Clock::default();
    let mut kept: Option<Shown> = None;
    let (held, _) = clock.begin(10);
    assert!(write_if_current(&clock, &mut kept, held, |s| s.on = true));
    // The release begins; a round of the hold that was still in flight finishes after it.
    let (released, _) = clock.begin(20);
    assert!(write_if_current(&clock, &mut kept, released, |s| *s = Shown::default()));
    let late = write_if_current(&clock, &mut kept, held, |s| {
        s.on = true;
        s.count = 9;
    });
    assert!(!late, "an older turn writes nothing");
    assert_eq!(kept, Some(Shown::default()), "`describe shell` still says off");
}

#[test]
fn an_app_that_dropped_the_order_was_not_reached() {
    assert_eq!(reached_windows(&json!({ "windows": 2 })), Ok(2));
    assert_eq!(reached_windows(&json!({ "windows": 0, "dropped": true })).map_err(|e| e.starts_with("dropped")), Err(true));
}

#[test]
fn an_off_that_failed_once_is_sent_again_and_only_to_the_ones_that_failed() {
    let first = vec![
        Reached { app: "notes".into(), windows: Ok(1) },
        Reached { app: "calendar".into(), windows: Err("too slow".into()) },
    ];
    let asked = std::cell::RefCell::new(Vec::<String>::new());
    let got = retry_failed(first, |again| {
        asked.borrow_mut().extend(again.iter().map(|a| a.to_string()));
        again.iter().map(|a| Reached { app: a.to_string(), windows: Ok(1) }).collect()
    });
    assert_eq!(*asked.borrow(), vec!["calendar".to_string()], "notes answered and is not asked again");
    assert!(got.iter().all(|r| r.windows.is_ok()) && got.len() == 2, "{got:?}");
    // Nothing failed: nobody is called a second time.
    let all_well = vec![Reached { app: "notes".into(), windows: Ok(1) }];
    assert_eq!(retry_failed(all_well.clone(), |_| panic!("no retry needed")), all_well);
}

#[test]
fn at_start_every_app_of_ours_is_told_off() {
    let apps = every_app();
    for app in ["notes", "calendar", "weather"] {
        assert!(apps.contains(&app), "{app}");
    }
    assert_eq!(apps.len(), yantrik_ipc_contracts::framework_apps::FRAMEWORK_APPS.len());
    let off = order(false, 0, &[], 7);
    assert_eq!(off["on"], false);
    assert!(off.get("life").is_some(), "the shell's life rides with every order");
}

#[test]
fn a_hold_brings_the_windows_back_over_the_shell_and_a_click_does_not() {
    // Notes was in front, then Calendar, then Terminal; the press raised the shell over all three.
    let recent = [(9u64, "Yantrik OS".to_string()), (3, "Notes".to_string()), (2, "Calendar".to_string()), (1, "Terminal".to_string())];
    let stack = crate::toplevel_stack::restack(&recent, "Yantrik OS", |_| false);
    assert_eq!(stack, vec![1, 2, 3], "oldest first, the shell left out");

    let held = bring_back(Press::Hold, true, &stack);
    assert_eq!(held, vec![1, 2, 3]);
    assert_eq!(held.last(), Some(&3), "Notes is activated last: on top and active, as before the press");
    assert!(bring_back(Press::Click, true, &stack).is_empty(), "a click keeps the shell in front, as today");
}

#[test]
fn a_hold_with_nothing_to_bring_back_does_nothing() {
    assert!(bring_back(Press::Hold, true, &[]).is_empty(), "no app window was open");
    assert!(bring_back(Press::Hold, false, &[1, 2]).is_empty(), "the shell is not in front: nothing was raised over them");
}
