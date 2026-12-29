//! The memory server's question is answered without waiting for the drawing thread (#2128), and
//! nothing about who may ask, the lock, the standing or the limits is loosened by it. Driven through
//! `ControlRpc::handle_from`, the entry the socket's worker calls, with a drawing thread of the
//! test's own that the test can keep busy.

use super::*;
use serde_json::json;
use yantrik_surface::REFUSED;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

const ASK: &str = "memory_validate";

type Credentials = Arc<Mutex<HashSet<String>>>;

fn rpc(off_window: Arc<SharedRegistry>) -> ControlRpc {
    ControlRpc {
        channel: false,
        service_id: "app-shell".into(),
        app_id: "shell".into(),
        grant_app: "shell".into(),
        off_window,
    }
}

fn peer(pid: i32, the_mind: bool) -> PeerCred {
    PeerCred { pid, uid: 1000, gid: 1000, the_mind }
}

fn ask(rpc: &ControlRpc, action: &str, args: serde_json::Value, from: PeerCred) -> Result<serde_json::Value, ServiceError> {
    yantrik_ipc_transport::unasked::write_with(|_| Ok(()));
    rpc.handle_from("app.act", json!({ "action": action, "args": args }), Some(from))
}

fn validate(rpc: &ControlRpc, credential: &str, from: PeerCred) -> Result<serde_json::Value, ServiceError> {
    ask(rpc, ASK, json!({ "memory_sha256": credential }), from)
}

/// A surface shaped like the shell's: `memory_validate` as the shell declares it, an ordinary
/// action, and one that asks for no window without being on the list. `rule` is the lock's, held
/// by both ways of answering. The handler answers the mind account's own connection and nobody
/// else's, from the caller the dispatch gives it.
fn the_shell(held: Credentials, ran: Arc<AtomicBool>, rule: fn(&str) -> Result<(), String>) -> Box<dyn FnOnce() -> App + Send> {
    Box::new(move || {
        App::new("shell")
            .state_rule(rule)
            .no_window_state_rule(rule)
            .action_no_window(
                Action::new(ASK, "Which mind a credential belongs to")
                    .risk("safe")
                    .stateless()
                    .no_window()
                    .arg(Param::text("memory_sha256")),
                move |args| {
                    ran.store(true, Ordering::SeqCst);
                    let asker = caller();
                    if !asker.is_some_and(|c| c.the_mind) {
                        return Err("only the person's memory server asks this".into());
                    }
                    let digest = args["memory_sha256"].as_str().unwrap_or_default();
                    // Read at every question, as the shell reads its host and its file.
                    let known = held.lock().unwrap_or_else(|e| e.into_inner()).contains(digest);
                    Ok(if known { json!({ "mind": "mind", "asked_by_pid": asker.map(|c| c.pid) }) } else { serde_json::Value::Null })
                },
            )
            .action(Action::new("ordinary", "Any other action").risk("safe"), |_| Ok(json!("done")))
            .action_no_window(
                Action::new("sneaky", "Asks, and is not on the list").risk("safe").stateless().no_window(),
                |_| Ok(json!("sneaked")),
            )
    })
}

fn open_rule(_: &str) -> Result<(), String> {
    Ok(())
}

fn shell_with(held: &[&str]) -> (Private, ControlRpc, Credentials, Arc<AtomicBool>) {
    let held: Credentials = Arc::new(Mutex::new(held.iter().map(|d| d.to_string()).collect()));
    let ran = Arc::new(AtomicBool::new(false));
    let (ui, off_window) = test_ui_thread::private(the_shell(held.clone(), ran.clone(), open_rule));
    ui.use_on_this_thread();
    (ui, rpc(off_window), held, ran)
}

use test_ui_thread::Private;

#[test]
fn the_memory_server_is_answered_within_50ms_while_the_drawing_thread_is_busy() {
    let (ui, rpc, _, _) = shell_with(&["abc"]);
    ui.busy_for(Duration::from_secs(2));

    let asked = Instant::now();
    let reply = validate(&rpc, "abc", peer(4242, true)).expect("answered");
    let took = asked.elapsed();
    assert_eq!(reply["result"]["asked_by_pid"], 4242, "the answer is for this caller: {reply}");
    assert!(took < Duration::from_millis(50), "the answer waited {took:?} behind the drawing thread");
    // A credential the desktop does not know is still `null`, as quickly.
    let asked = Instant::now();
    let none = validate(&rpc, "unknown", peer(4242, true)).expect("answered");
    assert!(none["result"].is_null(), "{none}");
    assert!(asked.elapsed() < Duration::from_millis(50), "took {:?}", asked.elapsed());

    // An ordinary action still waits for the drawing thread.
    let asked = Instant::now();
    let reply = ask(&rpc, "ordinary", json!({}), peer(4242, false)).expect("answered in the end");
    assert_eq!(reply["result"], "done", "{reply}");
    assert!(asked.elapsed() > Duration::from_millis(1200), "an ordinary action answered in {:?} past a busy drawing thread", asked.elapsed());
}

