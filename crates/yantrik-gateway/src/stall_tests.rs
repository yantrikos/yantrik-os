//! A cut or quiet answer through the real gateway, over real sockets: one press is one send.
use crate::interrupt_tests::{closed, pair, upstream};
use crate::quiet::{Patience, Pressed, QuietCall, CUT_EVENT};
use crate::server::{ModelCall, ProviderOffer};
use crate::tests::{gateway, Fake};
use crate::{Accounts, Gateway, ModelInfo, Refusal, Sharing, Target};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

struct Desk {
    /// Calls told to the host as settled: whole, refused, or cut with nothing shown.
    settled: Arc<AtomicUsize>,
    base: String,
    /// What the person answers the "cut off" question with; `None` blocks until the test says.
    answer: Mutex<mpsc::Receiver<Option<bool>>>,
    asked: AtomicUsize,
    lines: Mutex<Vec<(bool, Arc<Pressed>)>>,
    cleared: Arc<AtomicUsize>,
    private: AtomicBool,
    attempt: AtomicUsize,
    cuts: Mutex<Vec<bool>>,
    retired: AtomicBool,
    pick: Mutex<String>,
    window: Mutex<Option<u64>>,
    learned: AtomicUsize,
    /// The host attributes calls to a second chat's turn (2, 1) instead.
    other: AtomicBool,
    /// Whether a cut call is the turn's own (a helper's is not).
    own: AtomicBool,
    results: AtomicUsize,
    /// The harness's runs in flight, as `(harness, run)`: what a label is believed against.
    flying: Mutex<Vec<(String, u64)>>,
    /// Whether the host reads labels. What run each call was asked as.
    labels: AtomicBool,
    seen: Mutex<Vec<Option<u64>>>,
    own_calls: Mutex<Vec<std::sync::Weak<dyn Fn() + Send + Sync>>>,
}

