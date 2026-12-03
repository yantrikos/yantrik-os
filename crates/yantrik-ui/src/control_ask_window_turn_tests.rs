use super::*;
use crate::ask_window_reading::Why;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What `yantrik-y` waits for `ask_about_window` (`shell.rs`'s `act`).
const CALLERS_TIMEOUT: Duration = Duration::from_secs(8);

fn state(id: &str) -> serde_json::Value {
    crate::control_ask_window::read_turn(id).unwrap()
}

#[test]
fn the_handler_returns_at_once_whatever_the_card_and_a11y_take() {
    let id = "turn-slow";
    crate::control_ask_window::begin(id);
    let (release, held) = mpsc::channel::<()>();
    let started = Instant::now();
    let reply = start(
        id,
        move |waiting| {
            // The card is up, and a11y is slow: far past what the caller waits.
            waiting();
            let _ = held.recv_timeout(Duration::from_secs(30));
            Reading::TitleBecause(Why::NotProved)
        },
        |_| Ok(()),
        |_| Ok("done".into()),
    );
    assert!(started.elapsed() < CALLERS_TIMEOUT / 8, "the handler waited for the read: {:?}", started.elapsed());
    assert_eq!(reply["turn"], id);
    assert_eq!(reply["sees"], "pending");
    assert!(reply.get("scope").is_none(), "no scope line before the read has finished");
    // While it waits, the caller's polls see the card's progress, and no answer.
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(id)["note"] != WAITING && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let waiting = state(id);
    assert_eq!((waiting["note"].as_str(), waiting["done"].as_bool(), waiting["text"].as_str()), (Some(WAITING), Some(false), Some("")));
    assert!(waiting.get("scope").is_none());
    // The person answers; the turn goes on, and the scope comes with its first progress.
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(id)["done"] != true && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let done = state(id);
    assert_eq!((done["done"].as_bool(), done["text"].as_str(), done["note"].as_str()), (Some(true), Some("done"), Some("")));
    assert_eq!(done["scope"], "not_proved");
    assert_eq!(done["sees"], "title");
}

#[test]
fn a_turn_without_its_audit_line_does_not_start() {
    let id = "turn-unaudited";
    crate::control_ask_window::begin(id);
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = ran.clone();
    start(
        id,
        |_| Reading::TitleOnly,
        |_| Err("disk full".into()),
        move |_| {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok("x".into())
        },
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(id)["done"] != true && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(state(id)["note"], "nothing was looked at: disk full");
    assert!(state(id).get("scope").is_none());
}

#[test]
fn the_real_handler_reads_nothing_before_it_answers() {
    // `ask` must not call the read itself: it hands the read to `start`.
    let src = include_str!("control_ask_window.rs");
    let ask = &src[src.find("fn ask(handle").unwrap()..src.find("pub fn actions(").unwrap()];
    assert!(ask.contains("control_ask_window_turn::start("));
    let (call, hand_over) = (ask.find("read_window_live(").unwrap(), ask.find("control_ask_window_turn::start(").unwrap());
    assert!(hand_over < call, "the read sits inside the closure given to `start`");
}
