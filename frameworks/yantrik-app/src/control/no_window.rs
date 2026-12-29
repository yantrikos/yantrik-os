//! Answering an action on the thread that serves the connection (#2128).
//!
//! The memory server asks `memory_validate` before each turn of a mind and waits 250 ms. The answer
//! needs the harness host (behind its own lock), the grants file and the caller the kernel named;
//! a window owns none of them, but the action used to run on the drawing thread like every other
//! and waited for whatever was being drawn.
//!
//! What may skip that wait is decided in one place, `yantrik_surface::NO_WINDOW_ACTIONS`, and only
//! for a `stateless`, `safe` action that asked ([`yantrik_ipc_contracts::control_surface::Action::no_window`]).
//! Such an action is kept in a second registry beside the window's, with a handler that is `Send`
//! and `Sync`; every check the dispatch makes before it is the same call to the same function
//! (`app.act` in the parent), and the registry's own `act_in` makes the rest — the state rule,
//! the arguments, the ceiling and the mode — in the order it always did.
//!
//! The caller is the connection's own. The drawing thread reads it from a thread-local the hop
//! sets; here the same scope is entered on this thread for this call and left when it ends, so a
//! call can never read another's.

use serde_json::Value;
use yantrik_ipc_transport::gate::Authority;
use yantrik_ipc_transport::reach::Reach;
use yantrik_surface::{AgentTokenScope, Caller, CallerScope, Hold, Registry, View};

use crate::control::GrantedScope;

/// Everything the registry's `act_in` needs beyond the registry itself, as the dispatch gathered it.
pub(super) struct Call {
    pub who: Option<Caller>,
    pub reach: Option<Reach>,
    pub action: String,
    pub args: Value,
    pub agent_token: Option<String>,
    pub grant: Option<String>,
    pub expect_revision: Option<String>,
    pub action_id: String,
    pub authority: Authority,
    pub hold: Hold,
}

/// The one body of an `app.act` after its checks, run on whichever thread holds `reg`: the drawing
/// thread's registry or the off-window one. The reach is held to on the grade `reg` publishes now,
/// and then `act_in` runs.
pub(super) fn act_in<D, H>(reg: &Registry<D, H>, call: Call) -> Result<Value, String>
where
    D: ?Sized + Fn() -> View,
    H: ?Sized + Fn(&Value) -> Result<Value, String>,
{
    let Call { reach, action, args, agent_token, grant, expect_revision, action_id, authority, hold, .. } = call;
    let _agent = AgentTokenScope::enter(agent_token);
    // So a handler can tell the act a person just allowed from any other: see `call_was_granted`.
    let (_granted, _card) =
        (GrantedScope::enter(authority.granted), crate::grant_id::Scope::enter(grant.filter(|_| authority.granted)));
    reg.within_reach(reach.as_ref(), &action, &args)
        .and_then(|()| reg.act_in(&action, &args, expect_revision.as_deref(), &action_id, &authority, hold))
}

/// [`act_in`] on this thread, as the caller of this connection and no other.
pub(super) fn act_here<D, H>(reg: &Registry<D, H>, call: Call) -> Result<Value, String>
where
    D: ?Sized + Fn() -> View,
    H: ?Sized + Fn(&Value) -> Result<Value, String>,
{
    let _caller = CallerScope::enter(call.who);
    act_in(reg, call)
}
