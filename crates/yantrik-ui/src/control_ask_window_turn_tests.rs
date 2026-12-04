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
    let _turns = crate::control_ask_window::turns_serial();
    let id = "turn-slow";
    crate::control_ask_window::begin(id);
    let (release, held) = mpsc::channel::<()>();
    let started = Instant::now();
    let reply = start(
        id,
        move |waiting, _| {
            // The card is up, and a11y is slow: far past what the caller waits.
            waiting();
            let _ = held.recv_timeout(Duration::from_secs(30));
            Reading::TitleBecause(Why::NotProved)
        },
        || false,
        |_| Ok(()),
        |_| Ok("done".into()),
    );
    assert!(
        started.elapsed() < CALLERS_TIMEOUT / 8,
        "the handler waited for the read: {:?}",
        started.elapsed()
    );
    assert_eq!(reply["turn"], id);
    assert_eq!(reply["sees"], "pending");
    assert!(
        reply.get("scope").is_none(),
        "no scope line before the read has finished"
    );
    // While it waits, the caller's polls see the card's progress, and no answer.
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(id)["note"] != WAITING && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let waiting = state(id);
    assert_eq!(
        (
            waiting["note"].as_str(),
            waiting["done"].as_bool(),
            waiting["text"].as_str()
        ),
        (Some(WAITING), Some(false), Some(""))
    );
    assert!(waiting.get("scope").is_none());
    // The person answers; the turn goes on, and the scope comes with its first progress.
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(id)["done"] != true && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let done = state(id);
    assert_eq!(
        (
            done["done"].as_bool(),
            done["text"].as_str(),
            done["note"].as_str()
        ),
        (Some(true), Some("done"), Some(""))
    );
    assert_eq!(done["scope"], "not_proved");
    assert_eq!(done["sees"], "title");
}

#[test]
fn a_turn_without_its_audit_line_does_not_start() {
    let _turns = crate::control_ask_window::turns_serial();
    let id = "turn-unaudited";
    crate::control_ask_window::begin(id);
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = ran.clone();
    start(
        id,
        |_, _| Reading::TitleOnly,
        || false,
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
    let _turns = crate::control_ask_window::turns_serial();
    // `ask` must not call the read itself: it hands the read to `start`.
    let src = include_str!("control_ask_window.rs");
    let ask = &src[src.find("fn ask(handle").unwrap()..src.find("pub fn actions(").unwrap()];
    assert!(ask.contains("control_ask_window_turn::start("));
    let (call, hand_over) = (
        ask.find("read_window_live(").unwrap(),
        ask.find("control_ask_window_turn::start(").unwrap(),
    );
    assert!(
        hand_over < call,
        "the read sits inside the closure given to `start`"
    );
}

type Flag = std::sync::Arc<std::sync::atomic::AtomicBool>;

fn flag() -> Flag {
    Flag::default()
}

fn set(f: &Flag) {
    f.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn is(f: &Flag) -> bool {
    f.load(std::sync::atomic::Ordering::SeqCst)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(done(), "{what}");
}

/// A turn whose read blocks until released, and which says whether it audited and ran.
fn blocked(id: &'static str, private: bool) -> (mpsc::Sender<()>, Flag, Flag) {
    crate::control_ask_window::begin(id);
    let (release, held) = mpsc::channel::<()>();
    let (audited, ran) = (flag(), flag());
    let (a, r) = (audited.clone(), ran.clone());
    start(
        id,
        move |_, _| {
            let _ = held.recv_timeout(Duration::from_secs(30));
            Reading::TitleOnly
        },
        move || private,
        move |_| {
            set(&a);
            Ok(())
        },
        move |_| {
            set(&r);
            Ok("x".into())
        },
    );
    (release, audited, ran)
}

#[test]
fn a_turn_cancelled_while_the_read_blocks_never_audits_or_runs() {
    let _turns = crate::control_ask_window::turns_serial();
    // N1.
    let (release, audited, ran) = blocked("turn-cancelled-mid-read", false);
    assert!(crate::control_ask_window_cancel::cancel(
        "turn-cancelled-mid-read"
    ));
    release.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !is(&audited) && !is(&ran),
        "audited: {}, ran: {}",
        is(&audited),
        is(&ran)
    );
}

#[test]
fn a_turn_evicted_mid_read_never_audits_or_runs() {
    let _turns = crate::control_ask_window::turns_serial();
    // N1: a record forgotten while the read blocks.
    let (release, audited, ran) = blocked("turn-evicted-mid-read", false);
    crate::control_ask_window::with_turns(|t| t.remove("turn-evicted-mid-read"));
    release.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!is(&audited) && !is(&ran));
}

#[test]
fn a_turn_cancelled_after_the_audit_never_runs() {
    let _turns = crate::control_ask_window::turns_serial();
    // N1: again before the model.
    let id = "turn-cancelled-after-audit";
    crate::control_ask_window::begin(id);
    let (go, held) = mpsc::channel::<()>();
    let (audited, ran) = (flag(), flag());
    let (a, r) = (audited.clone(), ran.clone());
    start(
        id,
        |_, _| Reading::TitleOnly,
        || false,
        move |_| {
            set(&a);
            let _ = held.recv_timeout(Duration::from_secs(30));
            Ok(())
        },
        move |_| {
            set(&r);
            Ok("x".into())
        },
    );
    wait_until("the audit ran", || is(&audited));
    crate::control_ask_window_cancel::cancel(id);
    go.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!is(&ran));
}

#[test]
fn private_mode_switched_on_while_the_card_is_up_stops_the_turn_before_the_model() {
    let _turns = crate::control_ask_window::turns_serial();
    // N5.
    let (release, audited, ran) = blocked("turn-went-private", true);
    release.send(()).unwrap();
    wait_until("the turn finished", || {
        state("turn-went-private")["done"] == true
    });
    assert!(is(&audited), "the line is written before the check");
    assert!(!is(&ran), "the model was not called");
    assert_eq!(
        state("turn-went-private")["note"],
        crate::private_mode::PAUSED
    );
    assert_eq!(state("turn-went-private")["text"], "");
    // And with Private mode off the same turn runs.
    let (release, _, ran) = blocked("turn-not-private", false);
    release.send(()).unwrap();
    wait_until("the model ran", || is(&ran));
}

#[test]
fn the_real_handler_hands_the_turn_the_private_check() {
    let _turns = crate::control_ask_window::turns_serial();
    let src = include_str!("control_ask_window.rs");
    let ask = &src[src.find("fn ask(handle").unwrap()..src.find("pub fn actions(").unwrap()];
    assert!(ask.contains("crate::private_mode::is_on,"));
    let turn = include_str!("control_ask_window_turn.rs");
    let (check, run) = (
        turn.find("if private()").unwrap(),
        turn.find("let result = run(").unwrap(),
    );
    assert!(
        check < run,
        "Private mode is read before the model is called"
    );
}
