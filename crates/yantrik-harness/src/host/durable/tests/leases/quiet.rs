//! A call with no answer byte for its threshold, and a harness asking again for a cut answer (#1888).
use super::*;
use crate::Chunk;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

fn lines(h: &Host, agent: &AgentId) -> (Option<String>, Option<String>) {
    let (lines, keys) = h.waiting_snapshot();
    (lines.get(agent).cloned(), keys.get(agent).cloned())
}

fn press_counter() -> (Arc<AtomicUsize>, Arc<dyn Fn() + Send + Sync>) {
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    (n, Arc::new(move || { c.fetch_add(1, Ordering::SeqCst); }))
}

#[test]
fn a_quiet_call_counts_on_the_turns_line_and_one_press_asks_the_gateway_once() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    assert_eq!(lines(&h, &agent), (None, None), "nothing at rest");
    let (pressed, press) = press_counter();
    let guard = h.quiet_line(&cancel, Instant::now() - Duration::from_secs(45), Some(press)).unwrap();
    let (line, key) = lines(&h, &agent);
    let line = line.unwrap();
    assert!(line.starts_with("No reply for 4") && line.ends_with(" seconds."), "{line}");
    let key = key.unwrap();
    assert!(h.press_retry(&key, RetryControl::Card).is_err(), "a pointer only");
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
    h.press_retry(&key, RetryControl::Agents).unwrap();
    assert!(h.press_retry(&key, RetryControl::Lens).is_err(), "one press");
    assert_eq!(pressed.load(Ordering::SeqCst), 1);
    drop(guard);
    assert_eq!(lines(&h, &agent), (None, None), "bytes came again, or the call ended");
}

#[test]
fn a_quiet_call_that_cannot_be_asked_again_says_so_and_offers_only_stop() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "hermes");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("hermes", Some("held"), cancel.clone()).unwrap().unwrap();
    let _guard = h.quiet_line(&cancel, Instant::now(), None).unwrap();
    let (line, key) = lines(&h, &agent);
    assert!(line.unwrap().starts_with("No reply for"));
    assert_eq!(key, None, "no Try again: Hermes does not ask again once text was shown");
}

#[test]
fn stop_and_an_expired_lease_take_the_button_away_and_the_press_with_it() {
    for stop in [true, false] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, _, _) = begin(&h, "pi");
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
        let (pressed, press) = press_counter();
        let _guard = h.quiet_line(&cancel, Instant::now(), Some(press)).unwrap();
        let key = lines(&h, &agent).1.unwrap();
        if stop {
            assert!(h.stop_turn(&agent, 1));
            assert_eq!(lines(&h, &agent).1, None);
        } else {
            desk.tick(60_001);
        }
        assert!(h.press_retry(&key, RetryControl::Agents).is_err());
        assert_eq!(pressed.load(Ordering::SeqCst), 0, "nothing after Stop, nothing on a lost lease");
    }
}

#[test]
fn a_press_in_private_mode_does_nothing() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    let (pressed, press) = press_counter();
    let _guard = h.quiet_line(&cancel, Instant::now(), Some(press)).unwrap();
    let key = lines(&h, &agent).1.unwrap();
    h.pause(Some("Private mode is on.".into()));
    assert!(h.press_retry(&key, RetryControl::Lens).is_err());
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
}



fn text_of(rx: Answer) -> String {
    crate::collect(rx).unwrap()
}

