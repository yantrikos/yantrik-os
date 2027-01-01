//! A closed turn (#1498: the prompt holds another program's window state) is offered no tool, and
//! the cognitive router is not consulted. Each test runs a whole `handle_message_streaming` against
//! a backend that records the tools it is offered and answers with a call to `recall`.

use std::sync::{Arc, Mutex};

use yantrik_ml::{
    ApiToolCall, ApiToolCallFunction, ChatMessage, Embedder, GenerationConfig, LLMBackend,
    LLMResponse, ToolCall,
};
use yantrikdb_core::YantrikDB;

use crate::companion::CompanionService;
use crate::config::CompanionConfig;

const QUESTION: &str = "what is this window showing right now";
const SENTINEL: &str = "closed-turn-sentinel";

/// What one call of the backend was offered.
#[derive(Default)]
struct Offered {
    native: Vec<usize>,
    in_text: Vec<bool>,
    /// Whether the turn's taint refuses an allowed `Safe` tool at the time of each call.
    refuses_calc: Vec<bool>,
}

/// Records the tools of each call, and on its first call of a turn asks for `recall`.
struct Scripted {
    seen: Arc<Mutex<Offered>>,
    needle: String,
    calls: Mutex<usize>,
    /// The tool the first reply asks for.
    tool: &'static str,
}

impl Scripted {
    fn record(&self, messages: &[ChatMessage], tools: Option<&[serde_json::Value]>) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.native.push(tools.map_or(0, <[_]>::len));
            seen.refuses_calc
                .push(yantrik_companion_core::taint::check("probe_calc", "calculator").is_err());
            seen.in_text
                .push(messages.iter().any(|m| m.content.contains(&self.needle)));
        }
    }

    fn reply(&self) -> LLMResponse {
        let first = self
            .calls
            .lock()
            .map(|mut n| {
                *n += 1;
                *n == 1
            })
            .unwrap_or(false);
        let mut r = LLMResponse {
            text: if first {
                String::new()
            } else {
                "Noted.".into()
            },
            prompt_tokens: 0,
            completion_tokens: 1,
            tool_calls: vec![],
            api_tool_calls: vec![],
            stop_reason: "stop".into(),
        };
        if first {
            let arguments = format!(r#"{{"query":"{SENTINEL}"}}"#);
            r.tool_calls = vec![ToolCall {
                name: self.tool.into(),
                arguments: serde_json::from_str(&arguments).unwrap_or_default(),
            }];
            r.api_tool_calls = vec![ApiToolCall {
                id: "call_1".into(),
                call_type: "function".into(),
                function: ApiToolCallFunction {
                    name: self.tool.into(),
                    arguments,
                },
            }];
        }
        r
    }
}

impl LLMBackend for Scripted {
    fn chat(
        &self,
        messages: &[ChatMessage],
        _: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
    ) -> anyhow::Result<LLMResponse> {
        self.record(messages, tools);
        Ok(self.reply())
    }
    fn chat_streaming(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        _: &mut dyn FnMut(&str),
    ) -> anyhow::Result<LLMResponse> {
        self.chat(messages, config, tools)
    }
    fn count_tokens(&self, text: &str) -> anyhow::Result<usize> {
        Ok(text.len())
    }
    fn backend_name(&self) -> &str {
        "api"
    }
}

/// Every text is the same point, so a router that is asked finds a tool for any question.
struct Same;

impl Embedder for Same {
    fn embed(&self, _: &str) -> Result<Vec<f32>, Box<dyn std::error::Error + Send + Sync>> {
        Ok(vec![1.0; 64])
    }
    fn dim(&self) -> usize {
        64
    }
}

fn companion(native: bool, router: bool) -> (CompanionService, Arc<Mutex<Offered>>) {
    asking_for("recall", native, router)
}

fn asking_for(
    tool: &'static str,
    native: bool,
    router: bool,
) -> (CompanionService, Arc<Mutex<Offered>>) {
    let db = YantrikDB::new(":memory:", 64).expect("in-memory database");
    let mut config = CompanionConfig::default();
    config.tools.enabled = true;
    let seen = Arc::new(Mutex::new(Offered::default()));
    // What a tool list says of `recall`: its description, which no other prompt text holds.
    let mut probe = crate::tools::ToolRegistry::new();
    probe.register(Box::new(crate::tools::memory::RecallTool));
    let needle = probe
        .list_metadata(crate::tools::PermissionLevel::Dangerous)
        .iter()
        .map(|m| m.description.chars().take(40).collect::<String>())
        .next()
        .unwrap_or_default();
    let backend = Scripted {
        seen: seen.clone(),
        needle,
        calls: Mutex::new(0),
        tool,
    };
    let mut c = CompanionService::new(db, Arc::new(backend), config);
    c.use_native_tools = native;
    c.registry
        .register(Box::new(crate::tools::memory::RecallTool));
    if router {
        c.init_cognitive_router(Box::new(Same));
    }
    (c, seen)
}

