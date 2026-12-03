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
}

/// Records the tools of each call, and on its first call of a turn asks for `recall`.
struct Scripted {
    seen: Arc<Mutex<Offered>>,
    needle: String,
    calls: Mutex<usize>,
}

impl Scripted {
    fn record(&self, messages: &[ChatMessage], tools: Option<&[serde_json::Value]>) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.native.push(tools.map_or(0, <[_]>::len));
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
                name: "recall".into(),
                arguments: serde_json::from_str(&arguments).unwrap_or_default(),
            }];
            r.api_tool_calls = vec![ApiToolCall {
                id: "call_1".into(),
                call_type: "function".into(),
                function: ApiToolCallFunction {
                    name: "recall".into(),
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