struct Guard(Arc<AtomicUsize>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Accounts for Desk {
    fn models(&self) -> Vec<ModelInfo> { Vec::new() }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let mut t = Fake { private_mode: false, cloud: Sharing::Share, lane: None }.target(account, model)?;
        t.base_url = self.base.clone();
        Ok(t)
    }
    fn private_mode(&self) -> bool { self.private.load(Ordering::SeqCst) }
    fn asks_after_a_cut(&self) -> bool { true }
    fn model_call(&self, _: &str, _: Option<&str>, cancel: Arc<dyn Fn() + Send + Sync>) -> Result<Option<ModelCall>, Refusal> {
        // After a cut the host has ended the flight: the harness's later requests are unattributed.
        if self.retired.load(Ordering::SeqCst) {
            return Ok(None);
        }
        // The agent has a name of its own, never the person's text.
        let settled = self.settled.clone();
        Ok(Some(("pi:main".into(), Box::new(move || {
            settled.fetch_add(1, Ordering::SeqCst);
            drop(cancel);
        }))))
    }
    fn picked_model(&self, _: &str) -> Result<String, Refusal> { Ok(self.pick.lock().unwrap().clone()) }
    fn learn_context(&self, _: &str, _: &str, _: u64) {
        self.learned.fetch_add(1, Ordering::SeqCst);
    }
    fn room(&self, _: &str, _: &str) -> crate::fit::Room {
        crate::fit::Room { context: *self.window.lock().unwrap(), ..Default::default() }
    }
    fn turn_of(&self, _: Option<&Arc<dyn Fn() + Send + Sync>>) -> Option<(u64, u32)> {
        if self.other.load(Ordering::SeqCst) {
            return Some((2, 1));
        }
        Some((1, self.attempt.load(Ordering::SeqCst) as u32))
    }
    fn provider_retry(&self, offer: ProviderOffer<'_>) -> Option<bool> {
        assert_eq!(offer.line, "The answer was cut off.");
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.answer.lock().unwrap().recv_timeout(Duration::from_secs(3)).ok().flatten()
    }
    fn model_call_labelled(&self, h: &str, user: Option<&str>, run: Option<u64>, cancel: Arc<dyn Fn() + Send + Sync>) -> Result<Option<ModelCall>, Refusal> {
        if !self.labels.load(Ordering::SeqCst) {
            return self.model_call(h, user, cancel);
        }
        self.seen.lock().unwrap().push(run);
        if self.retired.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if run.is_some() {
            self.own_calls.lock().unwrap().push(Arc::downgrade(&cancel));
        }
        let settled = self.settled.clone();
        Ok(Some(("hermes:main".into(), Box::new(move || {
            settled.fetch_add(1, Ordering::SeqCst);
            drop(cancel);
        }))))
    }
    fn goal_words(&self, _: &Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn Fn(&str) -> bool + Send>> {
        self.labels.load(Ordering::SeqCst).then(|| Box::new(|t: &str| t.contains("count to 400")) as Box<dyn Fn(&str) -> bool + Send>)
    }
    fn run_in_flight(&self, harness: &str, run: u64) -> bool {
        self.flying.lock().unwrap().iter().any(|(h, r)| h == harness && *r == run)
    }
    fn answer_cut(&self, cancel: &Arc<dyn Fn() + Send + Sync>, pressed: bool) -> bool {
        let own = if self.labels.load(Ordering::SeqCst) {
            self.own_calls.lock().unwrap().iter().any(|c| c.upgrade().is_some_and(|c| Arc::ptr_eq(&c, cancel)))
        } else {
            self.own.load(Ordering::SeqCst)
        };
        if !own {
            return false;
        }
        self.cuts.lock().unwrap().push(pressed);
        self.retired.store(true, Ordering::SeqCst);
        true
    }
    fn note_tool_result(&self, _: &Arc<dyn Fn() + Send + Sync>) {
        self.results.fetch_add(1, Ordering::SeqCst);
    }
    fn quiet_line(&self, q: QuietCall) -> Option<Box<dyn Send>> {
        self.lines.lock().unwrap().push((q.can_retry, q.press));
        Some(Box::new(Guard(self.cleared.clone())))
    }
}

struct Rig {
    g: Arc<Gateway>,
    token: String,
    /// A token of Hermes, the harness that labels its requests.
    hermes: String,
    provider: TcpListener,
    desk: Arc<Desk>,
    say: mpsc::Sender<Option<bool>>,
}

fn rig() -> Rig {
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let (say, hear) = mpsc::channel();
    let desk = Arc::new(Desk {
        settled: Arc::default(),
        base: format!("http://{}", provider.local_addr().unwrap()),
        answer: Mutex::new(hear),
        asked: AtomicUsize::new(0),
        lines: Mutex::new(Vec::new()),
        cleared: Arc::new(AtomicUsize::new(0)),
        private: AtomicBool::new(false),
        attempt: AtomicUsize::new(1),
        cuts: Mutex::new(Vec::new()),
        retired: AtomicBool::new(false),
        pick: Mutex::new("home/qwen3:8b".into()),
        window: Mutex::new(None),
        learned: AtomicUsize::new(0),
        other: AtomicBool::new(false),
        own: AtomicBool::new(true),
        results: AtomicUsize::new(0),
        flying: Mutex::new(Vec::new()),
        labels: AtomicBool::new(false),
        seen: Mutex::new(Vec::new()),
        own_calls: Mutex::new(Vec::new()),
    });
    let (mut g, _, token, _) = gateway(false);
    let gw = Arc::get_mut(&mut g).unwrap();
    gw.accounts = desk.clone();
    gw.upstream = Arc::new(crate::upstream::Http::default());
    // Seconds are for people; the test lives in a few hundred milliseconds.
    g.holds.cuts.hurry(Patience { first: Duration::from_millis(200), between: Duration::from_millis(200) });
    let hermes = crate::tokens::mint().unwrap();
    g.tokens.register(&hermes, crate::Grant { harness: "hermes".into(), private_context: false }).unwrap();
    Rig { g, token, hermes, provider, desk, say }
}

fn ask(r: &Rig, text: &str, model: &str) -> (TcpStream, mpsc::Receiver<()>) {
    let (mut client, server) = pair();
    let (tx, done) = mpsc::channel();
    let g = r.g.clone();
    std::thread::spawn(move || {
        g.handle(server);
        let _ = tx.send(());
    });
    let body = serde_json::json!({"model":model,"messages":[{"role":"user","content":text}],"stream":true}).to_string();
    write!(client, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}", r.token, body.len()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    (client, done)
}

fn all(client: &mut TcpStream) -> String {
    let mut text = String::new();
    let mut buf = [0u8; 4096];
    loop {
        match client.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => text.push_str(&String::from_utf8_lossy(&buf[..n])),
        }
    }
    text
}

fn delta(s: &str) -> String {
    format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{"content":s}}]}))
}

const HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

fn nothing_arrives(r: &Rig) {
    std::thread::sleep(Duration::from_millis(300));
    assert!(r.provider.accept().is_err(), "the provider was sent a request nobody pressed for");
}

fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(v) = f() { return v; }
        assert!(started.elapsed() < Duration::from_secs(4), "never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finish_answer(s: &mut TcpStream, text: &str) {
    s.write_all(HEAD).unwrap();
    s.write_all(format!("{}data: [DONE]\n\n", delta(text)).as_bytes()).unwrap();
}

