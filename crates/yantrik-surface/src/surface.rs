//! A surface for a process with no UI thread: a service, an adapter, a tool.

use std::sync::Arc;

use serde_json::Value;
use yantrik_ipc_contracts::control_surface::{Action, View};
use yantrik_ipc_contracts::email::ServiceError;
use yantrik_ipc_transport::gate::Authority;
use yantrik_ipc_transport::server::{PeerCred, RpcServer, ServiceHandler};

use crate::call::{next_action_id, refusal, service_id_for, ActCall, NO_SUCH_METHOD};
use crate::context::{AgentTokenScope, Caller, CallerScope, LaterScope};
use crate::private::{finish_later_published, recheck_private, recheck_refusal, Hold, ReplyTo};
use crate::registry::{Registry, SharedDescriber, SharedHandler};

/// One surface — what it reports, what it can be asked to do — answering `app.describe`,
/// `app.act` and `app.explain` on whatever thread the request arrives on.
///
/// Build it with [`Surface::new`], [`Surface::describe`] and [`Surface::action`], then either
/// [`Surface::serve`] it on its own socket, or hold it inside a service's own
/// `ServiceHandler` and hand it the two methods with [`Surface::answer`]. Either way a call meets
/// exactly what a call to an app window meets — the ceiling, the grant, the mode, the argument
/// checks, the revision guard — in the same order and the same words, because it is the same
/// dispatch ([`Registry::act`]).
pub struct Surface {
    service_id: String,
    registry: Registry<SharedDescriber, SharedHandler>,
}

impl Surface {
    /// A surface publishing as `app_id`, on the socket `app-<app_id>.sock` unless
    /// [`Surface::socket_name`] says otherwise.
    pub fn new(app_id: &str) -> Surface {
        Surface { service_id: service_id_for(app_id), registry: Registry::new(app_id) }
    }

    /// The socket this surface answers on is `<name>.sock` — for a service, its own name
    /// (`weather`), which it already serves its other methods on. Also the prefix of every
    /// `action_id` it hands out (`weather#12`).
    pub fn socket_name(mut self, name: &str) -> Surface {
        self.service_id = name.to_string();
        self
    }

    /// What this surface reports when asked. Keep it cheap: it runs on every `describe`, and
    /// around every `act`.
    pub fn describe(mut self, f: impl Fn() -> View + Send + Sync + 'static) -> Surface {
        self.registry.set_describe(Box::new(f));
        self
    }

