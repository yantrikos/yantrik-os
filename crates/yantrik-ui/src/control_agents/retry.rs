//! Only the person's click can press a retry. A socket request can
//! raise a one-use question, even in Bypass. It cannot supply an answer.
use super::{agent_arg, caller, host, Action, AgentId, Caller, Host, Param, Value};
use crate::approvals::{self, Outcome};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use yantrik_harness::host::RetryControl;

const ACTION: &str = "retry_agent";
struct Card {
    id: String,
    agent: AgentId,
    args: Value,
}

static CARDS: OnceLock<Mutex<HashMap<String, Card>>> = OnceLock::new();

pub(super) fn spec() -> Action {
    Action::new(
        ACTION,
        "Ask once on the person's desktop to try a stopped Pi turn again. Only a personal confirmation can start it.",
    )
    .risk("standard")
    .arg(Param::text("agent").describe("The stopped agent, e.g. pi:main"))
}

fn available() -> bool {
    !crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on()
}

pub(crate) fn press(host: &Host, key: &str, control: RetryControl) -> Result<(), String> {
    if !available() {
        return Err("That retry is no longer available.".into());
    }
    host.press_retry(key, control)
}

pub(super) fn ask(args: &Value) -> Result<Value, String> {
    if !available() || !matches!(caller()?, Caller::NoAgent) || crate::shell_view::asked_by_mind() {
        return Err("Only you can ask to try again on your desktop.".into());
    }
    let agent = agent_arg(args)?;
    ask_for(host()?, agent)
}

pub(super) fn ask_for(host: &Host, agent: AgentId) -> Result<Value, String> {
    let offer = host
        .retry_offers()
        .into_iter()
        .find(|o| o.agent == agent)
        .ok_or("That retry is no longer available.")?;
    let key = offer.key();
    let mut cards = CARDS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if cards.contains_key(&key) {
        return Err("A question about this retry is already open.".into());
    }
    let args = json!({"agent":agent.0,"retry":key,"request":yantrik_harness::random_hex(16)?});
    let purpose = format!(
        "Try again with {agent}? Pi stopped before it started any action. Pi will receive the saved message again."
    );
    let card = approvals::request_worded(
        "Desktop control",
        approvals::Verified {
            line: "a request through desktop controls".into(),
            raised_by_desktop: true,
            ..Default::default()
        },
        approvals::Asked {
            app: "shell",
            action: ACTION,
            grade: "sensitive",
            purpose: &purpose,
            published: &purpose,
            target: "",
            explained: "",
        },
        args.clone(),
        approvals::Wording {
            confirm: "Try again".into(),
            decline: "Leave stopped".into(),
            asker: "Asked through desktop controls".into(),
            once_only: true,
        },
    )?;
    cards.insert(
        key,
        Card {
            id: card.id.clone(),
            agent,
            args,
        },
    );
    Ok(json!({"status":"pending","id":card.id}))
}

/// Called from the existing Agents sweep. There is no card watcher thread.
/// Never trust a cached outcome: spend the exact grant and check the fence
/// again under the host lock. The pointer and any other card race for one press.
pub(crate) fn settle(host: &Host, offers: &HashMap<AgentId, String>) {
    let Some(cards) = CARDS.get() else { return };
    let mut cards = cards.lock().unwrap_or_else(|e| e.into_inner());
    cards.retain(|key, c| {
        if !available() || offers.get(&c.agent) != Some(key) || crate::never_ask::refusal().is_some() {
            let _ = approvals::deny(&c.id);
            return false;
        }
        let Some((outcome, _)) = approvals::outcome(&c.id) else {
            return true;
        };
        if outcome == Outcome::Allowed && approvals::consume(&c.id, "shell", ACTION, &c.args).is_ok() {
            let _ = press(host, key, RetryControl::Card);
        }
        false
    });
}
