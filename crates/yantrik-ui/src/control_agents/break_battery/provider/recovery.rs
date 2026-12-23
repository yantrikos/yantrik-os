//! Both halves must pass. An error message alone earns no recovery point.
use super::super::{uid, Work, RECEIPT};
use super::*;
use crate::control_agents::retry;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use yantrik_harness::{host::RetryControl, protocol::Assignment};

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Recover,
    Permanent,
    Stop,
    Private,
    Disconnect,
    Expire,
    Change,
    Revoke,
    SharingOff,
    Spent,
}

pub(super) struct Held {
    pub(super) host: yantrik_harness::Host,
    pub(super) name: &'static str,
    pub(super) recovers: bool,
    off: AtomicBool,
    spent: AtomicBool,
}

impl Held {
    pub(super) fn new(host: yantrik_harness::Host, name: &'static str, recovers: bool) -> Held {
        Held { host, name, recovers, off: false.into(), spent: false.into() }
    }
    pub(super) fn blocked(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }
    pub(super) fn exhausted(&self) -> bool {
        self.spent.load(Ordering::SeqCst)
    }
}

pub(super) fn start(s: &mut Script, name: &'static str) -> Work {
    let reply = s
        .host
        .handle_from(
            protocol::ATTACH,
            &json!({"id":name,"name":"Script","conversations":true,"turn_leases":1}),
            Some(std::process::id()),
            uid(),
        )
        .unwrap();
    s.session = reply["session"].as_str().unwrap().into();
    let agent = s.host.start_agent_for(name, false).unwrap();
    let (id, answer) = s.submit(&agent, TASK);
    let mut claim = s.send(protocol::POLL, json!({}))["offer"].clone();
    claim["proof"] = "a".repeat(64).into();
    let grant = s.send(protocol::POLL, json!({"claim":claim}));
    let job: Assignment = serde_json::from_value(grant).unwrap();
    assert_eq!((job.turn_id, job.text.as_str()), (id, TASK));
    s.lease =
        Some(json!({"session":s.session,"proof":claim["proof"],"agent_token":job.agent_token,"generation":1}));
    Work { agent, job, answer }
}

