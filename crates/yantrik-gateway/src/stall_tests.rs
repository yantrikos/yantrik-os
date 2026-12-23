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
    base: String,
    /// What the person answers the "cut off" question with; `None` blocks until the test says.
    answer: Mutex<mpsc::Receiver<Option<bool>>>,
    asked: AtomicUsize,
    lines: Mutex<Vec<(bool, Arc<Pressed>)>>,
    cleared: Arc<AtomicUsize>,
    private: AtomicBool,
    run: std::sync::atomic::AtomicU64,
    pick: Mutex<String>,
    window: Mutex<Option<u64>>,
    learned: AtomicUsize,
    restarts: AtomicUsize,
    restart_ok: AtomicBool,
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
        // The agent has a name of its own, never the person's text.
        Ok(Some(("pi:main".into(), Box::new(move || drop(cancel)))))
    }
    fn picked_model(&self, _: &str) -> Result<String, Refusal> { Ok(self.pick.lock().unwrap().clone()) }
    fn learn_context(&self, _: &str, _: &str, _: u64) {
        self.learned.fetch_add(1, Ordering::SeqCst);
    }
    fn room(&self, _: &str, _: &str) -> crate::fit::Room {
        crate::fit::Room { context: *self.window.lock().unwrap(), ..Default::default() }
    }
    fn turn_of(&self, _: Option<&Arc<dyn Fn() + Send + Sync>>) -> Option<u64> {
        Some(self.run.load(Ordering::SeqCst))
    }
    fn cut_retry(&self, offer: ProviderOffer<'_>) -> Option<bool> {
        assert_eq!(offer.line, "The answer was cut off.");
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.answer.lock().unwrap().recv_timeout(Duration::from_secs(3)).ok().flatten()
    }
    fn answer_restarted(&self, _: &Arc<dyn Fn() + Send + Sync>) -> bool {
        self.restarts.fetch_add(1, Ordering::SeqCst);
        self.restart_ok.load(Ordering::SeqCst)
    }
    fn quiet_line(&self, q: QuietCall) -> Option<Box<dyn Send>> {
        self.lines.lock().unwrap().push((q.can_retry, q.press));
        Some(Box::new(Guard(self.cleared.clone())))
    }
}

struct Rig {
    g: Arc<Gateway>,
    token: String,
    provider: TcpListener,
    desk: Arc<Desk>,
    say: mpsc::Sender<Option<bool>>,
}

