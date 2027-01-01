//! Was this pressed? The answer is in the token of the call being judged, and nowhere else.
//!
//! The host gives a turn a token for how it was asked (`yantrik_harness::host::keys`), so a call
//! that comes late, from a helper or out of a queue, is judged by its own request and never by the
//! turn that is open when it arrives. Press evidence is not a speech-confidence flag or a reusable
//! approval. Lost evidence tightens the rule.
use yantrik_harness::host::Bearer;
use yantrik_ipc_contracts::action_kind::ActionKind;
use yantrik_ipc_transport::gate;
use yantrik_talk::{Effect, Origin};

use crate::agents::AgentId;
use crate::control_agents::Caller;
use crate::mind_mode::Decision;

pub(crate) fn needs_card(origin: Origin, kind: Option<ActionKind>) -> bool {
    origin.requires_press(match kind {
        Some(ActionKind::Read) => Effect::Read,
        Some(ActionKind::Make | ActionKind::Change) => Effect::Change,
        Some(ActionKind::Delete) => Effect::Delete,
        Some(ActionKind::Send) => Effect::Send,
        None => Effect::Unknown,
    })
}

/// How the call being dispatched was asked. With no token it is a program's, or the person's own
/// `yos`. A token that is not believed brings no evidence.
pub(crate) fn of_the_call() -> Origin {
    match crate::control_agent_terminal::bearer() {
        None => Origin::Program,
        Some(bearer) => bearer.map(|b| b.origin).unwrap_or_default(),
    }
}

/// Whether the request behind the call was really said aloud. `heard` is also what nobody can vouch
/// for, and a card says so in other words.
pub(crate) fn said_aloud() -> bool {
    matches!(crate::control_agent_terminal::bearer(), Some(Ok(Bearer { voice: true, .. })))
}

/// How work is asked that `caller` hands over in the call being dispatched: as its own request was.
pub(crate) fn handed_by(caller: &Caller) -> Origin {
    match caller {
        Caller::NoAgent => Origin::Program,
        Caller::Agent(me) => match crate::control_agent_terminal::bearer() {
            Some(Ok(bearer)) if bearer.agent == *me => bearer.origin,
            _ => Origin::default(),
        },
    }
}

/// A retired token acts for what it was given for. It begins nothing new: no helper, no recipe.
pub(crate) fn refuse_retired() -> Result<(), String> {
    match crate::control_agent_terminal::bearer() {
        Some(Ok(Bearer { retired: true, .. })) => {
            Err("the request this call was made for has ended and another has begun, so it starts nothing new. Nothing was started.".into())
        }
        _ => Ok(()),
    }
}

/// `caller` starts a recipe in the call being dispatched. A recipe's agents begin later, with no call
/// to read it from, so how it was asked is kept with the tokens'. The strictest is, for each agent.
pub(crate) fn note_recipe(caller: &Caller) -> Result<(), String> {
    match caller {
        Caller::NoAgent => Ok(()),
        Caller::Agent(me) => crate::asked_kept::shell().keep_recipe(&me.0, handed_by(caller)),
    }
}

/// How the work of a recipe is asked: `asked_by`, the agent that started it, or none.
pub(crate) fn of_recipe(asked_by: Option<&AgentId>) -> Origin {
    match asked_by {
        None => Origin::Program,
        Some(agent) => crate::asked_kept::shell().of_recipes(&agent.0),
    }
}

/// What the mode decided, held to how the call was asked. A refusal always stands. What a heard
/// request changes needs the press of a card; from a phone only a read that asks nobody runs.
pub(crate) fn hold(decision: Decision, origin: Origin, kind: Option<ActionKind>, app: &str, action: &str) -> Decision {
    match decision {
        Decision::Refuse { .. } => decision,
        Decision::Run { .. } if origin == Origin::Phone && gate::reads_for_a_phone(app, action, kind) => decision,
        _ if origin == Origin::Phone => Decision::Refuse { why: gate::only_reads_from_a_phone(&format!("{app}.{action}")) },
        Decision::Run { .. } if needs_card(origin, kind) => Decision::Ask,
        _ => decision,
    }
}

#[cfg(test)]
#[path = "talk_request_tests.rs"]
pub(crate) mod tests;