fn sentinel_audit_lines(c: &CompanionService) -> i64 {
    c.db.conn()
        .query_row(
            "SELECT COUNT(*) FROM memories WHERE text LIKE ?",
            rusqlite::params![format!("%{SENTINEL}%")],
            |r| r.get(0),
        )
        .unwrap_or(-1)
}

fn closed_turn(c: &mut CompanionService) -> crate::types::AgentResponse {
    c.set_turn_outside(true);
    c.set_turn_closed(true);
    c.handle_message_streaming(QUESTION, |_| {})
}

#[test]
fn a_closed_turn_is_offered_no_tool_and_runs_none() {
    let (mut c, seen) = companion(true, false);
    let r = closed_turn(&mut c);
    let seen = seen.lock().expect("lock");
    assert!(!seen.native.is_empty(), "the backend was called");
    assert!(
        seen.native.iter().all(|n| *n == 0),
        "tools offered: {:?}",
        seen.native
    );
    assert_eq!(sentinel_audit_lines(&c), 0, "recall must not have run");
    // `tool_calls_made` lists what the model asked for; what ran leaves an audit line.
    let _ = r;
}

#[test]
fn a_closed_turn_without_native_tools_has_no_tool_text_either() {
    let (mut c, seen) = companion(false, false);
    closed_turn(&mut c);
    let seen = seen.lock().expect("lock");
    assert!(!seen.in_text.is_empty());
    assert!(
        seen.in_text.iter().all(|t| !t),
        "a tool list reached the prompt text"
    );
    drop(seen);
    // Control: an ordinary turn without native tools does carry the list in its text.
    let (mut open, open_seen) = companion(false, false);
    open.handle_message_streaming(QUESTION, |_| {});
    assert!(
        open_seen.lock().expect("lock").in_text.iter().any(|t| *t),
        "the needle finds a tool list"
    );
}

#[test]
fn the_next_turn_that_is_not_closed_is_offered_tools_again() {
    let (mut c, seen) = companion(true, false);
    closed_turn(&mut c);
    let before = seen.lock().expect("lock").native.len();
    assert_eq!(sentinel_audit_lines(&c), 0);
    c.handle_message_streaming(QUESTION, |_| {});
    let seen = seen.lock().expect("lock");
    assert!(
        seen.native[before..].iter().any(|n| *n > 0),
        "tools offered: {:?}",
        seen.native
    );
    // Control, on a companion of its own: the model's `recall` is run (and audited) in an open turn.
    let (mut open, _) = companion(true, false);
    open.handle_message_streaming(QUESTION, |_| {});
    assert!(
        sentinel_audit_lines(&open) > 0,
        "control: the same call runs in an open turn"
    );
}

#[test]
fn closed_without_outside_is_still_an_outside_turn() {
    let (mut c, seen) = companion(true, false);
    c.set_turn_closed(true);
    c.handle_message_streaming(QUESTION, |_| {});
    let seen = seen.lock().expect("lock");
    assert!(
        seen.native.iter().all(|n| *n == 0),
        "tools offered: {:?}",
        seen.native
    );
}

#[test]
fn the_router_is_not_consulted_in_a_closed_turn() {
    // A greeting is answered by the router without the model (its conversation layer). Its recipe
    // and tool branches sit behind the same call, so a turn that does not reach it reaches none.
    let (mut open, open_seen) = companion(true, true);
    let r = open.handle_message_streaming("hello", |_| {});
    assert!(
        r.without_model,
        "control: the router answers a greeting on its own"
    );
    assert!(open_seen.lock().expect("lock").native.is_empty());
    let (mut closed, closed_seen) = companion(true, true);
    closed.set_turn_closed(true);
    let r = closed.handle_message_streaming("hello", |_| {});
    assert!(!r.without_model, "the router answered a closed turn");
    assert!(
        !closed_seen.lock().expect("lock").native.is_empty(),
        "the model was asked"
    );
}

/// A tool the outside rule allows (`calculator`, `Safe`) that no turn offers, counting its runs.
struct ProbeCalc(Arc<std::sync::atomic::AtomicUsize>);

