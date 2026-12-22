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
    fn model_call(&self, _: &str, user: Option<&str>, cancel: Arc<dyn Fn() + Send + Sync>) -> Result<Option<ModelCall>, Refusal> {
        Ok(Some((user.unwrap().into(), Box::new(move || drop(cancel)))))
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
    r.g.cancel_agent("q");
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
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(delta("1").as_bytes()).unwrap();
    let (_, press) = wait_for(|| r.desk.lines.lock().unwrap().first().cloned());
    press.press();
    all(&mut first);
    // The pick changed meanwhile.
    let (mut second, _) = ask(&r, "q", "home/other");
    let text = all(&mut second);
    assert!(text.contains("request_ended"), "{text}");
    nothing_arrives(&r);
}

#[test]
fn a_cut_after_a_tool_call_began_is_left_alone_and_offers_nothing() {
    let r = rig();
    let (mut first, _) = ask(&r, "q", "home/qwen3:8b");
    let mut up = upstream(&r.provider);
    up.write_all(HEAD).unwrap();
    up.write_all(b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"x\"}}]}}]}\n\n").unwrap();
    drop(up);
    let text = all(&mut first);
    assert!(!text.contains("cut off"), "{text}");
    let (_second, _) = ask(&r, "q", "home/qwen3:8b");
    let _ = upstream(&r.provider);
    assert_eq!(r.desk.asked.load(Ordering::SeqCst), 0, "no question after a tool call");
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