fn ask_body(r: &Rig, body: serde_json::Value) -> (TcpStream, mpsc::Receiver<()>) {
    let (mut client, server) = pair();
    let (tx, done) = mpsc::channel();
    let g = r.g.clone();
    std::thread::spawn(move || {
        g.handle(server);
        let _ = tx.send(());
    });
    let body = body.to_string();
    write!(client, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}", r.token, body.len()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    (client, done)
}

/// What the provider is sent: the model's messages as it reads them.
fn sent(provider: &TcpListener) -> (TcpStream, serde_json::Value) {
    let start = Instant::now();
    let mut s = loop {
        if let Ok((s, _)) = provider.accept() { break s; }
        assert!(start.elapsed() < Duration::from_secs(4), "provider never called");
        std::thread::sleep(Duration::from_millis(5));
    };
    s.set_nonblocking(false).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let request = crate::http::read_request(&mut s).unwrap();
    let body = serde_json::from_slice(&request.body).unwrap();
    (s, body)
}

fn goal() -> serde_json::Value {
    serde_json::json!({"role":"user","content":"count to 400"})
}

fn turn() -> serde_json::Value {
    serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[goal()]})
}

/// Hermes's own continuation of a cut answer: the partial text and a nudge, a different last message.
fn continuation() -> serde_json::Value {
    serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        goal(),
        {"role":"assistant","content":"1 2 3 4 5 6 7 8 9 10"},
        {"role":"user","content":"[System: The previous response was cut off by a network error. Continue.]"}]})
}

/// A call whose answer showed text and was cut. The harness got the error event, and the host was told.
fn cut_after_text(r: &Rig) {
    let (mut c1, _) = ask_body(r, turn());
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2 3 4 5 6 7 8 9 10").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c1).ends_with(CUT_EVENT));
}

#[test]
fn a_cut_after_text_ends_the_turn_and_every_later_main_request_of_it_ends_at_once() {
    let r = rig();
    cut_after_text(&r);
    assert_eq!(*r.desk.cuts.lock().unwrap(), [false], "the host is told once, before anything else");
    let log = r.g.log.recent().pop().unwrap();
    assert_eq!(log.outcome, "upstream_cut_off");
    assert!(log.prompt_tokens > 0, "what the cut call used is counted");
    // Hermes's own continuation, and Pi's own retry of the same body: neither is sent, neither asks.
    for body in [continuation(), turn()] {
        let (mut c, _) = ask_body(&r, body);
        let text = all(&mut c);
        assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
    }
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0, "no question here: the host offers the new attempt");
    // A helper of the same turn (a title, a compaction) has no goal in it and goes through untouched.
    let helper = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[{"role":"user","content":"Title this chat"}]});
    let (mut c, _) = ask_body(&r, helper);
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "A title");
    drop(up);
    assert!(all(&mut c).contains("A title"));
    // And the cut is still there for the harness: a main request is still ended.
    let (mut c, _) = ask_body(&r, continuation());
    assert!(all(&mut c).contains("request_ended"));
}

#[test]
fn a_new_attempt_of_the_turn_is_not_the_cut_one() {
    let r = rig();
    cut_after_text(&r);
    r.desk.attempt.store(2, Ordering::SeqCst);
    r.desk.retired.store(false, Ordering::SeqCst);
    let (mut c, _) = ask_body(&r, turn());
    let (mut up, body) = sent(&r.provider);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    finish_answer(&mut up, "1 2 3 4");
    drop(up);
    assert!(all(&mut c).contains("1 2 3 4"));
    // The mark went with the attempt: a later main request of it passes too.
    let (mut c, _) = ask_body(&r, turn());
    let _ = sent(&r.provider);
    drop(&mut c);
}

#[test]
fn thinking_alone_or_an_error_event_is_nothing_shown() {
    for first in [
        format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{"reasoning_content":"hmm"}}]})),
        "data: {\"error\":{\"message\":\"overloaded\"}}\n\n".to_string(),
    ] {
        let r = rig();
        let (mut c1, _) = ask_body(&r, turn());
        let (mut up, _) = sent(&r.provider);
        up.write_all(HEAD).unwrap();
        up.write_all(first.as_bytes()).unwrap();
        drop(up);
        assert!(all(&mut c1).ends_with(CUT_EVENT));
        assert!(r.desk.cuts.lock().unwrap().is_empty(), "the host is not told: nothing was shown");
        // The harness's own retry goes through once.
        let (mut c2, _) = ask_body(&r, turn());
        let (mut up, _) = sent(&r.provider);
        finish_answer(&mut up, "ok");
        drop(up);
        assert!(all(&mut c2).contains("ok"));
        assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn a_drop_before_anything_was_shown_goes_once_and_a_further_drop_is_asked_about_as_a_refused_call_is() {
    let r = rig();
    let drop_after_head = |r: &Rig| {
        let (mut c, _) = ask_body(r, turn());
        let (mut up, _) = sent(&r.provider);
        up.write_all(HEAD).unwrap();
        drop(up);
        all(&mut c)
    };
    assert!(drop_after_head(&r).ends_with(CUT_EVENT));
    assert!(drop_after_head(&r).ends_with(CUT_EVENT), "the harness's own retry, with no question");
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
    let (mut c3, _) = ask_body(&r, turn());
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1, "the second drop is asked about");
    r.say.send(Some(false)).unwrap();
    assert!(all(&mut c3).contains("request_ended"));
    assert_eq!(r.desk.settled.load(Ordering::SeqCst), 2, "the two drops are settled, the ask nobody pressed is not: the turn ends as interrupted");
    nothing_arrives(&r);
}

