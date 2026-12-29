use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use super::*;

/// What happened, in order.
type Log = Arc<Mutex<Vec<&'static str>>>;

fn note(log: &Log, what: &'static str) {
    log.lock().unwrap().push(what);
}

struct Stand {
    log: Log,
    stop_after: RefCell<Option<usize>>,
    setting_changed: bool,
    receipt_fails: bool,
    /// What the shell says of "still wanted?" (a Stop, Private mode, a lock...): `false` after one of them.
    wanted: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Stand {
    fn new() -> Stand {
        Stand { log: Arc::default(), stop_after: RefCell::new(None), setting_changed: false, receipt_fails: false, wanted: Arc::new(|| true) }
    }

    /// Run `request` (a stand-in for the fetch) between the steps.
    fn run(&self, limit: Duration, request: impl FnOnce() -> Result<&'static str, String> + Send + 'static) -> Result<&'static str, String> {
        self.run_wanting(limit, move |_| request())
    }

    /// The same, for a request that asks "still wanted?".
    fn run_wanting(&self, limit: Duration, request: impl FnOnce(&dyn Fn() -> bool) -> Result<&'static str, String> + Send + 'static) -> Result<&'static str, String> {
        let (log, looked) = (self.log.clone(), RefCell::new(0usize));
        let may_go = || {
            note(&log, "may_go");
            *looked.borrow_mut() += 1;
            // `stop_after`: the n-th look finds the turn stopped.
            (*self.stop_after.borrow() == Some(*looked.borrow())).then(|| "the turn was stopped.".to_string())
        };
        let may_show = || {
            note(&log, "may_show");
            *looked.borrow_mut() += 1;
            (*self.stop_after.borrow() == Some(*looked.borrow())).then(|| "the turn was stopped. It may have been sent. Nothing is shown.".to_string())
        };
        let (l2, l3, l4) = (self.log.clone(), self.log.clone(), self.log.clone());
        let changed = || {
            note(&l2, "setting");
            self.setting_changed
        };
        let receipt = || {
            note(&l3, "receipt");
            if self.receipt_fails { Err("the receipt could not be written.".to_string()) } else { Ok(()) }
        };
        let mark = || note(&l4, "outside");
        let gates = Gates { may_go: &may_go, may_show: &may_show, setting_changed: &changed, setting_said: "the setting changed, so nothing was sent.", failed: "The search could not run", receipt: &receipt, mark_outside: &mark, wanted: self.wanted.clone() };
        let log = self.log.clone();
        send(&gates, limit, move |wanted| {
            note(&log, "request");
            request(wanted)
        })
    }

    fn seen(&self) -> Vec<&'static str> {
        self.log.lock().unwrap().clone()
    }
}

#[test]
fn the_steps_go_in_their_order_and_the_outside_text_is_marked_before_the_request_leaves() {
    let stand = Stand::new();
    assert_eq!(stand.run(Duration::from_secs(5), || Ok("answer")), Ok("answer"));
    assert_eq!(stand.seen(), ["may_go", "setting", "receipt", "outside", "request", "may_show"]);
}

#[test]
fn an_error_from_the_site_comes_after_the_outside_text_was_marked() {
    let stand = Stand::new();
    let said = stand.run(Duration::from_secs(5), || Err("the page is image/png, not text, said the site.".to_string())).unwrap_err();
    assert!(said.contains("image/png") && said.contains("Nothing more was sent"), "{said}");
    assert!(stand.seen().contains(&"outside"), "a site's own words came back, so the outside text was marked: {:?}", stand.seen());
    assert!(stand.seen().iter().position(|s| *s == "outside") < stand.seen().iter().position(|s| *s == "request"));
}

#[test]
fn a_request_that_is_refused_marks_nothing_and_sends_nothing() {
    let stopped = Stand::new();
    *stopped.stop_after.borrow_mut() = Some(1);
    assert!(stopped.run(Duration::from_secs(5), || Ok("x")).unwrap_err().contains("stopped"));
    assert_eq!(stopped.seen(), ["may_go"], "refused at the first look: nothing else ran");

    let changed = Stand { setting_changed: true, ..Stand::new() };
    assert!(changed.run(Duration::from_secs(5), || Ok("x")).unwrap_err().contains("setting changed"));
    assert_eq!(changed.seen(), ["may_go", "setting"]);

    let no_receipt = Stand { receipt_fails: true, ..Stand::new() };
    assert!(no_receipt.run(Duration::from_secs(5), || Ok("x")).unwrap_err().contains("receipt"));
    assert_eq!(no_receipt.seen(), ["may_go", "setting", "receipt"], "a receipt that cannot be kept sends nothing and marks nothing");
}

