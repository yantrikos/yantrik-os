//! An answer cut after its first chunk, by a reset or a timed-out read (#1888). The half answer has
//! reached the harness; the harness asks again; nothing is sent until the person presses; one press is
//! one send, to the same model; the new answer replaces the half one and never joins it. Both halves
//! must pass: a recovery that ends right, and a cut that still ends honestly.
use super::recovery::{start, Held};
use super::super::{RECEIPT, TASK};
use super::*;
use crate::control_agents::retry;
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::Instant;
use yantrik_harness::host::RetryControl;

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// The press is answered whole.
    Recover,
    /// The press is cut again: it ends honestly, with no third send.
    Permanent,
    /// Stop while the question is open: nothing is sent.
    Stop,
}

/// One request over a real socket, answered on a thread of its own.
fn exchange(g: &Arc<Gateway>, token: &str, body: String) -> JoinHandle<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    let (server, _) = listener.accept().unwrap();
    let gateway = g.clone();
    std::thread::spawn(move || gateway.handle(server));
    let token = token.to_string();
    std::thread::spawn(move || {
        write!(peer, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nX-Stainless-Read-Timeout: 120\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut raw = String::new();
        let _ = peer.read_to_string(&mut raw);
        raw
    })
}

fn cut(fault: Fault, name: &'static str, end: End) -> Check {
    let mut s = Script::new();
    let w = start(&mut s, name);
    let id = w.job.turn_id;
    let p = Arc::new(Provider {
        held: Some(Held::new(s.host.clone(), name, end == End::Recover)),
        fault,
        choices: Mutex::default(),
        calls: Mutex::default(),
    });
    p.pick(FIRST);
    let (g, token) = p.gateway();
    let g = Arc::new(g);
    let mut messages = json!([
        {"role":"system","content":"Keep the goal."},
        {"role":"user","content":TASK}
    ]);
    if name == "pi" {
        messages[1]["content"] = json!([{"type":"text","text":TASK}]);
    }
    let body = json!({"model":PICKED,"stream":true,"messages":messages}).to_string();

    // The first send: one chunk, then the cut.
    let first = exchange(&g, &token, body.clone()).join().unwrap();
    if !first.contains("Ready") || !first.contains("answer_cut") || first.contains("[DONE]") {
        return Err(format!("the cut did not end with one honest error: {first}"));
    }
    s.chunk(id, "Ready");
    assert_eq!(p.calls.lock().unwrap().len(), 1);

    // The harness asks again. Nothing goes to the provider until the person presses.
    let second = exchange(&g, &token, body);
    let limit = Instant::now() + Duration::from_secs(5);
    let key = loop {
        let (lines, keys) = s.host.waiting_snapshot();
        if let Some(key) = keys.get(&w.agent) {
            assert_eq!(lines[&w.agent], "The answer was cut off.");
            break key.clone();
        }
        if second.is_finished() || Instant::now() >= limit {
            return Err(format!("no question for {name} after a cut"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(p.calls.lock().unwrap().len(), 1, "sent before anyone pressed");
    assert!(s.host.press_retry(&key, RetryControl::Card).is_err(), "a pointer only");
    if end == End::Stop {
        assert!(s.host.stop_turn(&w.agent, id));
        let raw = second.join().unwrap();
        assert!(!raw.starts_with("HTTP/1.1 200"), "{raw}");
        assert_eq!(p.calls.lock().unwrap().len(), 1, "nothing after Stop");
        return Ok(());
    }
    retry::press(&s.host, &key, RetryControl::Agents)?;
    assert!(retry::press(&s.host, &key, RetryControl::Lens).is_err(), "one press");
    let raw = second.join().unwrap();
    let calls = p.calls.lock().unwrap();
    assert_eq!(calls.len(), 2, "one press is one new send");
    assert_eq!(calls[0], calls[1], "the same request to the same model");
    drop(calls);
    assert_eq!(s.runs().attempts(id).unwrap().len(), 1);
    if end == End::Permanent {
        assert!(raw.contains("answer_cut") && !raw.contains("[DONE]"), "{raw}");
        assert!(s.marks.is_empty());
        s.send(protocol::FAIL, json!({"turn_id":id,"error":"The answer was cut off."}));
        s.observe_polls(&w)?;
        assert!(s.state(id).is_final() && s.marks.is_empty());
        return Ok(());
    }
    assert!(raw.starts_with("HTTP/1.1 200") && raw.contains("data: [DONE]"), "{raw}");
    // The host replaced the half answer when the new one began; the new one is the whole answer.
    s.chunk(id, "Ready");
    s.finish(id);
    assert_eq!(s.runs().reply_text(id).unwrap(), format!("Ready{RECEIPT}"));
    let restarts = s.runs().events(id, 0, 500).unwrap().events.iter().filter(|e| e.kind == "reply_restarted").count();
    assert_eq!(restarts, 1, "one mark, never a join");
    s.observe(&w)
}

pub(in crate::control_agents::break_battery) fn pair(fault: Fault) -> Check {
    assert!(matches!(fault, Stall | Reset));
    // The original, unowned fixture is untouched and still fails as it did: no one-press recovery.
    assert!(via_gateway(fault).is_err(), "the unowned fixture must not start passing by itself");
    for name in ["pi", "hermes"] {
        cut(fault, name, End::Permanent)?;
        cut(fault, name, End::Recover)?;
        cut(fault, name, End::Stop)?;
    }
    Ok(())
}

#[test]
fn a_cut_answer_asks_before_it_sends_and_ends_right() -> Check {
    for fault in [Stall, Reset] {
        pair(fault)?;
    }
    Ok(())
}
