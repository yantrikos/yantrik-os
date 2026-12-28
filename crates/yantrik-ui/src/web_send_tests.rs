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
}

impl Stand {
    fn new() -> Stand {
        Stand { log: Arc::default(), stop_after: RefCell::new(None), setting_changed: false, receipt_fails: false }
    }

    /// Run `request` (a stand-in for the fetch) between the steps.
    fn run(&self, limit: Duration, request: impl FnOnce() -> Result<&'static str, String> + Send + 'static) -> Result<&'static str, String> {
        let (log, looked) = (self.log.clone(), RefCell::new(0usize));
        let may_go = || {
            note(&log, "may_go");
            *looked.borrow_mut() += 1;
            // `stop_after`: the n-th look finds the turn stopped.
            (*self.stop_after.borrow() == Some(*looked.borrow())).then(|| "the turn was stopped.".to_string())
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
        let gates = Gates { may_go: &may_go, setting_changed: &changed, setting_said: "the setting changed, so nothing was sent.", receipt: &receipt, mark_outside: &mark };
        let log = self.log.clone();
        send(&gates, limit, move || {
            note(&log, "request");
            request()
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
    assert_eq!(stand.seen(), ["may_go", "setting", "receipt", "outside", "request", "may_go"]);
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
    assert_eq!(stand.seen().last(), Some(&"request"), "the answer is not looked at again and nothing is remembered");
}

#[test]
fn the_request_has_at_most_forty_five_seconds_and_a_card_and_that_fit_in_what_yos_waits() {
    assert!(REQUEST_MOST <= Duration::from_secs(45));
}

#[test]
fn work_that_finishes_in_its_time_is_its_answer() {
    assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
    assert_eq!(within(Duration::from_millis(10), || std::thread::sleep(Duration::from_millis(300))), None);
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