#[test]
fn a_call_cut_before_anything_was_shown_is_settled_and_one_cut_after_text_is_not() {
    for (before, settles) in [
        (String::new(), true),
        ("data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hm\"}}]}\n\n".to_string(), true),
        (delta("1"), false),
        ("data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\n".to_string(), false),
    ] {
        let r = rig();
        let (mut c, _) = ask_body(&r, turn());
        let (mut up, _) = sent(&r.provider);
        up.write_all(HEAD).unwrap();
        up.write_all(before.as_bytes()).unwrap();
        drop(up);
        all(&mut c);
        assert_eq!(r.desk.settled.load(Ordering::SeqCst), usize::from(settles), "{before:?}");
        if settles {
            // The harness's own second ask is answered whole: both calls are settled, no seam is left.
            let (mut c2, _) = ask_body(&r, turn());
            let (mut up, _) = sent(&r.provider);
            finish_answer(&mut up, "ok");
            drop(up);
            all(&mut c2);
            assert_eq!(r.desk.settled.load(Ordering::SeqCst), 2);
        }
    }
}

#[test]
fn a_call_a_press_started_that_drops_before_its_first_byte_is_asked_about_again() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    drop(up);
    all(&mut c1);
    let (mut c2, _) = ask_body(&r, turn()); // the harness's own retry
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    drop(up);
    all(&mut c2);
    let (mut c3, _) = ask_body(&r, turn());
    nothing_arrives(&r);
    r.say.send(Some(true)).unwrap(); // pressed: this call is sent once
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    drop(up); // and drops before any byte
    all(&mut c3);
    let (mut c4, _) = ask_body(&r, turn());
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 2, "never an unpressed send after a pressed one dropped");
    r.say.send(Some(false)).unwrap();
    assert!(all(&mut c4).contains("request_ended"));
}

#[test]
fn quiet_after_text_and_try_again_ends_the_call_and_hands_the_turn_to_the_host() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let mut up = sent(&r.provider).0;
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2").as_bytes()).unwrap();
    let (can_retry, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    assert!(can_retry);
    assert!(press.press());
    let text = all(&mut c1);
    assert!(text.contains("1 2") && text.ends_with(CUT_EVENT), "{text}");
    closed(&mut up);
    assert_eq!(*r.desk.cuts.lock().unwrap(), [true], "the host starts the new attempt at the person's press");
    assert_eq!(r.desk.cleared.load(Ordering::SeqCst), 1);
    assert_eq!(wait_for(|| r.g.log.recent().pop()).outcome, "quiet_ended");
    let (mut c2, _) = ask_body(&r, continuation());
    assert!(all(&mut c2).contains("request_ended"));
    nothing_arrives(&r);
}

#[test]
fn quiet_before_any_text_and_try_again_asks_this_call_again_once() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let mut up = sent(&r.provider).0;
    up.write_all(HEAD).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    let text = all(&mut c1);
    assert!(text.starts_with("HTTP/1.1 502") && text.contains("cut off"), "{text}");
    closed(&mut up);
    assert!(r.desk.cuts.lock().unwrap().is_empty());
    let (mut c2, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c2).contains("ok"));
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0, "the press was the answer");
}

#[test]
fn a_press_before_the_provider_has_answered_ends_the_wait_and_the_ask_that_follows_goes_once() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let up = sent(&r.provider).0; // accepted, never answered
    let (can_retry, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    assert!(can_retry);
    press.press();
    let text = all(&mut c1);
    assert!(text.starts_with("HTTP/1.1 502") && text.contains("cut off"), "{text}");
    drop(up);
    let (mut c2, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c2).contains("ok"));
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn stop_in_the_quiet_ends_it_and_hands_nothing_to_the_host() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let mut up = sent(&r.provider).0;
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    r.g.cancel_agent("pi:main");
    let text = all(&mut c1);
    assert!(!text.contains("cut off"), "{text}");
    closed(&mut up);
    assert!(r.desk.cuts.lock().unwrap().is_empty());
    assert_eq!(wait_for(|| r.g.log.recent().pop()).outcome, "quiet_ended");
    let (_c2, _) = ask_body(&r, turn());
    let _ = sent(&r.provider);
}