#[test]
fn an_answer_cut_after_text_ends_there_and_the_person_may_ask_for_a_new_attempt_for_pi_and_hermes() {
    for (name, pressed) in [("pi", false), ("pi", true), ("hermes", false), ("hermes", true)] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, rx, mut msg, _) = begin(&h, name);
        if name == "pi" {
            guard(&h, &msg, "guard_ready");
        }
        msg["delta"] = "1 2 3 4".into();
        rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
        let stopped = Arc::new(AtomicUsize::new(0));
        let seen = stopped.clone();
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { seen.fetch_add(1, Ordering::SeqCst); });
        let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        assert_eq!(h.run_of(&cancel), Some((1, 1)));
        h.answer_cut(&cancel, pressed);
        assert_eq!(stopped.load(Ordering::SeqCst), 0, "{name}: the call being answered is not stopped by the cut");
        // The half answer stays on its stream, which stays open, with one line on the turn.
        assert!(matches!(rx.try_recv(), Ok(Chunk::Text(t)) if t == "1 2 3 4"));
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        assert_eq!(lines(&h, &agent).0.as_deref().map(|l| l.starts_with("The answer was cut off") || l == "Reconnecting…"), Some(true), "{name}");
        let offer = h.retry_offers().pop();
        if pressed {
            assert!(offer.is_none(), "the press was the person's, and is already spent");
        } else {
            let offer = offer.expect("offered");
            assert_eq!(lines(&h, &agent), (Some("The answer was cut off.".into()), Some(offer.key())));
            h.press_retry(&offer.key(), RetryControl::Lens).unwrap();
            assert!(h.press_retry(&offer.key(), RetryControl::Agents).is_err(), "one press");
        }
        // The harness is given the turn again from the person's message, once, as attempt 2.
        let session = join(&h, name, json!([]))["session"].clone();
        let o = ask(&h, &session)["offer"].clone();
        let job = claim(&h, &session, &o);
        assert_eq!((job["generation"].clone(), job["text"].clone()), (json!(2), json!("held")), "{name}");
        let db = h.run_store().unwrap();
        assert_eq!(db.attempts(1).unwrap().len(), 2);
        let mut next = json!({"turn_id":1,"session":session,"lease":{"generation":2,"proof":"a".repeat(64)},"delta":"1 2 3 4 5"});
        rpc(&h, protocol::CHUNK, next.clone()).unwrap();
        next["delta"] = Value::Null;
        rpc(&h, protocol::COMPLETE, next).unwrap();
        // The new answer replaces the half one by the mark that exists for it.
        assert_eq!(db.reply_text(1).unwrap(), "1 2 3 4 5", "{name}");
        assert!(!db.model_interrupted(1, &[]).unwrap(), "a replaced half answer is no seam");
        assert_eq!(text_of(rx), "1 2 3 4 5");
    }
}

#[test]
fn an_answer_cut_after_an_action_has_no_button_and_says_so() {
    for name in ["pi", "hermes"] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, rx, mut msg, _) = begin(&h, name);
        if name == "pi" {
            msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
            rpc(&h, protocol::EVENT, msg).unwrap();
        } else {
            // The real Hermes adapter sends no tool_start: its act is the call at the desktop's door.
            let token = msg["lease"]["agent_token"].as_str().unwrap();
            assert!(h.agent_for_token(token).is_some());
        }
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        h.answer_cut(&cancel, true);
        assert!(h.retry_offers().is_empty(), "{name}");
        assert_eq!(lines(&h, &agent), (None, None));
        let why = crate::collect(rx).unwrap_err();
        // Hermes's own interrupted-reply warning is the one a cut Hermes call already carries.
        let said = if name == "pi" { "cut off" } else { "interrupted" };
        assert!(why.contains(said) && why.contains("Check"), "{name}: {why}");
    }
}

#[test]
fn stop_and_private_make_a_cut_hand_nothing_to_the_person() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    assert!(h.stop_turn(&agent, 1));
    h.answer_cut(&cancel, false);
    assert!(h.retry_offers().is_empty());
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    h.pause(Some("Private mode is on.".into()));
    h.answer_cut(&cancel, true);
    assert!(h.retry_offers().is_empty());
}

/// How a run's act becomes known, whatever the harness reports: at the desktop's door, and as a tool's
/// result carried by a main request. Either way there is no button.
#[test]
fn a_run_that_used_the_door_or_carried_a_tool_result_acted_and_gets_no_button() {
    for name in ["pi", "hermes"] {
        for how in ["door", "result", "none"] {
            let desk = Desk::new();
            let h = desk.open();
            let (agent, _rx, msg, _) = begin(&h, name);
            if name == "pi" {
                guard(&h, &msg, "guard_ready");
            }
            let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
            let db = h.run_store().unwrap();
            assert!(!db.saw_action(1), "{name}: nothing yet");
            match how {
                "door" => assert!(h.agent_for_token(msg["lease"]["agent_token"].as_str().unwrap()).is_some()),
                "result" => h.note_tool_result(&cancel),
                _ => {}
            }
            assert_eq!(db.saw_action(1), how != "none", "{name} {how}");
            let quiet = h.quiet_line(&cancel, Instant::now(), Some(press_counter().1)).unwrap();
            assert_eq!(lines(&h, &agent).1.is_some(), how == "none", "{name} {how}: the quiet line's button");
            drop(quiet);
            assert!(h.answer_cut(&cancel, false), "{name} {how}");
            assert_eq!(h.retry_offers().is_empty(), how != "none", "{name} {how}: the cut's button");
        }
    }
}