#[test]
fn a_stop_after_the_request_shows_nothing_of_it() {
    let stand = Stand::new();
    *stand.stop_after.borrow_mut() = Some(2);
    let said = stand.run(Duration::from_secs(5), || Ok("secret answer")).unwrap_err();
    assert!(said.contains("stopped") && said.contains("Nothing is shown") && !said.contains("secret"), "{said}");
}

/// A Stop, a lock or Private mode ends the request with an error of its own: the person's own act is said, not that the web failed.
#[test]
fn a_stop_while_the_request_runs_is_said_however_it_ended() {
    let ends: [fn() -> Result<&'static str, String>; 3] = [
        || Err("the request is no longer wanted".to_string()),
        || panic!("as a test"),
        || { std::thread::sleep(Duration::from_millis(400)); Ok("late") },
    ];
    for end in ends {
        let stand = Stand::new();
        *stand.stop_after.borrow_mut() = Some(2);
        assert_eq!(stand.run(Duration::from_millis(100), end).unwrap_err(), "the turn was stopped. It may have been sent. Nothing is shown.");
    }
}

#[test]
fn a_request_that_takes_longer_than_its_time_ends_with_the_true_end() {
    let stand = Stand::new();
    let began = Instant::now();
    let said = stand
        .run(Duration::from_millis(30), || {
            std::thread::sleep(Duration::from_millis(600));
            Ok("late")
        })
        .unwrap_err();
    assert!(began.elapsed() < Duration::from_millis(400), "not waited for: {:?}", began.elapsed());
    assert!(said.contains("took longer than") && said.contains("Nothing is shown"), "{said}");
    assert_eq!(stand.seen(), ["may_go", "setting", "receipt", "outside", "request", "may_show"]);
}

/// Whatever ended a request that was sent, its answer begins with the one fixed sentence, said once; what stopped it before does not.
#[test]
fn every_request_that_was_sent_and_brought_nothing_begins_the_same() {
    for (why, whole) in [
        ("server said HTTP 404", "The search could not run: server said HTTP 404. Nothing more was sent."),
        ("Error: your SearXNG did not answer (x). It was not sent on.", "The search could not run: your SearXNG did not answer (x). It was not sent on. Nothing more was sent."),
        ("The search could not run: a bot check. Nothing was found out.", "The search could not run: a bot check. Nothing was found out. Nothing more was sent."),
    ] {
        assert_eq!(Stand::new().run(Duration::from_secs(5), move || Err::<&str, _>(why.to_string())).unwrap_err(), whole);
    }
    let slow = Stand::new().run(Duration::from_millis(20), || { std::thread::sleep(Duration::from_millis(300)); Ok("late") }).unwrap_err();
    let crashed = Stand::new().run(Duration::from_secs(5), || -> Result<&str, String> { panic!("as a test") }).unwrap_err();
    for said in [slow, crashed] {
        assert!(said.starts_with("The search could not run: the request "), "{said}");
    }
}

#[test]
fn the_request_has_time_for_both_engines_and_the_plain_page_and_the_start_is_no_part_of_it() {
    assert!(REQUEST_MOST >= Duration::from_secs(80), "the engines' sixty seconds and the plain page's fifteen fit in the request's time");
    assert!(START_MOST >= Duration::from_secs(75), "the start's two steps of thirty seconds and the spawn");
}

#[test]
fn work_that_finishes_in_its_time_is_its_answer() {
    assert_eq!(within(Duration::from_secs(5), || 7), Within::Done(7));
    assert_eq!(within(Duration::from_millis(10), || std::thread::sleep(Duration::from_millis(300))), Within::TooSlow);
}

#[test]
fn the_wait_ends_when_the_card_is_answered_when_it_is_used_up_and_when_the_agent_is_gone() {
    let step = Duration::from_millis(2);
    let yes = || true;
    let no = || false;
    assert_eq!(wait_for(&no, &yes, Duration::from_secs(5), step), Waited::Answered, "not pending any more");
    assert_eq!(wait_for(&yes, &yes, Duration::from_millis(20), step), Waited::TimedOut);
    let began = Instant::now();
    assert_eq!(wait_for(&yes, &no, Duration::from_secs(5), step), Waited::Gone, "the harness is gone: let go at once");
    assert!(began.elapsed() < Duration::from_secs(1));
    // Gone in the middle of the wait.
    let looks = std::cell::Cell::new(0);
    let goes = || {
        looks.set(looks.get() + 1);
        looks.get() < 5
    };
    assert_eq!(wait_for(&yes, &goes, Duration::from_secs(5), step), Waited::Gone);
}

