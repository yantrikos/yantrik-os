//! An answer cut after its first chunk, by a reset or a timed-out read (#1888). The half answer has
//! reached the harness and stays. The turn ends there: every later main request of it is refused at
//! once (Pi's own retry, Hermes's continuation with the partial text and a nudge), and the host offers
//! a new attempt from the person's message. One press is one new attempt; its answer replaces the half
//! one by `reply_restarted` and is never joined to it. Both halves must pass: a recovery that ends
//! right, and a cut that still ends honestly.
use super::recovery::{start, Held};
use super::super::{uid, RECEIPT, TASK};
use super::*;
use crate::control_agents::retry;
use std::net::{TcpListener, TcpStream};
use std::time::Instant;
use yantrik_gateway::quiet::CUT_EVENT;
use yantrik_harness::{host::RetryControl, protocol::Assignment};

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// The new attempt is answered whole.
    Recover,
    /// The new attempt is cut again: it ends honestly, with no third attempt.
    Permanent,
    /// Stop while the offer is open: nothing more is sent.
    Stop,
}

/// One request over a real socket, answered on a thread of its own.
fn exchange(g: &Arc<Gateway>, token: &str, body: String) -> std::thread::JoinHandle<String> {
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
    if name == "pi" {
        assert_eq!(s.send(protocol::EVENT, json!({"turn_id":id,"event":{"kind":"guard_ready"}}))["recorded"], "guard_ready");
    }
    // The first chunk reaches the harness and is shown; then the provider cuts.
    s.chunk(id, "Ready");
    let first = exchange(&g, &token, body.clone()).join().unwrap();
    if !first.contains("Ready") || !first.contains("answer_cut") || first.contains("[DONE]") {
        return Err(format!("the cut did not end with one honest error: {first}"));
    }
    assert!(first.ends_with(CUT_EVENT));
    assert_eq!(p.calls.lock().unwrap().len(), 1);

    // The harness's own second ask (Pi's retry, Hermes's continuation) is refused at once, plainly.
    let again = exchange(&g, &token, body.clone()).join().unwrap();
    assert!(again.starts_with("HTTP/1.1 400") && again.contains("request_ended"), "{again}");
    assert_eq!(p.calls.lock().unwrap().len(), 1, "nothing was sent again by itself");

    // The host offers a new attempt from the person's message.
    let limit = Instant::now() + Duration::from_secs(5);
    let key = loop {
        let (lines, keys) = s.host.waiting_snapshot();
        if let Some(key) = keys.get(&w.agent) {
            assert_eq!(lines[&w.agent], "The answer was cut off.");
            break key.clone();
        }
        if Instant::now() >= limit {
            return Err(format!("no way forward for {name} after a cut"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // This is the offer a harness that died before an action gets: the Lens, Agents and a spent card.
    if end == End::Stop {
        assert!(s.host.stop_turn(&w.agent, id));
        assert!(retry::press(&s.host, &key, RetryControl::Agents).is_err());
        assert_eq!(p.calls.lock().unwrap().len(), 1, "nothing after Stop");
        return Ok(());
    }
    retry::press(&s.host, &key, RetryControl::Agents)?;
    assert!(retry::press(&s.host, &key, RetryControl::Lens).is_err(), "one press");

    // The harness takes the new attempt. A live adapter outlasted its lease: it reconnects first, as
    // the host's empty poll tells it to.
    assert!(s.host.handle_from(protocol::POLL, &json!({"session":s.session}), Some(std::process::id()), uid()).is_err());
    s.lease = None;
    let attached = s
        .host
        .handle_from(
            protocol::ATTACH,
            &json!({"id":name,"name":"Script","conversations":true,"turn_leases":1}),
            Some(std::process::id()),
            uid(),
        )
        .unwrap();
    s.session = attached["session"].as_str().unwrap().into();
    let mut offer = s.send(protocol::POLL, json!({}))["offer"].clone();
    offer["proof"] = "b".repeat(64).into();
    let grant = s.send(protocol::POLL, json!({"claim":offer}));
    assert_eq!(grant["generation"], 2);
    let job: Assignment = serde_json::from_value(grant).unwrap();
    assert_eq!((job.turn_id, job.text.as_str()), (id, TASK));
    s.lease = Some(json!({"session":s.session,"proof":offer["proof"],"agent_token":job.agent_token,"generation":2}));
    if name == "pi" {
        assert_eq!(s.send(protocol::EVENT, json!({"turn_id":id,"event":{"kind":"guard_ready"}}))["recorded"], "guard_ready");
    }
    let second = exchange(&g, &token, body).join().unwrap();
    {
        // One lock: two in one statement would wait for each other for ever.
        let calls = p.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "one new attempt, one send");
        assert_eq!(calls[0], calls[1], "the same request to the same model");
    }
    assert_eq!(s.runs().attempts(id).unwrap().len(), 2);
    if end == End::Permanent {
        assert!(second.contains("answer_cut") && !second.contains("[DONE]"), "{second}");
        assert!(s.marks.is_empty());
        assert!(s.host.retry_offers().is_empty(), "one new attempt, no third");
        s.observe_polls(&w).ok();
        assert!(s.state(id).is_final() && s.marks.is_empty());
        return Ok(());
    }
    assert!(second.starts_with("HTTP/1.1 200") && second.contains("data: [DONE]"), "{second}");
    s.chunk(id, "Ready");
    s.finish(id);
    assert_eq!(s.runs().reply_text(id).unwrap(), format!("Ready{RECEIPT}"));
    let events = s.runs().events(id, 0, 500).unwrap().events;
    assert_eq!(events.iter().filter(|e| e.kind == "reply_restarted").count(), 1, "one mark, never a join");
    assert!(!s.runs().model_interrupted(id, &[]).unwrap(), "a replaced half answer is no seam");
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
fn a_cut_answer_ends_there_and_one_press_asks_again_and_ends_right() -> Check {
    for fault in [Stall, Reset] {
        pair(fault)?;
    }
    Ok(())
}