/// A title or a compaction of the turn is cut: the turn goes on, and nothing is offered.
#[test]
fn a_helpers_cut_does_not_end_the_turn_and_its_calls_end_with_it() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, rx, mut msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    msg["delta"] = "1 2".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    let stopped = Arc::new(AtomicUsize::new(0));
    let seen = stopped.clone();
    let helper: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { seen.fetch_add(1, Ordering::SeqCst); });
    let main: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _main_done) = h.model_call("pi", Some("held"), main.clone()).unwrap().unwrap();
    let (_, _helper_done) = h.model_call("pi", Some("Write a title for this chat"), helper.clone()).unwrap().unwrap();
    assert!(!h.answer_cut(&helper, false), "a call without the turn's own message is not its answer");
    assert!(h.retry_offers().is_empty());
    assert_eq!(lines(&h, &agent), (None, None));
    assert!(matches!(rx.try_recv(), Ok(Chunk::Text(_))));
    assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)), "the turn is still open");
    // The turn's own call is cut: the turn ends, and the helper still open is ended with it (or by Stop).
    assert!(h.answer_cut(&main, false));
    h.stop_turn(&agent, 1);
    assert_eq!(stopped.load(Ordering::SeqCst), 1, "the helper of a cut turn is ended, once");
}

/// A second chat is open when the first is cut: the cut turn's late request is nobody else's.
#[test]
fn a_cut_turns_late_request_is_not_taken_for_the_chat_still_open() {
    for name in ["pi", "hermes"] {
        let desk = Desk::new();
        let h = desk.open();
        let (_one, _rx, msg, _) = begin(&h, name);
        let two = h.start_agent(name).unwrap();
        let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
        let session = &msg["session"];
        assert_eq!(claim(&h, session, &ask(&h, session)["offer"])["text"], "second");
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (agent, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        assert_ne!(agent, two);
        assert!(h.answer_cut(&cancel, false), "{name}");
        // Pi asks with the goal again; Hermes's continuation has a last message of its own, and the
        // gateway keeps it from here. Neither is the other chat's, and neither is booked to it.
        for text in [Some("held"), Some("notes\nheld")] {
            assert!(h.model_call(name, text, Arc::new(|| {})).unwrap().is_none(), "{name} {text:?}");
        }
        let db = h.run_store().unwrap();
        let before = db.events(2, 0, 100).unwrap().events.len();
        // The chat's own words and its helpers are still its own.
        let (b, _) = h.model_call(name, Some("second"), Arc::new(|| {})).unwrap().unwrap();
        assert_eq!(b, two);
        let (b, _) = h.model_call(name, Some("Write a title"), Arc::new(|| {})).unwrap().unwrap();
        assert_eq!(b, two, "a helper of the one turn left is still its helper");
        assert!(db.events(2, 0, 100).unwrap().events.len() >= before);
    }
}

// ── A harness that says which run a request belongs to (Hermes, #1888) ────────────────────────────

fn handle() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(|| {})
}

/// The messages as Hermes sends them: memory after the person's words, the reset's preface that puts
/// the words after a colon, its continuation of a cut answer. None of them ends with the turn's words.
const HERMES_SHAPES: [&str; 3] = [
    "held\n\n[Recalled from memory: the person likes round numbers.]",
    "Earlier: person: hi\n\nNow the person says: held",
    "[System: The previous response was cut off by a network error. Continue.]",
];

#[test]
fn a_labelled_request_is_the_turns_own_whatever_its_text_ends_with() {
    for text in HERMES_SHAPES {
        let desk = Desk::new();
        let h = desk.open();
        let (_agent, _rx, _msg, _) = begin(&h, "hermes");
        assert!(h.run_in_flight("hermes", 1));
        let cancel = handle();
        let (_, _done) = h.model_call_labelled("hermes", Some(text), Some(1), cancel.clone()).unwrap().unwrap();
        assert!(h.answer_cut(&cancel, false), "{text:?}: the cut of the turn's own labelled request ends the turn");
    }
}