    /// One thing this surface can be asked to do. `f` gets the arguments, checked against `spec`
    /// and with its defaults filled in; its `Err` is the caller's refusal, word for word.
    pub fn action(
        mut self,
        spec: Action,
        f: impl Fn(&Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Surface {
        self.registry.add(spec, Box::new(f));
        self
    }

    /// The id this surface publishes.
    pub fn app_id(&self) -> &str {
        self.registry.app_id()
    }

    /// The table underneath: grades, regrades, the live view, the declarations' problems.
    pub fn registry(&self) -> &Registry<SharedDescriber, SharedHandler> {
        &self.registry
    }

    /// Where [`Surface::serve`] binds.
    pub fn address(&self) -> String {
        RpcServer::default_address(&self.service_id)
    }

    /// The reply to `app.describe`.
    pub fn describe_json(&self) -> Value {
        self.registry.describe()
    }

    /// Answer `app.describe`, `app.act` or `app.explain`; `None` for any other method, so a
    /// service can go on answering its own:
    ///
    /// ```rust,ignore
    /// fn handle_from(&self, method: &str, params: Value, peer: Option<PeerCred>) -> Result<Value, ServiceError> {
    ///     if let Some(answer) = self.surface.answer(method, &params, peer) {
    ///         return answer;
    ///     }
    ///     match method { "weather.current" => …, _ => … }
    /// }
    /// ```
    ///
    /// `app.act` reads the ceiling and the mode from the files the shell writes, per call,
    /// because a person can change either while this runs.
    pub fn answer(
        &self,
        method: &str,
        params: &Value,
        peer: Option<PeerCred>,
    ) -> Option<Result<Value, ServiceError>> {
        if !matches!(method, "app.describe" | "app.act" | "app.explain") {
            return None;
        }
        Some(crate::lock::answer(
            self.app_id(), method, params, peer,
            || Ok(self.registry.locked_description()),
            || self.dispatch(method, params, peer),
        ))
    }

    fn dispatch(&self, method: &str, params: &Value, peer: Option<PeerCred>) -> Result<Value, ServiceError> {
        match method {
            "app.describe" => {
                // Handlers that care who is asking read `caller()` inside describe as well.
                let _scope = CallerScope::enter(peer.map(Caller::from));
                // Private mode read for this call, here on the worker, and again once the
                // answer is built (`crate::private`).
                let private = yantrik_ipc_transport::privacy::is_private();
                let mut answer = self.registry.describe_in(private);
                let to = ReplyTo { pid: peer.map(|p| p.pid), surface: self.registry.app_id() };
                recheck_private(private, to, &mut answer, || Some(self.registry.published(true)));
                Ok(answer)
            }
            "app.act" => self.act(params, peer, Authority::now()),
            _ => self.explain(params),
        }
    }

    /// The reply to `app.explain` (#137): `{action, args}` → `{app, action, explanation}` — the
    /// sentence this surface says about ONE call of one of its actions, with that call's own
    /// arguments, which an approval card shows under the argument box, after the action's
    /// purpose and its arguments.
    ///
    /// Reading, not acting: no ceiling, no mode, no grant, no reach — it changes nothing and
    /// spends nothing, so it needs none of what `act` holds a call to. An action that declared no
    /// explainer is refused with a sentence saying so (`-32602`, an answer and not a transport
    /// failure), which is what tells an asker to draw no line rather than retry.
    pub fn explain(&self, params: &Value) -> Result<Value, ServiceError> {
        let action = params["action"].as_str().unwrap_or("").trim();
        if action.is_empty() {
            return Err(refusal("app.explain needs a non-empty `action`".into()));
        }
        let args = params.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
        let explanation = self.registry.explain(action, &args).map_err(refusal)?;
        Ok(serde_json::json!({
            "app": self.registry.app_id(),
            "action": action,
            "explanation": explanation,
        }))
    }

    /// `app.act` under `authority` — the ceiling and the mode as the caller read them, which for
    /// the socket is [`Authority::now`] and for a test is whatever it pins.
    ///
    /// The steps a window's dispatch takes, in its order: the call read (and its agent token
    /// lifted off the arguments, and the reach that token carries read); any grant spent — once
    /// the action, the reach, the arguments and the ceiling have passed, and against the
    /// arguments as sent; then the reach ([`Registry::within_reach`]) and [`Registry::act`] —
    /// unknown action, arguments, ceiling, mode, revision guard, the arguments converted to their
    /// declared types, handler, view — with the caller and the token installed for the handler;
    /// then any answer the handler left for later.
    pub fn act(
        &self,
        params: &Value,
        peer: Option<PeerCred>,
        mut authority: Authority,
    ) -> Result<Value, ServiceError> {
        let call = ActCall::parse(params)?;
        let who = peer.map(Caller::from);
        // Private mode first: while it is on, no agent acts at all.
        call.require_not_private(who)?;
        // A mind account's call acts only as a live agent (#411), before anything else.
        call.require_standing(self.registry.app_id(), who)?;
        let held = call.held()?;
        let reach = held.reach.clone();
        // An agent answering a turn from the person's phone asks above what its reach says,
        // whatever the mode (design/channels-2026-09-29.md).
        authority.held_by(&held);
        let action_id = next_action_id(&self.service_id);
        // Before a grant is spent: the action, the agent's reach, the arguments as sent.
        call.spend_grant(&mut authority, self.registry.app_id(), who, || {
            self.registry
                .within_reach(reach.as_ref(), &call.action, &call.args)
                .and_then(|()| self.registry.check_call(&call.action, &call.args))
                .map_err(refusal)
        })?;
        call.log(&action_id, &authority, who);

        let ActCall { action, args, agent_token, expect_revision, .. } = call;
        // What the reply may carry of the app: the private view while the person is private, and
        // the action's own answer only for a caller the kernel vouches for (`Hold`).
        let private = yantrik_ipc_transport::privacy::is_private();
        let to = ReplyTo { pid: peer.map(|p| p.pid), surface: self.registry.app_id() };
        let hold = Hold::for_caller(private, to);
        let (answer, later) = {
            let _caller = CallerScope::enter(who);
            let _token = AgentTokenScope::enter(agent_token);
            let later = LaterScope::enter();
            let answer = self.registry.within_reach(reach.as_ref(), &action, &args).and_then(|()| {
                let expect = expect_revision.as_deref();
                self.registry.act_in(&action, &args, expect, &action_id, &authority, hold)
            });
            (answer, later.take())
        };
        let mut envelope = answer.map_err(|why| refusal(recheck_refusal(private, to, why)))?;
        recheck_private(private, to, &mut envelope, || Some(self.registry.published(true)));
        match later {
            Some(work) => {
                finish_later_published(envelope, work, to, |private| Some(self.registry.published(private)))
            }
            None => Ok(envelope),
        }
    }

    /// Bind this surface's socket and answer on it until the process ends.
    ///
    /// Blocks. Two workers, so a caller waiting on an answer finished later
    /// ([`crate::answer_later`]) steps its worker aside and the other keeps serving everyone else.
    pub fn serve(self) -> std::io::Result<()> {
        let address = self.address();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        tracing::info!(
            app = %self.app_id(),
            action_count = self.registry.action_count(),
            "Surface listening (app.describe / app.act)"
        );
        runtime.block_on(RpcServer::new(&address).serve(Arc::new(self)))
    }
}

impl ServiceHandler for Surface {
    fn service_id(&self) -> &str {
        &self.service_id
    }

    fn handle(&self, method: &str, params: Value) -> Result<Value, ServiceError> {
        self.handle_from(method, params, None)
    }

    fn handle_from(
        &self,
        method: &str,
        params: Value,
        peer: Option<PeerCred>,
    ) -> Result<Value, ServiceError> {
        self.answer(method, &params, peer).unwrap_or_else(|| {
            Err(ServiceError {
                code: NO_SUCH_METHOD,
                message: format!("unknown method `{method}`; this app serves app.describe, app.act"),
            })
        })
    }
}