impl crate::tools::Tool for ProbeCalc {
    fn name(&self) -> &'static str {
        "probe_calc"
    }
    fn permission(&self) -> crate::tools::PermissionLevel {
        crate::tools::PermissionLevel::Safe
    }
    fn category(&self) -> &'static str {
        "calculator"
    }
    fn definition(&self) -> serde_json::Value {
        serde_json::json!({"type": "function", "function": {
            "name": "probe_calc", "description": "probe",
            "parameters": {"type": "object", "properties": {}}}})
    }
    fn execute(&self, _: &crate::tools::ToolContext, _: &serde_json::Value) -> String {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        "4".into()
    }
}

fn probing() -> (
    CompanionService,
    Arc<Mutex<Offered>>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let (mut c, seen) = asking_for("probe_calc", true, false);
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    c.registry.register(Box::new(ProbeCalc(runs.clone())));
    (c, seen, runs)
}

fn runs(n: &Arc<std::sync::atomic::AtomicUsize>) -> usize {
    n.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn a_disabled_tool_is_not_offered_even_as_a_skill_extra() {
    let (mut c, seen, n) = probing();
    c.config.tools.enabled = false;
    c.skill_extra_tools = vec!["probe_calc".into()];
    let reply = c.handle_message(QUESTION);
    assert!(seen.lock().unwrap().native.iter().all(|count| *count == 0));
    assert_eq!(runs(&n), 0);
    assert!(reply.tool_calls_made.is_empty());
}

#[test]
fn unoffered_calls_are_refused_in_open_and_closed_turns() {
    let (mut open, _, open_runs) = probing();
    open.set_turn_outside(true);
    let answer = open.handle_message_streaming(QUESTION, |_| {});
    assert_eq!(runs(&open_runs), 0);
    assert!(answer.tool_calls_made.is_empty());

    let (mut offered, _, offered_runs) = probing();
    offered.skill_extra_tools = vec!["probe_calc".into()];
    offered.set_turn_outside(true);
    offered.handle_message_streaming(QUESTION, |_| {});
    assert_eq!(runs(&offered_runs), 1, "an explicitly offered tool still runs");

    let (mut c, _, closed_runs) = probing();
    let r = closed_turn(&mut c);
    assert_eq!(runs(&closed_runs), 0, "a closed turn ran a tool");
    // `mark_closed` and the dropped call each hold alone: nothing is even attempted.
    assert!(
        r.tool_calls_made.is_empty(),
        "calls attempted: {:?}",
        r.tool_calls_made
    );
}

#[test]
fn mark_closed_alone_stops_a_call_that_reaches_the_registry() {
    // Run the registry the way the turn does after a call got through: only `mark_closed` stands.
    let (c, _, n) = probing();
    yantrik_companion_core::taint::begin_turn();
    yantrik_companion_core::taint::mark_closed("test");
    let ctx = crate::tools::ToolContext {
        db: &c.db,
        max_permission: crate::tools::PermissionLevel::Safe,
        registry_metadata: None,
        task_manager: None,
        incognito: false,
        agent_spawner: None,
    };
    let out = c
        .registry
        .execute(&ctx, "probe_calc", &serde_json::json!({}));
    yantrik_companion_core::taint::begin_turn();
    assert_eq!(runs(&n), 0, "ran: {out}");
}

#[test]
fn skill_extras_are_not_offered_in_a_closed_turn() {
    let (mut c, seen, n) = probing();
    c.skill_extra_tools = vec!["probe_calc".into()];
    closed_turn(&mut c);
    assert!(
        seen.lock().expect("lock").native.iter().all(|k| *k == 0),
        "tools offered: {:?}",
        seen.lock().expect("lock").native
    );
    assert_eq!(runs(&n), 0);
    // Control: the same extras are offered in an open turn.
    let (mut open, open_seen, _) = probing();
    open.skill_extra_tools = vec!["probe_calc".into()];
    open.handle_message_streaming(QUESTION, |_| {});
    assert!(
        open_seen
            .lock()
            .expect("lock")
            .native
            .iter()
            .any(|k| *k > 0),
        "control: extras are offered in an open turn"
    );
}

#[test]
fn a_closed_turn_is_marked_closed_whatever_else_holds() {
    // The turn's own state, read while the model is being asked: `mark_closed` is what sets it.
    let (mut c, seen, _) = probing();
    closed_turn(&mut c);
    let refused = seen.lock().expect("lock").refuses_calc.clone();
    assert!(
        !refused.is_empty() && refused.iter().all(|r| *r),
        "refused: {refused:?}"
    );
    // Control: an open outside turn does not refuse an allowed tool.
    let (mut open, open_seen, _) = probing();
    open.set_turn_outside(true);
    open.handle_message_streaming(QUESTION, |_| {});
    let refused = open_seen.lock().expect("lock").refuses_calc.clone();
    assert!(refused.iter().all(|r| !*r), "control refused: {refused:?}");
}
