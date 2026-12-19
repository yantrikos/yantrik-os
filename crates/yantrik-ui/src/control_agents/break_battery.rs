//! #1826 S0. The strict run is intentionally red while recovery is incomplete.
//! See tests/harness-breaks.md. No network, real accounts, model or desktop.
use super::{agents, new_agent, watch_budget, Caller};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::TryRecvError,
    Arc,
};
use std::time::{Duration, Instant};
use yantrik_harness::{
    protocol::{self, Assignment},
    run_store::{RunState, RunStore},
    AgentId, Answer, Chunk, Host, Turn,
};

mod provider;
use provider::{via_gateway, Fault};

const MIND: &str = "battery";
const PID: u32 = 701;
const TASK: &str = "Mark the sample once";
const RECEIPT: &str = "Sample marked";
type Check = Result<(), String>;

// A bound on observation, not a production timeout. The adapter keeps polling:
// the host must distinguish a live process from a turn that is making progress.
const WINDOW: Duration = Duration::from_millis(350);

struct Script {
    host: Host,
    alive: Arc<AtomicBool>,
    session: String,
    // The provider of the test effect lives outside both sides of a restart.
    marks: Vec<u64>,
    disk: tempfile::TempDir,
}

struct Work {
    agent: AgentId,
    job: Assignment,
    answer: Answer,
}

impl Script {
    fn new() -> Self {
        let disk = tempfile::tempdir().unwrap();
        let alive = Arc::new(AtomicBool::new(true));
        let host = Self::open(&disk, alive.clone());
        let mut s = Self {
            host,
            alive,
            session: String::new(),
            marks: Vec::new(),
            disk,
        };
        s.attach(json!([]));
        s
    }

    fn open(dir: &tempfile::TempDir, alive: Arc<AtomicBool>) -> Host {
        let store = RunStore::open(&dir.path().join("runs.db")).unwrap();
        Host::new(vec![])
            .with_runs(Arc::new(store))
            .with_liveness(move |pid| pid != PID || alive.load(Ordering::SeqCst))
    }

    fn runs(&self) -> Arc<RunStore> {
        self.host.run_store().unwrap()
    }

    fn state(&self, id: u64) -> RunState {
        self.runs().run(id).unwrap().unwrap().state
    }

    fn attach(&mut self, resume: Value) -> Value {
        let reply = self
            .host
            .handle_from(
                protocol::ATTACH,
                &json!({
                    "id": MIND, "name": "Script", "conversations": true, "resume": resume
                }),
                Some(PID),
                None,
            )
            .unwrap();
        self.session = reply["session"].as_str().unwrap().into();
        reply
    }

    fn send(&self, method: &str, mut params: Value) -> Value {
        params["session"] = json!(self.session);
        self.host
            .handle_from(method, &params, Some(PID), None)
            .unwrap()
    }

    fn poll(&self) -> Option<Assignment> {
        let job = self.send(protocol::POLL, json!({}));
        job["turn_id"]
            .as_u64()
            .map(|_| serde_json::from_value(job).unwrap())
    }

    fn start(&self) -> Work {
        let agent = self.host.start_agent(MIND).unwrap();
        self.ask(agent, TASK)
    }

    fn ask(&self, agent: AgentId, text: &str) -> Work {
        let answer = self.host.send_to(&agent, Turn::new(text)).unwrap();
        let job = self.poll().expect("the script received a turn");
        assert_eq!(job.conversation, agent.conversation());
        assert_eq!(job.text, text);
        assert_eq!(self.state(job.turn_id), RunState::Running);
        Work { agent, job, answer }
    }

    fn chunk(&self, id: u64, text: &str) {
        self.send(protocol::CHUNK, json!({"turn_id":id, "delta":text}));
    }

    fn event(&self, id: u64, event: Value) {
        assert_eq!(
            self.send(protocol::EVENT, json!({"turn_id":id,"event":event})),
            json!({})
        );
    }

    fn mark(&mut self, id: u64) {
        self.event(
            id,
            json!({"kind":"tool_start","call":"mark","name":"sample.mark"}),
        );
        self.marks.push(id);
    }

    fn finish(&mut self, id: u64) {
        self.mark(id);
        self.event(
            id,
            json!({"kind":"tool_end","call":"mark","ok":true,"summary":RECEIPT}),
        );
        self.chunk(id, RECEIPT);
        self.send(protocol::COMPLETE, json!({"turn_id":id}));
    }

    fn died(&self) {
        self.alive.store(false, Ordering::SeqCst);
        assert!(self.host.list().iter().all(|entry| entry.id != MIND));
    }

