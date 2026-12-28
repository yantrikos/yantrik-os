//! Exercise real TCP shutdown without a provider account.
use crate::server::ModelCall;
use crate::tests::{gateway, Fake};
use crate::{Accounts, Gateway, ModelInfo, Refusal, Sharing, Target};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::Duration;

struct Local(String);

impl Accounts for Local {
    fn models(&self) -> Vec<ModelInfo> { Vec::new() }

    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let mut t = Fake { private_mode: false, cloud: Sharing::Share, lane: None }.target(account, model)?;
        t.base_url = self.0.clone();
        Ok(t)
    }

    fn private_mode(&self) -> bool { false }

    fn model_call(&self, _: &str, user: Option<&str>, cancel: Arc<dyn Fn() + Send + Sync>) -> Result<Option<ModelCall>, Refusal> {
        Ok(Some((user.unwrap().into(), Box::new(move || drop(cancel)))))
    }
}

pub(crate) fn pair() -> (TcpStream, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    (client, l.accept().unwrap().0)
}

pub(crate) fn start(g: Arc<Gateway>, token: &str, agent: &str) -> (TcpStream, mpsc::Receiver<()>) {
    let (mut client, server) = pair();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        g.handle(server);
        let _ = tx.send(());
    });
    let body = serde_json::json!({"model":"home/qwen3:8b","messages":[{"role":"user","content":agent}],"stream":true}).to_string();
    write!(client, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    (client, rx)
}

fn setup() -> (Arc<Gateway>, String, TcpListener) {
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let (mut g, _, token, _) = gateway(false);
    let gw = Arc::get_mut(&mut g).unwrap();
    gw.accounts = Arc::new(Local(format!("http://{}", provider.local_addr().unwrap())));
    gw.upstream = Arc::new(crate::upstream::Http::default());
    (g, token, provider)
}

pub(crate) fn upstream(provider: &TcpListener) -> TcpStream {
    let start = std::time::Instant::now();
    let mut s = loop {
        if let Ok((s, _)) = provider.accept() { break s; }
        assert!(start.elapsed() < Duration::from_secs(4), "provider never called");
        std::thread::sleep(Duration::from_millis(5));
    };
    s.set_nonblocking(false).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let request = crate::http::read_request(&mut s).unwrap();
    assert_eq!(request.path, "/chat/completions");
    s
}

pub(crate) fn closed(s: &mut TcpStream) {
    match s.read(&mut [0]) {
        Ok(0) => (),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
        other => panic!("provider still connected: {other:?}"),
    }
}

#[test]
fn private_cuts_silent_and_streaming_providers_including_a_frozen_client() {
    let (g, token, provider) = setup();
    let (_silent, done) = start(g.clone(), &token, "a");
    let mut quiet = upstream(&provider);
    let (mut client, second) = start(g.clone(), &token, "b");
    let mut busy = upstream(&provider);
    busy.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {}\n\n").unwrap();
    client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    assert_ne!(client.read(&mut [0; 1024]).unwrap(), 0);
    busy.set_write_timeout(Some(Duration::from_millis(150))).unwrap();
    let block = [b'x'; 65536];
    let mut blocked = false;
    for _ in 0..1024 {
        if busy.write_all(&block).is_err() {
            blocked = true;
            break;
        }
    }
    assert!(blocked);
    let at = std::time::Instant::now();
    g.cancel_all();
    closed(&mut quiet);
    closed(&mut busy);
    done.recv_timeout(Duration::from_secs(1)).unwrap();
    second.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(at.elapsed() < Duration::from_secs(1));
}

#[test]
fn revocation_cuts_one_call_and_leaves_its_sibling_on_the_same_account() {
    let (g, token, provider) = setup();
    let (_a, done) = start(g.clone(), &token, "a");
    let mut first = upstream(&provider);
    let (_b, next) = start(g.clone(), &token, "b");
    let mut second = upstream(&provider);
    g.cancel_agent("a");
    closed(&mut first);
    done.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(next.try_recv().is_err());
    second.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap();
    next.recv_timeout(Duration::from_secs(1)).unwrap();
}

#[test]
fn private_wakes_a_retry_wait_and_prevents_a_late_send() {
    let (g, _, _) = setup();
    let (_client, server) = pair();
    let (tx, rx) = mpsc::channel();
    let gw = g.clone();
    let t = std::thread::spawn(move || {
        let _scope = gw.register_call(&server).unwrap();
        tx.send(()).unwrap();
        gw.upstream.wait(Duration::from_secs(10));
        assert!(crate::interrupt::cancelled());
        assert_eq!(gw.upstream.chat("http://127.0.0.1:1", None, b"{}").err().unwrap().code, "cancelled");
        tx.send(()).unwrap();
    });
    rx.recv().unwrap();
    g.cancel_all();
    rx.recv_timeout(Duration::from_secs(1)).unwrap();
    t.join().unwrap();
}

#[test]
fn clean_eof_after_a_partial_token_is_not_delivery() {
    let mut d = crate::interrupt::Delivery {
        out: &mut Vec::new(), done: false, stream: false, body: false, marker: false, failed: false, line: Vec::new(),
    };
    crate::http::write_head(&mut d, 200, "text/event-stream; charset=utf-8").unwrap();
    d.write_all(b"data: {\"content\":\"31\"}\n\ndata: [DO").unwrap();
    assert!(d.stream && !d.done);
    d.write_all(b"NE]\r\n\r\n").unwrap();
    assert!(d.done);
}

#[test]
fn private_also_releases_a_pending_quota_card() {
    let (g, _, _) = setup();
    let (_client, server) = pair();
    let gw = g.clone();
    let t = std::thread::spawn(move || {
        let _scope = gw.register_call(&server).unwrap();
        gw.holds.cards.ask(crate::cards::Card {
            id: 0, harness: "pi".into(), provider: "local".into(), from_local: true,
            resets_in: Duration::from_secs(60), why: Default::default(), named: true, options: Vec::new(), need: 1,
        })
    });
    let start = std::time::Instant::now();
    while g.holds.cards.pending().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::yield_now();
    }
    g.cancel_all();
    let at = std::time::Instant::now();
    while !t.is_finished() {
        assert!(at.elapsed() < Duration::from_secs(1));
        std::thread::yield_now();
    }
    assert_eq!(t.join().unwrap(), None);
    assert!(g.holds.cards.pending().is_empty());
}