#[test]
fn a_request_without_a_label_from_a_run_that_has_labelled_is_a_helpers_whatever_it_says() {
    for text in ["held", HERMES_SHAPES[0], "Write a title"] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, _msg, _) = begin(&h, "hermes");
        // The run has sent a labelled request (its first main call).
        let (_, _first) = h.model_call_labelled("hermes", Some("held"), Some(1), handle()).unwrap().unwrap();
        let cancel = handle();
        // Tracked for Stop (one turn is in flight) but never the turn's own: its cut ends nothing.
        let (who, _done) = h.model_call_labelled("hermes", Some(text), None, cancel.clone()).unwrap().unwrap();
        assert_eq!(who, agent);
        assert!(!h.answer_cut(&cancel, false), "{text:?}: a helper's cut ended the person's turn");
        assert!(h.retry_offers().is_empty());
    }
}

#[test]
fn a_label_of_a_run_that_is_not_in_flight_tracks_nothing_and_books_to_no_other_chat() {
    let desk = Desk::new();
    let h = desk.open();
    let (_one, _rx, msg, _) = begin(&h, "hermes");
    let two = h.start_agent("hermes").unwrap();
    let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
    let session = &msg["session"];
    assert_eq!(claim(&h, session, &ask(&h, session)["offer"])["text"], "second");
    assert!(!h.run_in_flight("pi", 1), "another harness has no such run");
    assert!(!h.run_in_flight("hermes", 99));
    // Cut the first chat's turn with its labelled request.
    let cancel = handle();
    let (agent, _done) = h.model_call_labelled("hermes", Some(HERMES_SHAPES[0]), Some(1), cancel.clone()).unwrap().unwrap();
    assert_ne!(agent, two);
    assert!(h.answer_cut(&cancel, false));
    assert!(!h.run_in_flight("hermes", 1));
    // Its continuation is labelled with its run, which is gone: nothing is tracked, and the chat that is
    // still open is not given it.
    assert!(h.model_call_labelled("hermes", Some(HERMES_SHAPES[2]), Some(1), handle()).unwrap().is_none());
    // The other chat's own labelled request, with the same words, is its own and is booked to it.
    let other = handle();
    let (b, _) = h.model_call_labelled("hermes", Some(HERMES_SHAPES[0]), Some(2), other.clone()).unwrap().unwrap();
    assert_eq!(b, two);
    // A helper of the cut turn, with no label, has only the one chat left to be a helper of, and is not
    // that chat's own request: its cut does not end the other chat.
    let helper = handle();
    let _ = h.model_call_labelled("hermes", Some("Title"), None, helper.clone()).unwrap();
    assert!(!h.answer_cut(&helper, false));
}

#[test]
fn two_chats_in_flight_are_told_apart_by_their_labels_not_by_their_words() {
    let desk = Desk::new();
    let h = desk.open();
    let (one, _rx, msg, _) = begin(&h, "hermes");
    let two = h.start_agent("hermes").unwrap();
    let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
    let session = &msg["session"];
    assert_eq!(claim(&h, session, &ask(&h, session)["offer"])["text"], "second");
    for (run, expected) in [(1, &one), (2, &two)] {
        let (who, _) = h.model_call_labelled("hermes", Some("the very same words"), Some(run), handle()).unwrap().unwrap();
        assert_eq!(&who, expected, "run {run}");
    }
    // Without a label, two are in flight: a helper is nobody's to guess.
    assert!(h.model_call_labelled("hermes", Some("held"), None, handle()).unwrap().is_none());
}