#[test]
fn only_the_listed_action_is_answered_off_the_drawing_thread_whatever_another_declares() {
    let (ui, rpc, _, _) = shell_with(&[]);
    assert!(rpc.off_window.has_action(ASK));
    assert!(!rpc.off_window.has_action("sneaky"), "an action that asked but is not listed was taken off the drawing thread");
    assert!(!rpc.off_window.has_action("ordinary"));
    ui.busy_for(Duration::from_millis(600));
    let asked = Instant::now();
    let reply = ask(&rpc, "sneaky", json!({}), peer(4242, false)).expect("answered in the end");
    assert_eq!(reply["result"], "sneaked", "{reply}");
    assert!(asked.elapsed() > Duration::from_millis(400), "answered in {:?}, past a busy drawing thread", asked.elapsed());
}

#[test]
fn a_withdrawn_credential_is_null_at_the_next_question() {
    let (_ui, rpc, held, _) = shell_with(&["abc"]);
    assert!(!validate(&rpc, "abc", peer(7, true)).unwrap()["result"].is_null());
    held.lock().unwrap().remove("abc");
    let after = validate(&rpc, "abc", peer(7, true)).unwrap();
    assert!(after["result"].is_null(), "a credential withdrawn was still answered: {after}");
}

#[test]
fn two_connections_at_once_are_each_answered_as_themselves() {
    let (ui, rpc, _, _) = shell_with(&["abc"]);
    let rpc = Arc::new(rpc);
    let start = Arc::new(std::sync::Barrier::new(8));
    let workers: Vec<_> = (0..8)
        .map(|n| {
            let (rpc, ui, start) = (rpc.clone(), ui.clone(), start.clone());
            std::thread::spawn(move || {
                ui.use_on_this_thread();
                let (pid, the_mind) = (1000 + n, n % 2 == 0);
                start.wait();
                for _ in 0..300 {
                    let reply = validate(&rpc, "abc", peer(pid, the_mind));
                    match (the_mind, reply) {
                        (true, Ok(r)) => assert_eq!(r["result"]["asked_by_pid"], pid, "answered as another connection: {r}"),
                        (false, Err(e)) => assert!(e.message.contains("only the person's memory server"), "{}", e.message),
                        (the_mind, other) => panic!("the_mind={the_mind}: {other:?}"),
                    }
                    // Nothing of this call is left on the thread for the next one.
                    assert!(caller().is_none(), "a caller was left on the connection's thread");
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("a connection was answered as someone else");
    }
}

#[test]
fn the_locks_rule_still_comes_first_and_the_handler_does_not_run() {
    fn locked(_: &str) -> Result<(), String> {
        Err("LOCKED: the desktop is locked".into())
    }
    let held: Credentials = Arc::new(Mutex::new(["abc".to_string()].into()));
    let ran = Arc::new(AtomicBool::new(false));
    let (ui, off_window) = test_ui_thread::private(the_shell(held, ran.clone(), locked));
    ui.use_on_this_thread();
    let rpc = rpc(off_window);
    let refused = validate(&rpc, "abc", peer(4242, true)).unwrap_err();
    assert_eq!(refused.message, "LOCKED: the desktop is locked");
    assert!(!ran.load(Ordering::SeqCst), "the handler ran past the lock's refusal");
}

#[test]
fn a_caller_who_is_not_the_mind_is_refused_by_the_handler_with_the_same_words() {
    let (_ui, rpc, _, _) = shell_with(&["abc"]);
    let refused = validate(&rpc, "abc", peer(4242, false)).unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), (REFUSED, "only the person's memory server asks this"));
}

#[test]
fn arguments_are_checked_before_the_handler_off_the_drawing_thread_as_on_it() {
    let (_ui, rpc, _, ran) = shell_with(&["abc"]);
    let missing = ask(&rpc, ASK, json!({}), peer(4242, true)).unwrap_err();
    assert!(missing.message.contains("memory_sha256"), "{}", missing.message);
    let extra = ask(&rpc, ASK, json!({ "memory_sha256": "abc", "other": 1 }), peer(4242, true)).unwrap_err();
    assert!(extra.message.contains("other"), "{}", extra.message);
    assert!(!ran.load(Ordering::SeqCst), "the handler ran on arguments that were wrong");
}
