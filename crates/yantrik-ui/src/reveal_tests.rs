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
    shown(|s| *s = Shown { on: true, count: 4, apps_told: 2, told: BTreeSet::new() });
    assert_eq!(describe(), json!({ "on": true, "count": 4, "apps_told": 2 }));
    shown(|s| *s = Shown::default());
    assert_eq!(describe(), json!({ "on": false, "count": 0, "apps_told": 0 }));
}