/// A Stop during the browser's start lets the search's place go at once, and a failed start is passed on (round 7).
#[test]
fn the_browsers_start_ends_with_the_turn_and_a_failed_start_is_passed_on() {
    let step = Duration::from_millis(2);
    let open = || true;
    assert_eq!(warmed(Duration::from_secs(5), &open, step, || Ok(())), Warm::Up);
    match warmed(Duration::from_secs(5), &open, step, || Err("Error: no chrome.".to_string())) {
        Warm::Failed(said) => assert!(said.starts_with("the search browser could not be started (") && said.contains("no chrome") && !said.contains("Error:"), "{said}"),
        other => panic!("{other:?}"),
    }
    match warmed(Duration::from_millis(30), &open, step, || Ok(std::thread::sleep(Duration::from_millis(400)))) {
        Warm::Failed(said) => assert!(said.contains("could not be started") && said.contains("did not start within"), "{said}"),
        other => panic!("{other:?}"),
    }
    // The turn ends during a start that would take minutes: the place is let go at once, not after the start's time.
    let looks = std::cell::Cell::new(0);
    let ends = || {
        looks.set(looks.get() + 1);
        looks.get() < 4
    };
    let began = Instant::now();
    assert_eq!(warmed(Duration::from_secs(75), &ends, step, || {
        std::thread::sleep(Duration::from_secs(5));
        Ok(())
    }), Warm::Gone);
    assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
}

/// Hermes' bridge calls as `hermes:gateway` while the person's turn is open for `hermes:main`: its calls were refused every time.
#[test]
fn a_call_is_answered_as_the_mind_whose_open_turn_it_is() {
    let gateway = || Some(Ok("hermes:gateway".to_string()));
    assert_eq!(who_answers(gateway(), || Some("hermes:main".to_string())), Ok("hermes:main".to_string()));
    assert_eq!(who_answers(Some(Ok("pi:main".into())), || Some("pi:main".to_string())), Ok("pi:main".to_string()));
    assert_eq!(who_answers(gateway(), || None), Err(NotAsked::NoTurn), "no turn of the person's is open in the chat: nothing is asked");
    assert_eq!(who_answers(Some(Ok("pi:main".into())), || None), Err(NotAsked::NoTurn));
}

#[test]
fn the_companion_and_a_caller_not_believed_never_reach_the_turn() {
    let consulted = std::cell::Cell::new(false);
    let attached = || {
        consulted.set(true);
        Some("pi:main".to_string())
    };
    assert_eq!(who_answers(None, attached), Err(NotAsked::NotAnAgent));
    assert_eq!(who_answers(Some(Err("the token is not known.".into())), attached), Err(NotAsked::Why("the token is not known.".into())));
    assert!(!consulted.get(), "a turn is looked at only for a caller the shell believes");
}

/// #2049 web 2c, point 1: the search and the fetch read "still wanted?" before each step that would send more, and it says no after a
/// Stop, Private mode, a lock, the end of the turn, and once the thread was let go.
#[test]
fn the_request_is_told_it_is_not_wanted_when_the_shell_stops_it() {
    let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (flag, said) = (stopped.clone(), seen.clone());
    let stand = Stand { wanted: Arc::new({ let flag = stopped.clone(); move || !flag.load(std::sync::atomic::Ordering::SeqCst) }), ..Stand::new() };
    let out = stand.run_wanting(Duration::from_secs(5), move |wanted| {
        said.lock().unwrap().push(wanted());
        flag.store(true, std::sync::atomic::Ordering::SeqCst); // a Stop, in the middle of the first engine
        said.lock().unwrap().push(wanted());
        Ok("x")
    });
    assert_eq!(*seen.lock().unwrap(), [true, false], "wanted before the Stop, not wanted after it");
    let _ = (out, stopped);
}

#[test]
fn a_request_that_was_let_go_after_its_time_is_told_it_is_not_wanted_any_more() {
    let answers = Arc::new(Mutex::new(Vec::new()));
    let said = answers.clone();
    let stand = Stand::new();
    let out = stand.run_wanting(Duration::from_millis(30), move |wanted| {
        said.lock().unwrap().push(wanted());
        std::thread::sleep(Duration::from_millis(200));
        said.lock().unwrap().push(wanted()); // the next engine, the next redirect
        Ok("late")
    });
    assert!(out.unwrap_err().contains("took longer"));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(*answers.lock().unwrap(), [true, false], "the thread that was let go sends nothing more");
}

#[test]
fn a_request_that_crashes_is_a_failure_not_a_slow_one() {
    let stand = Stand::new();
    let began = Instant::now();
    let said = stand.run(Duration::from_secs(5), || panic!("the page reader crashed")).unwrap_err();
    assert!(began.elapsed() < Duration::from_secs(2), "the end is heard at once, not after the limit: {:?}", began.elapsed());
    assert!(said.contains("stopped without an answer") && !said.contains("took longer") && said.contains("Nothing is shown"), "{said}");
}
