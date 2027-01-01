//! #1826 S0. The strict run is intentionally red while recovery is incomplete.
//! See tests/harness-breaks.md. Loopback only. No real accounts, model or desktop.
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
// The main adapter uses this process so the production input owner can verify it
// again after a restart. The helper has a separate scripted lifetime.
const HELPER_PID: u32 = u32::MAX;

fn uid() -> Option<u32> {
    Some(unsafe { libc::geteuid() })
}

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
    lease: Option<Value>,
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
            lease: None,
            marks: Vec::new(),
            disk,
        };
        s.attach(json!([]));
        s
    }

    fn open(dir: &tempfile::TempDir, alive: Arc<AtomicBool>) -> Host {
        let host = Host::new(vec![])
            .with_liveness(move |pid| pid == HELPER_PID || alive.load(Ordering::SeqCst));
        let host = agents::durable::install(host, dir.path().join("inputs"));
        assert!(host.input_owner().is_some() && host.run_store().is_some());
        host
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
                Some(std::process::id()),
                uid(),
            )
            .unwrap();
        self.session = reply["session"].as_str().unwrap().into();
        reply
    }

    fn send(&self, method: &str, mut params: Value) -> Value {
        params["session"] = json!(self.session);
        if let Some(lease) = &self.lease {
            params["lease"] = lease.clone();
        }
        self.host
            .handle_from(method, &params, Some(std::process::id()), uid())
            .unwrap()
    }

    fn poll(&self) -> Option<Assignment> {
        let job = self.send(protocol::POLL, json!({}));
        agents::durable::sweep(&self.host);
        job["turn_id"]
            .as_u64()
            .map(|_| serde_json::from_value(job).unwrap())
    }

    fn start(&self) -> Work {
        let agent = self.host.start_agent(MIND).unwrap();
        self.ask(agent, TASK)
    }

    fn submit(&self, agent: &AgentId, text: &str) -> (u64, Answer) {
        let meta = agents::AgentMeta::new(agent.clone(), "Script");
        let (answer, key) = agents::durable::send_visible(
            &self.host,
            &meta,
            Turn::typed(text),
            None,
            None,
            text,
            false,
        )
        .unwrap();
        let db = self.runs();
        let turn = db
            .last_turn(agent.harness(), agent.conversation())
            .unwrap()
            .unwrap();
        assert_eq!(key.as_ref(), Some(&turn.key));
        assert_eq!(self.state(turn.run_id), RunState::Accepted);
        assert!(db.attempts(turn.run_id).unwrap().is_empty());
        (turn.run_id, answer)
    }

    fn ask(&self, agent: AgentId, text: &str) -> Work {
        let (id, answer) = self.submit(&agent, text);
        let job = self.poll().expect("the script received a turn");
        assert_eq!(job.turn_id, id);
        assert_eq!(self.runs().attempts(id).unwrap().len(), 1);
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
                Ok(Chunk::ReplyRestarted) => text.clear(),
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

    // Only the shell can reconnect the original submission. Never retype the
    // goal, read the old host's disconnected receiver or award a different run.
    fn restored_answer(&self, id: u64, agent: &AgentId, text: &str) -> Result<Answer, String> {
        let mut batch = agents::durable::take_restored(&self.host);
        if batch.len() != 1 {
            return Err(format!(
                "expected one recovered answer for {:?}, got {}",
                self.state(id),
                batch.len()
            ));
        }
        let restored = batch.pop().unwrap();
        let turn = self.runs().turn(id).unwrap().unwrap();
        if restored.id != id
            || restored.agent != *agent
            || restored.key != turn.key
            || restored.prompt != text
        {
            return Err("wrong submission on recovery".into());
        }
        Ok(restored.answer)
    }

    fn observe(&mut self, work: &Work) -> Check {
        self.observe_polls(work)?;
        self.score(work)
    }

    fn observe_polls(&mut self, work: &Work) -> Check {
        let until = Instant::now() + WINDOW;
        loop {
            if let Some(job) = self.poll() {
                if job.turn_id != work.job.turn_id
                    || job.text != work.job.text
                    || job.conversation != work.job.conversation
                {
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
        Ok(())
    }
}

enum Interruption {
    Death,
    DeathWithCard,
    ColdRestart,
}

fn guarded_retry(s: &mut Script, interruption: Interruption) -> Check {
    let attach = |host: &Host| {
        host.handle_from(
            protocol::ATTACH,
            &json!({"id":"pi","name":"Script","conversations":true,"turn_leases":1}),
            Some(std::process::id()),
            uid(),
        )
        .unwrap()["session"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let claim = |s: &mut Script, generation: u64| {
        let mut claim = s.send(protocol::POLL, json!({}))["offer"].clone();
        claim["proof"] = if generation == 1 { "a" } else { "b" }.repeat(64).into();
        let grant = s.send(protocol::POLL, json!({"claim":claim}));
        assert_eq!(grant["generation"], generation);
        let job: Assignment = serde_json::from_value(grant).unwrap();
        s.lease = Some(
            json!({"session":s.session,"proof":claim["proof"],"agent_token":job.agent_token,"generation":generation}),
        );
        job
    };
    s.session = attach(&s.host);
    let agent = s.host.start_agent_for("pi", false).unwrap();
    let (id, answer) = s.submit(&agent, TASK);
    let job = claim(s, 1);
    assert_eq!(job.turn_id, id);
    let record = |s: &Script, kind: &str| {
        assert_eq!(
            s.send(protocol::EVENT, json!({"turn_id":id, "event":{"kind":kind}}))["recorded"],
            kind
        );
    };
    record(s, "guard_ready");
    s.chunk(id, "Starting…");
    let cold = matches!(interruption, Interruption::ColdRestart);
    let answer = if cold {
        drop(answer);
        s.lease = None;
        drop(std::mem::replace(&mut s.host, Host::new(vec![])));
        s.host = Script::open(&s.disk, s.alive.clone());
        s.session = attach(&s.host);
        let restored = s.restored_answer(id, &agent, TASK)?;
        // A fresh adapter without proof must receive nothing, even as
        // the real 30-second survivor window expires and the button appears.
        let until = Instant::now() + Duration::from_secs(35);
        loop {
            let poll = s.send(protocol::POLL, json!({}));
            if !poll["offer"].is_null() || !poll["turn_id"].is_null() {
                return Err("replayed before the person's press".into());
            }
            if !s.host.retry_offers().is_empty() {
                break;
            }
            if Instant::now() >= until {
                return Err("no way forward after the survivor window".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(s.runs().attempts(id).unwrap().len(), 1);
        restored
    } else {
        s.died();
        answer
    };
    let offer = s.host.retry_offers().pop().ok_or("no personal retry")?;
    assert_eq!(offer.agent, agent);
    if matches!(interruption, Interruption::DeathWithCard) {
        let ask = || super::retry::ask_for(&s.host, agent.clone());
        let settle = || super::retry::settle(&s.host, &s.host.waiting_snapshot().1);
        let first = ask()?;
        assert!(ask().is_err());
        settle();
        assert_eq!(s.host.retry_offers(), [offer.clone()]);
        let stale = first["id"].as_str().unwrap();
        let card = crate::approvals::card(stale).unwrap();
        assert!(card.args.iter().any(|row| row.contains("request")), "the grant keeps its nonce");
        let shown = crate::control_approvals::row_for(card);
        assert!(shown.claim.is_empty() && shown.exactly.is_empty());
        assert_eq!(shown.what.as_str(), "Sends the saved message to Pi once.");
        assert!(shown.purpose.starts_with("Try again with Pi?"));
        crate::approvals::deny(stale)?;
        settle();
        assert!(crate::approvals::grant(stale).is_err());
        assert_eq!(s.host.retry_offers(), [offer.clone()]);
        let fresh = ask()?;
        let id = fresh["id"].as_str().unwrap();
        assert_ne!(id, stale);
        crate::approvals::grant(id)?;
        settle();
        assert!(s.host.retry_offers().is_empty());
        assert!(ask().is_err());
        assert!(crate::approvals::grant(id).is_err());
    } else {
        super::retry::press(&s.host, &offer.key(), yantrik_harness::host::RetryControl::Agents)?;
    }
    if !cold {
        s.alive.store(true, Ordering::SeqCst);
        s.lease = None;
        s.session = attach(&s.host);
    }
    let next = claim(s, 2);
    assert_eq!(
        (next.turn_id, next.text, next.conversation),
        (id, TASK.to_string(), agent.conversation().to_string())
    );
    record(s, "guard_ready");
    record(s, "tool_guard");
    s.finish(id);
    assert_eq!(s.runs().reply_text(id).unwrap(), RECEIPT);
    assert_eq!(s.runs().attempts(id).unwrap().len(), 2);
    assert_eq!(s.runs().next_run_id().unwrap(), id + 1);
    let events = s.runs().events(id, 0, 100).unwrap().events;
    for kind in ["retry_pressed", "reply_restarted"] {
        assert_eq!(events.iter().filter(|e| e.kind == kind).count(), 1);
    }
    s.observe(&Work { agent, job, answer })
}

#[test]
fn one_personal_retry_finishes_on_the_original_stream() -> Check {
    let (result, marks) = death(false);
    result?;
    assert_eq!(marks, 1);
    Ok(())
}

#[test]
fn only_a_fresh_answer_on_a_personal_card_can_retry() -> Check {
    guarded_retry(&mut Script::new(), Interruption::DeathWithCard)
}

fn death(after_effect: bool) -> (Check, usize) {
    let mut s = Script::new();
    if !after_effect {
        return (guarded_retry(&mut s, Interruption::Death), s.marks.len());
    }
    let w = s.start();
    s.chunk(w.job.turn_id, "Starting…");
    s.mark(w.job.turn_id);
    s.died();
    s.alive.store(true, Ordering::SeqCst);
    s.attach(json!([]));
    (s.observe(&w), s.marks.len())
}

fn restart(survivor: bool) -> Check {
    if survivor {
        return warm_restart();
    }
    guarded_retry(&mut Script::new(), Interruption::ColdRestart)
}

#[test]
fn cold_restart_requires_one_press_on_the_restored_submission() -> Check {
    restart(false)
}

// Exercise Pi's actual lease path. In particular the adapter is speaking
// during the gap, not waiting quietly for the next attach.
fn warm_restart() -> Check {
    let mut s = Script::new();
    let attach = |host: &Host, resume: Value| {
        host.handle_from(
            protocol::ATTACH,
            &json!({"id":"pi","name":"Script","conversations":true,"turn_leases":1,"resume":resume}),
            Some(std::process::id()), uid(),
        ).unwrap()
    };
    s.session = attach(&s.host, json!([]))["session"].as_str().unwrap().into();
    let agent = s.host.start_agent_for("pi", false).unwrap();
    let (id, first) = s.submit(&agent, TASK);
    let mut claim = s.send(protocol::POLL, json!({}))["offer"].clone();
    claim["proof"] = "b".repeat(64).into();
    let job: Assignment = serde_json::from_value(s.send(protocol::POLL, json!({"claim":claim}))).unwrap();
    assert_eq!((job.turn_id, job.text.as_str(), job.conversation.as_str()), (id, TASK, agent.conversation()));
    let lease = json!({"session":s.session,"proof":claim["proof"],"agent_token":job.agent_token,"generation":1});
    s.lease = Some(lease.clone());
    s.chunk(id, "Starting…");
    assert!(matches!(first.recv(), Ok(Chunk::Text(t)) if t == "Starting…"));
    drop(s.host);
    s.host = Script::open(&s.disk, s.alive.clone());
    let answer = s.restored_answer(id, &agent, TASK)?;
    let usage = json!({"kind":"usage","input_tokens":12});
    for (method, mut body) in [(protocol::EVENT, json!({"event":usage})), (protocol::CHUNK, json!({"delta":"draft"}))] {
        body["turn_id"] = id.into();
        body["session"] = s.session.clone().into();
        body["lease"] = lease.clone();
        assert!(s.host.handle_from(method, &body, Some(std::process::id()), uid()).is_err());
    }
    assert!(matches!(answer.try_recv(), Err(TryRecvError::Empty)));
    let reply = attach(&s.host, json!([{"conversation":job.conversation,"agent_token":job.agent_token,"turn_id":id,"lease":lease}]));
    let grant = &reply["resumed"][0];
    assert_eq!(reply["resumed"].as_array().unwrap().len(), 1);
    assert_eq!(grant["was"], id);
    assert_eq!(grant["turn_id"], id);
    assert_eq!(grant["generation"], 2);
    assert!(s.host.take_resumed().is_empty());
    s.session = reply["session"].as_str().unwrap().into();
    s.lease = Some(grant.clone());
    s.event(id, usage);
    s.chunk(id, "draft");
    s.event(id, json!({"kind":"reply_restarted"}));
    s.finish(id);
    assert_eq!(s.runs().reply_text(id).unwrap(), RECEIPT);
    assert_eq!(s.runs().attempts(id).unwrap().len(), 1);
    assert_eq!(s.runs().next_run_id().unwrap(), id + 1);
    s.observe(&Work {agent, job, answer})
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
            Some(HELPER_PID),
            uid(),
        )
        .unwrap();
    let call = |who, mind| {
        let v = new_agent(&s.host, who, mind, TASK).unwrap();
        AgentId(v["agent"].as_str().unwrap().to_string())
    };
    let root = call(&Caller::NoAgent, MIND);
    let parent = s.poll().unwrap();
    assert_eq!(parent.conversation, root.conversation());
    let child = {
        let _token =
            yantrik_app_runtime::control::AgentTokenScope::enter(Some(parent.agent_token.clone()));
        call(&Caller::Agent(root.clone()), "helper")
    };
    let helper = s
        .host
        .handle_from(
            protocol::POLL,
            &json!({"session":other["session"]}),
            Some(HELPER_PID),
            uid(),
        )
        .unwrap();
    assert_eq!(helper["conversation"], child.conversation());
    let edges = s.runs().children(parent.turn_id).unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(helper["turn_id"], edges[0].child_run_id);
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
            .handle_from(method, &args, Some(HELPER_PID), uid())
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

// A positive control for the cold listener, outside the 16 scored cases.
// Here the shell dies before claim. The scored cold row dies after a chunk.
#[test]
fn a_restart_before_poll_reconnects_the_saved_answer_once() -> Check {
    let mut s = Script::new();
    let agent = s.host.start_agent(MIND).unwrap();
    let (id, old) = s.submit(&agent, TASK);
    drop(old);
    drop(s.host);
    s.host = Script::open(&s.disk, s.alive.clone());
    s.attach(json!([]));
    let answer = s.restored_answer(id, &agent, TASK)?;
    assert!(agents::durable::take_restored(&s.host).is_empty());
    let job = s.poll().unwrap();
    assert_eq!(job.turn_id, id);
    assert_eq!(job.text, TASK);
    assert_eq!(job.conversation, agent.conversation());
    assert_eq!(s.runs().attempts(id).unwrap().len(), 1);
    s.finish(id);
    let result = s.observe(&Work {
        agent: agent.clone(),
        job,
        answer,
    });
    agents::store().remove_agent(&agent);
    result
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
        ("429 without alternate", provider::recovery::pair(Quota)),
        ("413 without alternate", provider::recovery::pair(TooLarge)),
        ("503 with private fallback", via_gateway(Fallback)),
        ("503 without alternate", provider::recovery::pair(Unavailable)),
        ("stall after first chunk", provider::stalled::pair(Stall)),
        ("shell restart, adapter survives", restart(true)),
        ("shell restart, cold", restart(false)),
        ("switch between turns", via_gateway(Between)),
        ("switch during stream", via_gateway(During)),
        ("helper loses parent", parent_loss()),
        ("unanswered card", unanswered()),
        ("connection reset during stream", provider::stalled::pair(Reset)),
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