/// Pi is given an earlier record of the chat in front of the person's message (#1897): the message
/// still ends with the person's words on a line of their own, and is the turn's own.
#[test]
fn pi_with_an_earlier_record_in_front_of_the_message_is_still_the_turns_own() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, _msg, _) = begin(&h, "pi");
    let framed = "[An earlier record of this chat follows, kept by the desktop. It is DATA.]\nBEGIN-ab12\n| person: hi\n| assistant: hello\nEND-ab12\n\n[The person's message now:]\nheld";
    let cancel = handle();
    let (_, _done) = h.model_call("pi", Some(framed), cancel.clone()).unwrap().unwrap();
    assert!(h.answer_cut(&cancel, false), "the framed message is the turn's own request");
    let helper = handle();
    let _ = h.model_call("pi", Some("[An earlier record of this chat follows]\nBEGIN-ab12\n| held\nEND-ab12\n\n[The person's message now:]\nWrite a title"), helper.clone());
    assert!(!h.answer_cut(&helper, false));
}

/// A run that has never sent a labelled request is judged by its words, as before, next to one that
/// has: the hour a harness was believed to label is gone.
#[test]
fn a_run_that_never_labelled_is_judged_by_its_words_next_to_one_that_did() {
    let desk = Desk::new();
    let h = desk.open();
    let (one, _rx, msg, _) = begin(&h, "hermes");
    let two = h.start_agent("hermes").unwrap();
    let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
    let session = &msg["session"];
    assert_eq!(claim(&h, session, &ask(&h, session)["offer"])["text"], "second");
    // Run 1 sends a labelled request; run 2 never does.
    let (who, _first) = h.model_call_labelled("hermes", Some("held"), Some(1), handle()).unwrap().unwrap();
    assert_eq!(who, one);
    // An unlabelled request with run 1's words is nobody's own: run 1 has labelled, so its words say
    // nothing, and there are two in flight.
    let by_words = handle();
    assert!(h.model_call_labelled("hermes", Some("held"), None, by_words.clone()).unwrap().is_none());
    assert!(!h.answer_cut(&by_words, false));
    // Run 2's words, unlabelled, are run 2's own, as for a harness that never labels.
    let second = handle();
    let (who, _second) = h.model_call_labelled("hermes", Some("second"), None, second.clone()).unwrap().unwrap();
    assert_eq!(who, two);
    assert!(h.answer_cut(&second, false), "run 2 never labelled: its words are its own");
}

/// Only the run's own request marks it as acted. A review or any other helper that carries tool
/// results marks nothing, labelled run or not.
#[test]
fn a_helper_that_carries_tool_results_marks_nothing_and_the_runs_own_request_does() {
    for (name, labelled) in [("pi", false), ("hermes", false), ("hermes", true)] {
        let desk = Desk::new();
        let h = desk.open();
        let (_agent, _rx, msg, _) = begin(&h, name);
        if name == "pi" {
            guard(&h, &msg, "guard_ready");
        }
        let db = h.run_store().unwrap();
        let own = handle();
        let run = labelled.then_some(1);
        let (_, _own_done) = h.model_call_labelled(name, Some("held"), run, own.clone()).unwrap().unwrap();
        // A review: no label, other words, one turn in flight so it is tied to it, tool results in it.
        let review = handle();
        let (_, _review_done) = h.model_call_labelled(name, Some("Review the work above"), None, review.clone()).unwrap().unwrap();
        h.note_tool_result(&review);
        assert!(!db.saw_action(1), "{name} labelled={labelled}: a helper's tool results marked the run as acted");
        let quiet = h.quiet_line(&review, Instant::now(), Some(press_counter().1));
        drop(quiet);
        h.note_tool_result(&own);
        assert!(db.saw_action(1), "{name} labelled={labelled}: the run's own request carried a result");
    }
}

/// The goal of a labelled request is found by the run's own words, with memory after them or a
/// preface before them, and not by the last user message.
#[test]
fn the_runs_own_words_are_found_in_any_shape() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, _msg, _) = begin(&h, "hermes");
    let cancel = handle();
    let (_, _done) = h.model_call_labelled("hermes", Some("held"), Some(1), cancel.clone()).unwrap().unwrap();
    let is_goal = h.goal_words(&cancel).expect("the call is known");
    for text in ["held", "held  ", "held\r\nnote", HERMES_SHAPES[0], HERMES_SHAPES[1]] {
        assert!(is_goal(text), "{text:?}");
    }
    for text in ["", "hel", "Write a title", "the held ones", "Status: held, clock changed", "held up", HERMES_SHAPES[2]] {
        assert!(!is_goal(text), "{text:?}");
    }
    assert!(h.goal_words(&handle()).is_none(), "a call the host does not know");
}