fn rig() -> Rig {
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let (say, hear) = mpsc::channel();
    let desk = Arc::new(Desk {
        base: format!("http://{}", provider.local_addr().unwrap()),
        answer: Mutex::new(hear),
        asked: AtomicUsize::new(0),
        lines: Mutex::new(Vec::new()),
        cleared: Arc::new(AtomicUsize::new(0)),
        private: AtomicBool::new(false),
        run: std::sync::atomic::AtomicU64::new(1),
        pick: Mutex::new("home/qwen3:8b".into()),
        window: Mutex::new(None),
        learned: AtomicUsize::new(0),
        restarts: AtomicUsize::new(0),
        restart_ok: AtomicBool::new(true),
    });
    let (mut g, _, token, _) = gateway(false);
    let gw = Arc::get_mut(&mut g).unwrap();
    gw.accounts = desk.clone();
    gw.upstream = Arc::new(crate::upstream::Http::default());
    // Seconds are for people; the test lives in a few hundred milliseconds.
    g.holds.cuts.hurry(Patience { first: Duration::from_millis(200), between: Duration::from_millis(200) });
    Rig { g, token, provider, desk, say }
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

#[test]
fn a_cut_answer_ends_with_one_error_and_the_second_ask_waits_for_a_press_then_sends_once() {
    let r = rig();
    let (mut first, done) = ask(&r, "count to 400", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2 3").as_bytes()).unwrap();
    drop(up); // closed without its end
    let text = all(&mut first);
    assert!(text.contains("1 2 3") && text.ends_with(CUT_EVENT), "{text}");
    done.recv_timeout(Duration::from_secs(2)).unwrap();
    let call = r.g.log.recent().pop().unwrap();
    assert_eq!(call.outcome, "upstream_cut_off");
    assert!(call.prompt_tokens > 0, "what the cut call used is counted");

    // Pi asks again by itself. Nothing is sent until the person presses.
    let (mut second, done) = ask(&r, "count to 400", "home/qwen3:8b");
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1);
    r.say.send(Some(true)).unwrap();
    let mut up = upstream(&r.provider);
    finish_answer(&mut up, "1 2 3 4");
    drop(up);
    assert!(all(&mut second).contains("1 2 3 4"));
    assert_eq!(r.desk.restarts.load(Ordering::SeqCst), 1, "the new answer replaces the half one, once");
    done.recv_timeout(Duration::from_secs(2)).unwrap();
    // Exactly one new send, and no third.
    assert!(r.provider.accept().is_err());
    // The cut is used up: a third ask is an ordinary call.
    let (_third, _) = ask(&r, "count to 400", "home/qwen3:8b");
    let _ = upstream(&r.provider);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn nobody_pressing_sends_nothing_and_ends_plainly() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    drop(up);
    all(&mut first);
    let (mut second, done) = ask(&r, "q", "home/qwen3:8b");
    r.say.send(Some(false)).unwrap();
    let text = all(&mut second);
    assert!(text.starts_with("HTTP/1.1 400"), "{text}");
    assert!(text.contains("request_ended"), "a plain, non-retryable end: {text}");
    done.recv_timeout(Duration::from_secs(2)).unwrap();
    nothing_arrives(&r);
}

#[test]
fn a_quiet_call_is_told_to_the_desk_and_try_again_ends_it_and_pays_for_one_send() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2").as_bytes()).unwrap();
    // The provider says nothing more. The desk is told after the threshold.
    let (can_retry, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    assert!(can_retry);
    assert!(press.press());
    let text = all(&mut first);
    assert!(text.contains("1 2") && text.ends_with(CUT_EVENT), "{text}");
    closed(&mut up);
    assert_eq!(r.desk.cleared.load(Ordering::SeqCst), 1);
    let call = r.g.log.recent().pop().unwrap();
    assert_eq!(call.outcome, "quiet_ended");

    // The press was the person's answer: the harness's ask goes straight through, once, without a second question.
    let (mut second, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    finish_answer(&mut up, "1 2 3");
    drop(up);
    assert!(all(&mut second).contains("1 2 3"));
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
    assert!(r.provider.accept().is_err());
}

#[test]
fn stop_in_the_quiet_ends_it_and_the_next_ask_is_an_ordinary_one() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    r.g.cancel_agent("pi:main");
    let text = all(&mut first);
    assert!(!text.contains("cut off"), "{text}");
    closed(&mut up);
    // Nothing was kept: a later ask for the same words is not held and not pre-pressed.
    let (_second, _) = ask(&r, "q", "home/qwen3:8b");
    let _ = upstream(&r.provider);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn private_after_a_press_sends_nothing() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut first);
    r.desk.private.store(true, Ordering::SeqCst);
    r.g.cancel_all();
    let (mut second, _) = ask(&r, "q", "home/qwen3:8b");
    let text = all(&mut second);
    assert!(!text.starts_with("HTTP/1.1 200"), "Private ended it: {text}");
    nothing_arrives(&r);
}

#[test]
fn a_press_never_sends_to_another_model() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "picked");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut first);
    // The pick changed meanwhile.
    *r.desk.pick.lock().unwrap() = "home/other".into();
    let (mut second, _) = ask(&r, "q", "picked");
    let text = all(&mut second);
    assert!(text.contains("request_ended"), "{text}");
    nothing_arrives(&r);
}

#[test]
fn a_cut_after_a_tool_call_began_is_asked_about_like_any_other() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"x\"}}]}}]}\n\n").unwrap();
    drop(up);
    assert!(all(&mut first).ends_with(CUT_EVENT));
    let (mut second, _) = ask(&r, "q", "home/qwen3:8b");
    r.say.send(Some(false)).unwrap();
    assert!(all(&mut second).contains("request_ended"));
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1, "held, not sent");
    nothing_arrives(&r);
}

#[test]
fn an_answer_that_cannot_replace_the_half_one_is_never_written_after_it() {
    let r = rig();
    r.desk.restart_ok.store(false, Ordering::SeqCst);
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2 3").as_bytes()).unwrap();
    drop(up);
    all(&mut first);
    let (mut second, _) = ask(&r, "q", "home/qwen3:8b");
    nothing_arrives(&r);
    r.say.send(Some(true)).unwrap();
    let mut up = upstream(&r.provider);
    finish_answer(&mut up, "31");
    drop(up);
    let text = all(&mut second);
    assert!(!text.contains("\"31\"") && text.ends_with(CUT_EVENT), "joined text must never reach the harness: {text}");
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

#[test]
fn hermes_continuing_a_cut_answer_by_itself_is_held_and_the_original_is_what_a_press_sends() {
    let r = rig();
    let goal = serde_json::json!({"role":"user","content":"count to 400"});
    let first = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[goal]});
    let (mut c1, _) = ask_body(&r, first);
    let (mut up, _) = sent(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30").as_bytes()).unwrap();
    drop(up);
    assert!(all(&mut c1).ends_with(CUT_EVENT));
    // Hermes's own continuation: the partial answer and a nudge, a different last message.
    let second = serde_json::json!({"model":"home/qwen3:8b","stream":true,"messages":[
        goal,
        {"role":"assistant","content":"1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30"},
        {"role":"user","content":"[System: The previous response was cut off by a network error. Continue.]"}]});
    let (mut c2, _) = ask_body(&r, second);
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1, "held for the person, not sent by itself");
    r.say.send(Some(true)).unwrap();
    let (mut up, body) = sent(&r.provider);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1, "the original, with no partial answer and no nudge: {body}");
    assert_eq!(body["messages"][0]["content"], "count to 400");
    finish_answer(&mut up, "1 2 3 4");
    drop(up);
    assert!(all(&mut c2).contains("1 2 3 4"));
}