#[test]
fn private_after_a_cut_sends_nothing_and_forgets_it() {
    let r = rig();
    cut_after_text(&r);
    r.desk.private.store(true, Ordering::SeqCst);
    r.g.cancel_all();
    let (mut c, _) = ask_body(&r, turn());
    assert!(!all(&mut c).starts_with("HTTP/1.1 200"));
    nothing_arrives(&r);
}

#[test]
fn only_whole_events_reach_the_harness_when_a_cut_comes_mid_event() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2").as_bytes()).unwrap();
    up.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"3 4").unwrap();
    drop(up);
    let text = all(&mut c1);
    let body = text.split_once("\r\n\r\n").unwrap().1;
    for e in body.split("\n\n").filter(|e| !e.is_empty()) {
        let json = e.strip_prefix("data: ").unwrap_or_else(|| panic!("not an event: {e:?}"));
        serde_json::from_str::<serde_json::Value>(json).unwrap_or_else(|_| panic!("half an event: {e:?}"));
    }
    assert!(body.ends_with(CUT_EVENT) && !body.contains("3 4"));
}

#[test]
fn a_press_that_cannot_reach_the_provider_is_a_plain_end_not_a_status_the_harness_retries_on() {
    let r = rig();
    // A drop before anything was shown, twice: the second ask is held, and pressed.
    for _ in 0..2 {
        let (mut c, _) = ask_body(&r, turn());
        let (mut up, _) = sent(&r.provider);
        up.write_all(HEAD).unwrap();
        drop(up);
        all(&mut c);
    }
    let mut r = r;
    let (mut c3, _) = ask_body(&r, turn());
    nothing_arrives(&r);
    r.say.send(Some(true)).unwrap();
    // The provider is gone: nothing listens now.
    r.provider = TcpListener::bind("127.0.0.1:0").unwrap();
    let text = all(&mut c3);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
}

#[test]
fn a_press_never_sends_to_another_model() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, serde_json::json!({"model":"picked","stream":true,"messages":[goal()]}));
    let mut up = sent(&r.provider).0;
    up.write_all(HEAD).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut c1);
    drop(up);
    *r.desk.pick.lock().unwrap() = "home/other".into();
    let (mut c2, _) = ask_body(&r, serde_json::json!({"model":"picked","stream":true,"messages":[goal()]}));
    let text = all(&mut c2);
    assert!(text.contains("request_ended"), "{text}");
    nothing_arrives(&r);
}

#[test]
fn a_pressed_send_refused_for_its_context_still_teaches_the_window_and_is_not_sent_again() {
    let r = rig();
    let (mut c1, _) = ask_body(&r, turn());
    let mut up = sent(&r.provider).0;
    up.write_all(HEAD).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut c1);
    drop(up);
    let (mut c2, _) = ask_body(&r, turn());
    let mut up = sent(&r.provider).0;
    let said = r#"{"error":{"message":"request (32953 tokens) exceeds the available context size (32768 tokens), try increasing it.","type":"exceed_context_size_error","code":400}}"#;
    write!(up, "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len()).unwrap();
    drop(up);
    let text = all(&mut c2);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
    assert_eq!(r.desk.learned.load(Ordering::SeqCst), 1, "the window is learned");
    nothing_arrives(&r);
}

#[test]
fn a_summarised_call_cut_in_the_middle_is_logged_as_a_cut_and_marks_the_turn() {
    let r = rig();
    *r.desk.window.lock().unwrap() = Some(4_000);
    let mut messages = vec![
        serde_json::json!({"role":"system","content":"Instructions"}),
        serde_json::json!({"role":"user","content":"My fruit is kiwi."}),
        serde_json::json!({"role":"assistant","content":"Understood."}),
    ];
    for _ in 0..16 {
        messages.push(serde_json::json!({"role":"user","content":"Continue"}));
        messages.push(serde_json::json!({"role":"assistant","content":"a long result ".repeat(600)}));
    }
    messages.push(serde_json::json!({"role":"user","content":"What fruit?"}));
    let body = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":messages});
    let (mut c1, _) = ask_body(&r, body.clone());
    let (mut up, first) = sent(&r.provider);
    assert!(first["messages"].as_array().unwrap().len() < messages.len(), "summarised before the first send");
    up.write_all(HEAD).unwrap();
    up.write_all(delta("kiwi, it").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c1).ends_with(CUT_EVENT));
    assert_eq!(r.g.log.recent().pop().unwrap().outcome, "upstream_cut_off", "the cut wins over history_summarised");
    assert_eq!(*r.desk.cuts.lock().unwrap(), [false]);
    let (mut c2, _) = ask_body(&r, body);
    assert!(all(&mut c2).contains("request_ended"));
    nothing_arrives(&r);
}