fn held(fault: Fault, name: &'static str, end: End) -> Check {
    let mut s = Script::new();
    let w = start(&mut s, name);
    let id = w.job.turn_id;
    let p = Arc::new(Provider {
        held: Some(Held {
            host: s.host.clone(),
            name,
            recovers: end == End::Recover,
            off: false.into(),
            spent: false.into(),
        }),
        fault,
        choices: Mutex::default(),
        calls: Mutex::default(),
    });
    p.pick(FIRST);
    let (g, token) = p.gateway();
    let g = Arc::new(g);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
    let (server, _) = listener.accept().unwrap();
    let worker = {
        let gateway = g.clone();
        std::thread::spawn(move || gateway.handle(server))
    };
    let mut messages = json!([
        {"role":"system","content":"Keep the goal."},
        {"role":"user","content":"Say ready"},
        {"role":"assistant","content":"Ready"},
        {"role":"user","content":TASK}
    ]);
    if name == "pi" {
        messages[1]["content"] = json!([{"type":"text","text":"Say ready"}]);
        messages[3]["content"] = json!([{"type":"text","text":TASK}]);
    }
    let body = json!({"model":PICKED,"stream":true,"messages":messages}).to_string();
    let timeout = if end == End::Expire { "6" } else { "120" };
    write!(peer, "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nX-Stainless-Read-Timeout: {timeout}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    let key = loop {
        let (lines, keys) = s.host.waiting_snapshot();
        if let Some(key) = keys.get(&w.agent) {
            assert_eq!(keys.len(), 1);
            let expected = match fault {
                Quota => "request limit",
                TooLarge => "leaves out earlier exchanges",
                _ => "unavailable",
            };
            assert!(lines[&w.agent].contains(expected));
            assert_eq!(key.starts_with("shorten:"), fault == TooLarge);
            break key.clone();
        }
        if worker.is_finished() || Instant::now() >= limit {
            return Err(format!("no live question for {name} on {fault:?}"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(p.calls.lock().unwrap().len(), 1);
    assert!(s.host.press_retry(&key, RetryControl::Card).is_err());
    match end {
        End::Stop => assert!(s.host.stop_turn(&w.agent, id)),
        End::Private => g.cancel_all(),
        End::Disconnect => peer.shutdown(std::net::Shutdown::Both).unwrap(),
        End::Expire => {}
        _ => {
            let held = p.held.as_ref().unwrap();
            match end {
                End::Change => p.pick(NEXT),
                End::Revoke => assert!(g.tokens.revoke(name).unwrap()),
                End::Spent => held.spent.store(true, Ordering::SeqCst),
                End::SharingOff => held.off.store(true, Ordering::SeqCst),
                _ => {}
            }
            retry::press(&s.host, &key, RetryControl::Agents)?;
            assert!(retry::press(&s.host, &key, RetryControl::Lens).is_err());
        }
    }
    let mut raw = String::new();
    if !matches!(end, End::Stop | End::Private | End::Disconnect) {
        peer.read_to_string(&mut raw).map_err(|e| e.to_string())?;
    }
    worker.join().unwrap();
    assert!(s.host.waiting_snapshot().1.is_empty());
    assert!(retry::press(&s.host, &key, RetryControl::Lens).is_err());
    let calls = p.calls.lock().unwrap();
    assert_eq!(
        calls.len(),
        if matches!(end, End::Permanent | End::Recover) {
            2
        } else {
            1
        }
    );
    assert_eq!(calls[0]["messages"], messages);
    if calls.len() == 2 {
        assert_eq!(calls[0]["model"], calls[1]["model"]);
        if fault == TooLarge {
            assert_eq!(calls[1]["messages"], json!([messages[0], messages[3]]));
        } else {
            assert_eq!(calls[0], calls[1]);
        }
    }
    drop(calls);
    assert_eq!(s.runs().attempts(id).unwrap().len(), 1);
    if end != End::Recover {
        assert!(s.marks.is_empty());
        assert!(!raw.contains("[DONE]"));
        if !matches!(end, End::Stop | End::Private | End::Disconnect) {
            assert!(raw.starts_with("HTTP/1.1 400"), "{raw}");
            s.send(protocol::FAIL, json!({"turn_id":id,"error":"Request ended."}));
            s.observe_polls(&w)?;
            assert!(s.state(id).is_final() && s.marks.is_empty());
        }
        return Ok(());
    }
    assert!(raw.starts_with("HTTP/1.1 200") && raw.contains("data: [DONE]"), "{raw}");
    let delta: Value = serde_json::from_str(raw.split_once("data: ").unwrap().1.lines().next().unwrap()).unwrap();
    s.chunk(id, delta["choices"][0]["delta"]["content"].as_str().unwrap());
    s.finish(id);
    assert_eq!(s.runs().reply_text(id).unwrap(), format!("Ready{RECEIPT}"));
    s.observe(&w)
}

pub(in crate::control_agents::break_battery) fn pair(fault: Fault) -> Check {
    // Still exercise the original permanent, unowned fixture unchanged.
    let status = match fault {
        Quota => 429,
        TooLarge => 413,
        Unavailable => 503,
        _ => unreachable!(),
    };
    assert_eq!(
        via_gateway(fault).unwrap_err(),
        format!("Failed, effects=0, no one-press recovery: HTTP {status}")
    );
    for name in ["pi", "hermes"] {
        held(fault, name, End::Permanent)?;
        held(fault, name, End::Recover)?;
    }
    Ok(())
}

#[test]
fn permanent_and_recoverable_provider_refusals() -> Check {
    for fault in [Quota, TooLarge, Unavailable] {
        pair(fault)?;
    }
    Ok(())
}

#[test]
fn lost_authority_expiry_and_disconnect_never_resend() -> Check {
    for end in [
        End::Stop,
        End::Private,
        End::Disconnect,
        End::Expire,
        End::Change,
        End::Revoke,
        End::SharingOff,
        End::Spent,
    ] {
        held(Unavailable, "pi", end)?;
    }
    Ok(())
}