#[test]
fn a_drop_before_anything_was_shown_is_the_harnesses_own_retry_once_and_the_second_is_asked_about() {
    let r = rig();
    let (mut c1, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    drop(up); // closed before a byte of answer
    assert!(all(&mut c1).ends_with(CUT_EVENT));
    // The harness's own retry goes through, without a question.
    let (mut c2, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
    up.write_all(HEAD).unwrap();
    drop(up); // and drops again, still before anything was shown
    all(&mut c2);
    let (mut c3, _) = ask(&r, "q", "home/qwen3:8b");
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1, "the second drop is asked about");
    r.say.send(Some(false)).unwrap();
    assert!(all(&mut c3).contains("request_ended"));
}

#[test]
fn another_turn_with_the_same_words_is_not_the_cut_ask() {
    let r = rig();
    let (mut c1, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    drop(up);
    all(&mut c1);
    r.desk.run.store(2, Ordering::SeqCst);
    let (_c2, _) = ask(&r, "q", "home/qwen3:8b");
    let _ = upstream(&r.provider);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_press_before_the_provider_has_answered_ends_the_wait_and_the_ask_that_follows_goes_once() {
    let r = rig();
    let (mut c1, _) = ask(&r, "q", "home/qwen3:8b");
    let up = upstream(&r.provider); // accepted, never answered
    let (can_retry, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    assert!(can_retry);
    press.press();
    let text = all(&mut c1);
    assert!(text.starts_with("HTTP/1.1 502") && text.contains("cut off"), "{text}");
    drop(up);
    let (mut c2, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    finish_answer(&mut up, "ok");
    drop(up);
    assert!(all(&mut c2).contains("ok"));
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0, "the press was the answer");
}

#[test]
fn a_press_that_cannot_reach_the_provider_is_a_plain_end_not_a_status_the_harness_retries_on() {
    let r = rig();
    let (mut c1, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut c1);
    // The provider is gone: nothing listens.
    let mut r = r;
    r.provider = TcpListener::bind("127.0.0.1:0").unwrap(); // the old address is closed now
    let (mut c2, _) = ask(&r, "q", "home/qwen3:8b");
    let text = all(&mut c2);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
}

#[test]
fn a_summarised_call_cut_in_the_middle_is_held_pressed_and_sent_once_shortened_again() {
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
    let logged = r.g.log.recent().pop().unwrap();
    assert_eq!(logged.outcome, "upstream_cut_off", "the cut wins over history_summarised in the log");
    let (mut c2, _) = ask_body(&r, body);
    nothing_arrives(&r);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 1);
    r.say.send(Some(true)).unwrap();
    let (mut up, second) = sent(&r.provider);
    // The turn's first request, then shortened by the same rules for the model it goes to.
    assert_eq!(second["messages"], first["messages"]);
    finish_answer(&mut up, "kiwi");
    drop(up);
    assert!(all(&mut c2).contains("kiwi"));
    assert!(r.provider.accept().is_err(), "sent once");
}

#[test]
fn a_pressed_send_refused_for_its_context_still_teaches_the_window_and_is_not_sent_again() {
    let r = rig();
    let (mut c1, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut c1);
    let (mut c2, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    let said = r#"{"error":{"message":"request (32953 tokens) exceeds the available context size (32768 tokens), try increasing it.","type":"exceed_context_size_error","code":400}}"#;
    write!(up, "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len()).unwrap();
    drop(up);
    let text = all(&mut c2);
    assert!(text.starts_with("HTTP/1.1 400") && text.contains("request_ended"), "{text}");
    assert_eq!(r.desk.learned.load(Ordering::SeqCst), 1, "the window is learned");
    nothing_arrives(&r);
}