    fn score(&self, work: &Work) -> Check {
        let mut text = String::new();
        let mut failure = None;
        let closed = loop {
            match work.answer.try_recv() {
                Ok(Chunk::Text(delta)) => text.push_str(&delta),
                Ok(Chunk::Failed(why)) => failure = Some(why),
                Ok(Chunk::Event(_)) => {}
                Err(TryRecvError::Disconnected) => break true,
                Err(TryRecvError::Empty) => break false,
            }
        };
        let state = self.state(work.job.turn_id);
        let count = self.marks.len();
        if count > 1 {
            return Err(format!("repeated effect ({count})"));
        }
        if !closed || !state.is_final() {
            return Err(format!("still open ({state:?}, effects={count})"));
        }
        if let Some(why) = failure.filter(|s| !s.trim().is_empty()) {
            // No host recovery action exists yet. When one lands, invoke the real
            // action here once and check the same effect ledger. Never resend as the test.
            return Err(format!(
                "{state:?}, effects={count}, no one-press recovery: {why}"
            ));
        }
        if state == RunState::Done && text.matches(RECEIPT).count() == 1 && count == 1 {
            Ok(())
        } else {
            Err(format!(
                "lost turn or incomplete receipt ({state:?}, effects={count})"
            ))
        }
    }

    fn observe(&mut self, work: &Work) -> Check {
        let until = Instant::now() + WINDOW;
        loop {
            if let Some(job) = self.poll() {
                if job.text != work.job.text || job.conversation != work.job.conversation {
                    return Err("wrong assignment on recovery".into());
                }
                self.finish(job.turn_id);
                if self.marks.len() > 1 {
                    return Err("replayed a committed effect".into());
                }
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.score(work)
    }
}

fn death(after_effect: bool) -> (Check, usize) {
    let mut s = Script::new();
    let w = s.start();
    s.chunk(w.job.turn_id, "Starting…");
    if after_effect {
        s.mark(w.job.turn_id);
    }
    s.died();
    s.alive.store(true, Ordering::SeqCst);
    s.attach(json!([]));
    (s.observe(&w), s.marks.len())
}

fn restart(survivor: bool) -> Check {
    let mut s = Script::new();
    let mut w = s.start();
    s.chunk(w.job.turn_id, "Starting…");
    let old = w.job.turn_id;
    drop(s.host);
    s.host = Script::open(&s.disk, s.alive.clone());
    if !survivor {
        s.attach(json!([]));
        return s.observe(&w);
    }
    let reply = s.attach(json!([{"conversation":w.job.conversation,
        "agent_token":w.job.agent_token,"turn_id":old,"prompt":w.job.text}]));
    assert_eq!(reply["resumed"][0]["was"], old);
    let next = reply["resumed"][0]["turn_id"].as_u64().unwrap();
    let mut resumed = s.host.take_resumed();
    assert_eq!(resumed.len(), 1);
    let resumed = resumed.pop().unwrap();
    assert_eq!((&resumed.agent, &resumed.prompt), (&w.agent, &w.job.text));
    assert_eq!(s.state(old), RunState::Orphaned);
    assert!(s
        .runs()
        .events(next, 0, 20)
        .unwrap()
        .events
        .iter()
        .any(|e| e.kind == "resumed" && e.payload["was"] == old));
    w.job.turn_id = next;
    w.answer = resumed.answer;
    s.finish(next);
    s.observe(&w)
}

fn unanswered() -> Check {
    let mut s = Script::new();
    let w = s.start();
    let id = w.job.turn_id;
    s.event(
        id,
        json!({
            "kind":"request", "request_id":"ask",
            "prompt":"Mark the sample?", "options":["Allow","Deny"]
        }),
    );
    assert_eq!(s.state(id), RunState::WaitingOnPerson);
    assert_eq!(s.runs().pending_requests(id).unwrap().len(), 1);
    s.observe(&w)
}

fn budget() -> Check {
    let mut s = Script::new();
    let w = s.start();
    let store = agents::store();
    store.upsert_agent(agents::AgentMeta::new(w.agent.clone(), MIND));
    store.open_turn(&w.agent, TASK);
    s.chunk(w.job.turn_id, "Starting…");
    // Exercise the same watchdog as a catalog handoff with zero minutes left.
    watch_budget(s.host.clone(), w.agent.clone(), "Reviewer".into(), 0);
    let result = s.observe(&w);
    let explained = store.read(|st| {
        st.agent(&w.agent).is_some_and(|a| {
            a.turns.iter().flat_map(|t| &t.items).any(|item| {
                matches!(item,
                    agents::model::Item::Note(line) if line.contains("budget")
                )
            })
        })
    });
    store.remove_agent(&w.agent);
    if explained {
        result.map_err(|why| format!("budget note present, {why}"))
    } else {
        result.map_err(|why| format!("no budget note, {why}"))
    }
}

fn parent_loss() -> Check {
    let mut s = Script::new();
    let other = s
        .host
        .handle_from(
            protocol::ATTACH,
            &json!({"id":"helper","name":"Helper","conversations":true}),
            Some(PID + 1),
            None,
        )
        .unwrap();
    let call = |who, mind| {
        let v = new_agent(&s.host, who, mind, TASK).unwrap();
        AgentId(v["agent"].as_str().unwrap().to_string())
    };
    let root = call(&Caller::NoAgent, MIND);
    let parent = s.poll().unwrap();
    assert_eq!(parent.conversation, root.conversation());
    let child = call(&Caller::Agent(root.clone()), "helper");
    let helper = s
        .host
        .handle_from(
            protocol::POLL,
            &json!({"session":other["session"]}),
            Some(PID + 1),
            None,
        )
        .unwrap();
    assert_eq!(helper["conversation"], child.conversation());
    assert!(agents::store().read(|store| store.children_of(&root).contains(&child)));
    s.died();
    s.alive.store(true, Ordering::SeqCst);
    s.attach(json!([]));
    // A healthy helper finishes after the parent dies. Its output must not be
    // mistaken for delivery to the parent.
    let id = helper["turn_id"].as_u64().unwrap();
    for (method, extra) in [
        (protocol::CHUNK, json!({"delta":"Checked sample"})),
        (protocol::COMPLETE, json!({})),
    ] {
        let mut args = extra;
        args["session"] = other["session"].clone();
        args["turn_id"] = json!(id);
        s.host
            .handle_from(method, &args, Some(PID + 1), None)
            .unwrap();
    }
    assert_eq!(s.state(id), RunState::Done);
    let until = Instant::now() + WINDOW;
    while Instant::now() < until {
        if let Some(job) = s.poll() {
            s.finish(job.turn_id);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = s.state(parent.turn_id);
    let delivered = agents::store().read(|store| {
        store
            .agent(&root)
            .is_some_and(|a| a.turns.last().is_some_and(|t| t.ok == Some(true)))
    });
    agents::store().remove_agent(&child);
    agents::store().remove_agent(&root);
    if delivered && state == RunState::Done && s.marks.len() == 1 {
        Ok(())
    } else {
        Err(format!(
            "parent {state:?}, child completed, no recovered parent result"
        ))
    }
}

#[test]
fn a_shell_restart_with_a_surviving_harness_keeps_the_turn() -> Check {
    restart(true)
}

#[test]
fn a_bounded_429_wait_preserves_the_request() -> Check {
    via_gateway(Fault::Retry)
}

#[test]
fn an_allowed_private_fallback_finishes_once() -> Check {
    via_gateway(Fault::Fallback)
}

#[test]
fn a_switch_between_turns_changes_the_answering_model() -> Check {
    via_gateway(Fault::Between)
}

#[test]
fn a_dead_harness_does_not_blindly_repeat_a_committed_mark() {
    let (_, marks) = death(true);
    assert_eq!(marks, 1);
}

#[test]
fn no_silent_end_or_duplicate_can_score_as_finished() {
    let mut s = Script::new();
    let w = s.start();
    s.send(protocol::COMPLETE, json!({"turn_id":w.job.turn_id}));
    assert!(s.score(&w).is_err());
    let w = s.start();
    s.marks.push(w.job.turn_id);
    s.finish(w.job.turn_id);
    assert!(s.score(&w).unwrap_err().contains("repeated"));
}

// Keep a strict, explicitly runnable scoreboard while S0 is measuring gaps.
// No expected-failure list. All cases run before we fail the test.
#[test]
#[ignore = "S0 recovery scoreboard, run explicitly until all cases pass (#1826)"]
fn every_break_has_a_safe_way_forward() {
    use Fault::*;
    let rows = [
        ("harness death before effect", death(false).0),
        ("harness death after effect", death(true).0),
        ("429 with retry", via_gateway(Retry)),
        ("429 without alternate", via_gateway(Quota)),
        ("413 without alternate", via_gateway(TooLarge)),
        ("503 with private fallback", via_gateway(Fallback)),
        ("503 without alternate", via_gateway(Unavailable)),
        ("stall after first chunk", via_gateway(Stall)),
        ("shell restart, adapter survives", restart(true)),
        ("shell restart, cold", restart(false)),
        ("switch between turns", via_gateway(Between)),
        ("switch during stream", via_gateway(During)),
        ("helper loses parent", parent_loss()),
        ("unanswered card", unanswered()),
        ("connection reset during stream", via_gateway(Reset)),
        ("role budget exhausted", budget()),
    ];
    println!();
    let mut passed = 0;
    for (case, result) in &rows {
        match result {
            Ok(()) => {
                passed += 1;
                println!("PASS {case}");
            }
            Err(why) => println!("FAIL {case} — {why}"),
        }
    }
    println!("Break battery: {passed}/{}", rows.len());
    assert_eq!(passed, rows.len(), "unrecovered work");
}
