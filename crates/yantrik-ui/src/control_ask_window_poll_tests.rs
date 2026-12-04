//! Round 4 of #1513 (review R1, R2, R7): a turn nobody polls is not wanted, and a turn thread that
//! panics still finishes.

use super::*;
use crate::approvals::{self, Outcome};
use crate::ask_window_reading::Reading;
use crate::control_ask_window::{begin, new_id, read_turn, with_turns};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_turn_whose_polls_stop_loses_its_card_and_never_runs() {
    let _turns = crate::control_ask_window::turns_serial();
    let id = new_id();
    assert!(begin(&id));
    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    crate::control_ask_window_turn::start(
        &id,
        |_, card_up| {
            // The real card, in the real store; nobody presses it.
            crate::ask_window_card::ask_live(
                "notepad",
                "Groq",
                "/usr/bin/notepad-thing",
                false,
                card_up,
            );
            Reading::TitleOnly
        },
        || false,
        |_| Ok(()),
        move |_| {
            flag.store(true, Ordering::SeqCst);
            Ok("sent".into())
        },
    );
    until("the card is up", || {
        with_turns(|t| t.get(&id).is_some_and(|t| t.card.is_some()))
    });
    let card = with_turns(|t| t[&id].card.clone().unwrap());
    assert!(alive(&id), "polled just now");
    // yantrik-y stops polling: crashed, killed, or its read failed.
    with_turns(|t| {
        t.get_mut(&id).unwrap().last_polled = Instant::now() - POLL_WITHIN - Duration::from_secs(1)
    });
    assert!(!alive(&id));
    until("the turn is over", || {
        with_turns(|t| t.get(&id).is_some_and(|t| t.done))
    });
    assert_eq!(
        approvals::outcome(&card).unwrap().0,
        Outcome::Withdrawn,
        "the card is taken back"
    );
    assert!(
        approvals::grant(&card).is_err(),
        "pressing it afterwards does nothing"
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !ran.load(Ordering::SeqCst),
        "nothing was sent for a reader that is gone"
    );
}

#[test]
fn a_poll_keeps_a_turn_wanted() {
    let _turns = crate::control_ask_window::turns_serial();
    let id = new_id();
    begin(&id);
    with_turns(|t| {
        t.get_mut(&id).unwrap().last_polled = Instant::now() - POLL_WITHIN - Duration::from_secs(1)
    });
    assert!(!alive(&id) && !card_up(&id, ""));
    read_turn(&id).unwrap();
    assert!(
        alive(&id) && card_up(&id, ""),
        "ask_about_window_read stamps the poll"
    );
}

#[test]
fn a_read_that_panics_leaves_the_turn_done() {
    let _turns = crate::control_ask_window::turns_serial();
    // R2.
    let id = new_id();
    assert!(begin(&id));
    crate::control_ask_window_turn::start(
        &id,
        |_, _| -> Reading { panic!("a11y blew up") },
        || false,
        |_| Ok(()),
        |_| Ok("x".into()),
    );
    until("the turn is done", || with_turns(|t| t[&id].done));
    let r = read_turn(&id).unwrap();
    assert_eq!(
        (r["done"].as_bool(), r["text"].as_str()),
        (Some(true), Some(""))
    );
    assert!(!r["note"].as_str().unwrap().is_empty(), "it says why");
}

fn a_card(n: &str) -> String {
    let asked = approvals::Asked {
        app: "shell",
        action: "ask_about_window",
        grade: "sensitive",
        purpose: "Send what I read in Notes to Groq?",
        published: "Send what I read in Notes to Groq?",
        target: "/usr/bin/notes",
        explained: "Notes isn't a Yantrik app.",
    };
    let verified = approvals::Verified {
        line: "Y Anywhere".into(),
        exe: String::new(),
        ..Default::default()
    };
    approvals::request("Y Anywhere", verified, asked, serde_json::json!({ "n": n }))
        .unwrap()
        .id
}

#[test]
fn a_press_that_lands_as_the_card_is_taken_back_is_honoured() {
    let _turns = crate::control_ask_window::turns_serial();
    // R7: the card is pressed after the last look and before the time-out's withdraw. `wanted` is
    // asked on every tick, the time-out's included, so pressing there lands in that gap.
    let card = a_card(&new_id());
    let answer = crate::ask_window_card::wait_for(&card, Duration::ZERO, &|| {
        let _ = approvals::grant(&card);
        true
    });
    assert_eq!(answer, crate::ask_window_card::Answer::Once);
}

#[test]
fn a_press_for_a_turn_that_lost_its_reader_reads_nothing() {
    let _turns = crate::control_ask_window::turns_serial();
    // S2: the reader is gone; a press that lands as the card is taken back is not an answer
    // anybody will read, so the window is not described for it.
    let card = a_card(&new_id());
    let answer = crate::ask_window_card::wait_for(&card, Duration::from_secs(30), &|| {
        let _ = approvals::grant(&card);
        false
    });
    assert_eq!(answer, crate::ask_window_card::Answer::Unanswered);
}