/// Another chat is open while the first is cut. Its continuation is the cut turn's, never the other
/// chat's, and nothing the other chat says takes the mark away.
#[test]
fn with_a_second_chat_open_the_cut_turns_continuation_is_still_not_sent_and_the_mark_stays() {
    let r = rig();
    cut_after_text(&r);
    // The host attributes calls to the other chat now: Hermes's continuation is still ended at once,
    // before any turn is asked.
    r.desk.other.store(true, Ordering::SeqCst);
    r.desk.retired.store(false, Ordering::SeqCst);
    let (mut c, _) = ask_body(&r, continuation());
    let text = all(&mut c);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
    nothing_arrives(&r);
    // The other chat asking with the same words as its own message is a request of its own: it goes,
    // and it does not take the cut turn's mark with it.
    let (mut c, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "Other chat");
    drop(up);
    assert!(all(&mut c).contains("Other chat"));
    r.desk.other.store(false, Ordering::SeqCst);
    r.desk.retired.store(true, Ordering::SeqCst);
    let (mut c, _) = ask_body(&r, turn());
    assert!(all(&mut c).contains("request_ended"), "the other chat's request deleted the mark");
    nothing_arrives(&r);
}

/// A helper (a title, a compaction) is cut after text: the host says it is not the turn's own call,
/// so nothing is marked, and the turn's own request is not ended.
#[test]
fn a_helper_cut_after_text_ends_nothing_and_marks_nothing() {
    let r = rig();
    r.desk.own.store(false, Ordering::SeqCst);
    let (mut c1, _) = ask_body(&r, serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[goal(),
        {"role":"assistant","content":"1 2"},{"role":"user","content":"Title this chat"}]}));
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("A tit").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c1).ends_with(CUT_EVENT));
    assert!(r.desk.cuts.lock().unwrap().is_empty(), "the turn was ended by a helper's cut");
    // The turn's own request, and a Hermes continuation of it, are not ended.
    let (mut c, _) = ask_body(&r, turn());
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "1 2 3");
    drop(up);
    assert!(all(&mut c).contains("1 2 3"));
}

/// A main request that carries a tool's result after the person's message tells the host the run
/// acted; one that does not, does not.
#[test]
fn a_request_carrying_a_tool_result_tells_the_host_the_run_acted() {
    let r = rig();
    let with_result = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[goal(),
        {"role":"assistant","content":null,"tool_calls":[{"id":"1","type":"function","function":{"name":"x","arguments":"{}"}}]},
        {"role":"tool","tool_call_id":"1","content":"done"}]});
    let before_the_message = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"tool","tool_call_id":"0","content":"old"}, goal()]});
    for (body, expected) in [(turn(), 0), (before_the_message, 0), (with_result, 1)] {
        let (mut c, _) = ask_body(&r, body);
        let (mut up, _) = sent(&r.provider);
        finish_answer(&mut up, "ok");
        drop(up);
        assert!(all(&mut c).contains("ok"));
        assert_eq!(r.desk.results.swap(0, Ordering::SeqCst), expected);
    }
}

// ── Hermes says which run a request belongs to (X-Yantrik-Run) ─────────────────────────────────────

/// A request with a label header (any text), over the socket.
fn ask_labelled(r: &Rig, body: serde_json::Value, label: Option<&str>) -> TcpStream {
    ask_labelled_by(r, &r.hermes, body, label)
}

fn ask_labelled_by(r: &Rig, token: &str, body: serde_json::Value, label: Option<&str>) -> TcpStream {
    let (mut client, server) = pair();
    let g = r.g.clone();
    std::thread::spawn(move || g.handle(server));
    let body = body.to_string();
    let label = label.map(|l| format!("X-Yantrik-Run: {l}\r\n")).unwrap_or_default();
    write!(client, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n{label}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    client
}

/// What Hermes sends: the person's words with recalled memory after them.
fn with_memory() -> serde_json::Value {
    serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"system","content":"s"},
        {"role":"user","content":"count to 400\n\n[Recalled from memory: the person likes round numbers.]"}]})
}

fn hermes_continuation() -> serde_json::Value {
    serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"user","content":"count to 400\n\n[Recalled from memory: the person likes round numbers.]"},
        {"role":"assistant","content":"1 2 3 4 5"},
        {"role":"user","content":"[System: The previous response was cut off by a network error. Continue.]"}]})
}

