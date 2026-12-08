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
    let apps = open_apps(&open);
    assert_eq!(apps, vec!["notes", "calendar", "weather"]);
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
    assert_eq!(by("slow"), Err("too slow".into()), "left as it was, and said so");
}

#[test]
fn two_calls_overlap() {
    let started = Instant::now();
    let reached = call_all_with(&["a", "b", "c"], Duration::from_millis(200), |_| {
        std::thread::sleep(Duration::from_millis(100));
        Ok(0)
    });
    assert!(started.elapsed() < Duration::from_millis(250), "100 ms each, in parallel: {:?}", started.elapsed());
    assert!(reached.iter().all(|r| r.windows.is_ok()));
}

#[test]
fn a_helper_may_not_call_the_shells_reveal() {
    assert!(act(true, true).is_err());
    assert!(act(false, true).is_err());
}