fn labelled_rig(runs: &[u64]) -> Rig {
    let r = rig();
    r.desk.labels.store(true, Ordering::SeqCst);
    r.desk.flying.lock().unwrap().extend(runs.iter().map(|&run| ("hermes".to_string(), run)));
    r
}

fn cut_labelled(r: &Rig, body: serde_json::Value, label: &str) {
    let mut c = ask_labelled(r, body, Some(label));
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2 3 4 5").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c).ends_with(CUT_EVENT));
}

#[test]
fn a_labelled_cut_with_memory_after_the_words_ends_the_turn_and_its_continuation_is_refused() {
    let r = labelled_rig(&[7, 8]);
    cut_labelled(&r, with_memory(), "7");
    assert_eq!(*r.desk.cuts.lock().unwrap(), [false], "the turn was ended by the cut of its own labelled request");
    assert_eq!(r.desk.seen.lock().unwrap()[0], Some(7));
    // The continuation, whoever the host would say it is, is the cut run's: refused by its label.
    r.desk.flying.lock().unwrap().retain(|(_, run)| *run != 7);
    let mut c = ask_labelled(&r, hermes_continuation(), Some("7"));
    let text = all(&mut c);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
    nothing_arrives(&r);
    // Another chat's run with the very same words is its own and goes through; the mark stays.
    r.desk.retired.store(false, Ordering::SeqCst);
    let mut c = ask_labelled(&r, with_memory(), Some("8"));
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "Other chat");
    drop(up);
    assert!(all(&mut c).contains("Other chat"));
    r.desk.retired.store(true, Ordering::SeqCst);
    let mut c = ask_labelled(&r, with_memory(), Some("7"));
    assert!(all(&mut c).contains("request_ended"), "another run's request deleted the mark");
    // A request with no label, from a Hermes that labels, is a helper's, whatever it says.
    r.desk.retired.store(false, Ordering::SeqCst);
    let mut c = ask_labelled(&r, with_memory(), None);
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "helper");
    drop(up);
    assert!(all(&mut c).contains("helper"));
    assert_eq!(r.desk.seen.lock().unwrap().last().copied(), Some(None));
}

#[test]
fn a_helper_without_a_label_cut_after_text_ends_nothing_for_a_hermes_that_labels() {
    let r = labelled_rig(&[7]);
    // The run has sent a labelled request.
    let mut c = ask_labelled(&r, with_memory(), Some("7"));
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "1 2 3");
    drop(up);
    assert!(all(&mut c).contains("1 2 3"));
    // A sub-agent or a title: no label, the chat's words in it.
    let mut c = ask_labelled(&r, hermes_continuation_like_helper(), None);
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("A tit").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c).ends_with(CUT_EVENT));
    assert!(r.desk.cuts.lock().unwrap().is_empty(), "a helper's cut ended the person's turn");
    // The turn's own request is not refused for it.
    let mut c = ask_labelled(&r, with_memory(), Some("7"));
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "still going");
    drop(up);
    assert!(all(&mut c).contains("still going"));
}

fn hermes_continuation_like_helper() -> serde_json::Value {
    serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"user","content":"count to 400\n\n[Recalled from memory: x]"},
        {"role":"assistant","content":"1 2 3"},
        {"role":"user","content":"Title this chat"}]})
}

#[test]
fn a_label_that_is_not_the_harnesss_own_is_as_if_it_were_not_there() {
    let r = labelled_rig(&[7]);
    r.desk.flying.lock().unwrap().push(("pi".into(), 9)); // another harness's run
    let labels = ["9", "12", "abc", "-1", "+7", "7x", "99999999999999999999999999", "", "7 7", "7.", ".1", "7.1.1", "7.1234567890", "7.-1", "7,1"];
    for label in labels {
        let mut c = ask_labelled(&r, turn(), Some(label));
        let (mut up, _) = sent(&r.provider);
        finish_answer(&mut up, "ok");
        drop(up);
        assert!(all(&mut c).contains("ok"), "{label:?}");
    }
    assert!(r.desk.seen.lock().unwrap().iter().all(|run| run.is_none()),
        "none of them was believed: {:?}", r.desk.seen.lock().unwrap());
    // And it is never sent on to the provider.
    let mut c = ask_labelled(&r, turn(), Some("7"));
    let mut up = loop {
        if let Ok((s, _)) = r.provider.accept() { break s; }
        std::thread::sleep(Duration::from_millis(5));
    };
    up.set_nonblocking(false).unwrap();
    up.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let request = crate::http::read_request(&mut up).unwrap();
    assert!(request.header("x-yantrik-run").is_none(), "the label went to the provider");
    finish_answer(&mut up, "ok");
    drop(up);
    let _ = all(&mut c);
    assert!(r.g.log.recent().iter().all(|l| !format!("{l:?}").contains("x-yantrik-run")));
}

#[test]
fn a_tool_result_is_found_after_the_goal_even_when_a_note_of_the_harness_comes_last() {
    let r = labelled_rig(&[7]);
    let nudged = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"user","content":"count to 400\n\n[Recalled from memory: x]"},
        {"role":"assistant","content":null,"tool_calls":[{"id":"1","type":"function","function":{"name":"x","arguments":"{}"}}]},
        {"role":"tool","tool_call_id":"1","content":"done"},
        {"role":"user","content":"[System: The previous response was cut off by a network error. Continue.]"}]});
    let mut c = ask_labelled(&r, nudged, Some("7"));
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c).contains("ok"));
    assert_eq!(r.desk.results.load(Ordering::SeqCst), 1, "the run acted before the nudge");
}

/// A request of Hermes whose label is given, and what came of it: `Some` when it reached the provider.
fn labelled_outcome(r: &Rig, label: &str) -> Option<String> {
    let mut c = ask_labelled(r, with_memory(), Some(label));
    let sent = wait_sent(&r.provider);
    match sent {
        Some(mut up) => {
            finish_answer(&mut up, "went through");
            drop(up);
            let text = all(&mut c);
            assert!(text.contains("went through"), "{text}");
            Some(text)
        }
        None => {
            let text = all(&mut c);
            assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{label}: {text}");
            None
        }
    }
}

/// The provider's connection if one comes, `None` when nothing does.
fn wait_sent(provider: &TcpListener) -> Option<TcpStream> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(600) {
        if let Ok((s, _)) = provider.accept() {
            s.set_nonblocking(false).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            let mut s = s;
            let _ = crate::http::read_request(&mut s);
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn a_late_7_1_is_refused_after_7_2_was_claimed_and_7_2_still_passes() {
    let r = labelled_rig(&[7]);
    cut_labelled(&r, with_memory(), "7.1");
    assert_eq!(*r.desk.cuts.lock().unwrap(), [false]);
    // The new attempt is claimed: the run is in flight again, the host's turn says (1, 2).
    r.desk.retired.store(false, Ordering::SeqCst);
    r.desk.attempt.store(2, Ordering::SeqCst);
    assert!(labelled_outcome(&r, "7.1").is_none(), "the old attempt's late request went through");
    assert!(labelled_outcome(&r, "7.1").is_none(), "and again");
    assert!(labelled_outcome(&r, "7").is_none(), "a label without an attempt is not newer");
    assert!(labelled_outcome(&r, "7.2").is_some(), "7.2 is the new attempt's");
}

#[test]
fn a_7_1_cut_after_its_lease_moved_to_generation_2_is_still_refused() {
    let r = labelled_rig(&[7]);
    // The lease went to a reconnected adapter: the host says generation 2 while the call is still 7.1.
    r.desk.attempt.store(2, Ordering::SeqCst);
    cut_labelled(&r, with_memory(), "7.1");
    r.desk.retired.store(false, Ordering::SeqCst);
    assert!(labelled_outcome(&r, "7.1").is_none(), "compared with the lease's generation, 7.1 looked new");
    assert!(labelled_outcome(&r, "7.2").is_some());
}

#[test]
fn a_label_from_pi_is_ignored() {
    let r = labelled_rig(&[7]);
    r.desk.flying.lock().unwrap().push(("pi".into(), 7));
    for label in ["7", "7.1"] {
        let mut c = ask_labelled_by(&r, &r.token, turn(), Some(label));
        let (mut up, _) = sent(&r.provider);
        finish_answer(&mut up, "ok");
        drop(up);
        assert!(all(&mut c).contains("ok"));
    }
    assert!(r.desk.seen.lock().unwrap().iter().all(|run| run.is_none()), "{:?}", r.desk.seen.lock().unwrap());
}

#[test]
fn a_user_message_after_a_tool_result_does_not_hide_it_for_a_labelled_request() {
    let r = labelled_rig(&[7]);
    let body = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        {"role":"user","content":"count to 400\n\n[Recalled from memory: x]"},
        {"role":"assistant","content":null,"tool_calls":[{"id":"1","type":"function","function":{"name":"x","arguments":"{}"}}]},
        {"role":"tool","tool_call_id":"1","content":"done"},
        {"role":"user","content":"[Note from the desk: the clock changed.]"}]});
    let mut c = ask_labelled(&r, body.clone(), Some("7"));
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c).contains("ok"));
    assert_eq!(r.desk.results.swap(0, Ordering::SeqCst), 1, "the note hid the tool result");
    // Without a label the last user message is the goal, as before.
    let mut c = ask_labelled(&r, body, None);
    let (mut up, _) = sent(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c).contains("ok"));
    assert_eq!(r.desk.results.load(Ordering::SeqCst), 0);
}
