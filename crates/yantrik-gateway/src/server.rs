//! The listener and the two routes. One thread per connection; a connection is one request.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use yantrik_ml::model_caps::ModelCaps;

use crate::body;
use crate::http::{self, error_body, write_json, Request};
use crate::log::{Call, CallLog};
use crate::policy::{self, Decision, Refusal, Sharing, Target};
use crate::route;
use crate::tokens::{Grant, Tokens};
use crate::quiet::SendWatch;
use crate::upstream::Upstream;

pub use crate::usage::usage;

/// One model the gateway can route to. No key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelInfo {
    /// `<account>/<model>`.
    pub id: String,
    pub account: String,
    pub name: String,
    pub caps: ModelCaps,
    /// On this machine or the local network.
    pub local: bool,
    /// This model passes what it is sent on elsewhere ([`Target::forwards`]).
    pub forwards: bool,
    /// What the person chose for this account and private context ([`Sharing`]).
    pub sharing: Sharing,
    /// A forwarding model the person was not asked about ([`Target::unasked`]).
    pub unasked: bool,
}

impl ModelInfo {
    /// What is sent to it stays at home ([`Target::at_home`]).
    pub fn at_home(&self) -> bool {
        self.local && !self.forwards
    }
}

/// Scoped to one gateway request. Drop on interruption. Call only on delivery.
pub type ModelCall = (String, Box<dyn FnOnce()>);

/// Borrowed for the duration of a single live provider refusal. No
/// credential, request body or provider-supplied message reaches the UI.
pub struct ProviderOffer<'a> {
    pub cancel: &'a Arc<dyn Fn() + Send + Sync>,
    pub line: &'a str,
    pub shorten: bool,
    pub send_window: std::ops::Range<Instant>,
    pub connected: &'a dyn Fn() -> bool,
}

/// What the gateway asks the OS: its models, an account's key and address at the moment of a
/// call, and whether Private mode is on. Implemented by the shell (`crates/yantrik-ui/src/gateway`).
pub trait Accounts: Send + Sync {
    /// None for an unowned call. Only a local press can yield Some(true).
    fn provider_retry(&self, _offer: ProviderOffer<'_>) -> Option<bool> {
        None
    }

    /// Whether a person is there to press Try again for a cut answer. A gateway without one lets a
    /// harness's own second ask through, as it always has.
    fn asks_after_a_cut(&self) -> bool {
        false
    }
    /// A call has been quiet for its threshold: the turn's own line says so and counts, with Stop
    /// and, when `can_retry`, Try again. The line goes away when the returned guard is dropped (bytes
    /// came again, or the call ended). `None` when there is no such turn.
    fn quiet_line(&self, _quiet: crate::quiet::QuietCall) -> Option<Box<dyn Send>> {
        None
    }
    /// The run and attempt of the turn the call behind `cancel` belongs to: a cut belongs to one.
    fn turn_of(&self, _cancel: Option<&Arc<dyn Fn() + Send + Sync>>) -> Option<(u64, u32)> {
        None
    }
    /// The answer of the call behind `cancel` was cut after text or a tool call (or the person pressed
    /// Try again on it while it was quiet: `pressed`). The host ends the turn there and, when it took
    /// no action, offers a new attempt from the person's message; the gateway holds and replays nothing.
    /// `true` only when this call was the turn's own and the turn ended: a helper's cut ends nothing.
    fn answer_cut(&self, _cancel: &Arc<dyn Fn() + Send + Sync>, _pressed: bool) -> bool {
        false
    }
    /// The call behind `cancel` carries a tool's result after the person's message: the run acted,
    /// whatever the tool was, and is never offered Try again.
    fn note_tool_result(&self, _cancel: &Arc<dyn Fn() + Send + Sync>) {}
    fn model_call(&self, _harness: &str, _user: Option<&str>, _cancel: Arc<dyn Fn() + Send + Sync>) -> Result<Option<ModelCall>, Refusal> {
        Ok(None)
    }
    /// [`Accounts::model_call`] for a harness that says which run a request belongs to (Hermes, by
    /// `X-Yantrik-Run`). `run` is the turn of a label that held: that run is in flight, or was cut,
    /// under this harness. With a `run` the call is that run's own, whatever its text. Without one, a
    /// call that can be tied to a run that has already sent a labelled request is a helper's, never
    /// the turn's own by its words; any other is judged by the person's words, as for Pi.
    fn model_call_labelled(
        &self,
        harness: &str,
        user: Option<&str>,
        _run: Option<u64>,
        cancel: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<ModelCall>, Refusal> {
        self.model_call(harness, user, cancel)
    }
    /// The turn's own words, for the call behind `cancel`, to tell where a labelled request's goal is:
    /// true for a user message that ends with them. `None` when the host does not know the call.
    fn goal_words(&self, _cancel: &Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn Fn(&str) -> bool + Send>> {
        None
    }
    /// Whether the harness has this run in flight now: a label of a run that is not is not believed.
    fn run_in_flight(&self, _harness: &str, _run: u64) -> bool {
        false
    }

    fn models(&self) -> Vec<ModelInfo>;

    /// A model explicitly reported its context limit. No request text leaves the gateway.
    fn learn_context(&self, _account: &str, _model: &str, _tokens: u64) {}
    /// An account's refusal said how many tokens a minute it takes.
    fn learn_minute(&self, _account: &str, _model: &str, _tokens: u64) {}
    /// The window the catalogue or the account itself states for this model: never a learned
    /// size. A size learned from a reply far under it is refused ([`crate::context`]).
    fn stated_context(&self, _account: &str, _model: &str) -> Option<u64> {
        None
    }
    /// The account and its key for this model. `Err` is a refusal the harness is shown (unknown
    /// account, key missing, vault locked).
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal>;
    fn private_mode(&self) -> bool;
    /// The account whose own search the shell may use, and its key (#2121): one the person shares with, that has a search we use
    /// (Groq's), and whose key is within reach. The gateway adds the day's room. A refusal says why not.
    fn search_account(&self) -> Result<Target, Refusal> {
        Err(Refusal::new(404, "no_search_account", "No account of yours does a search for this desktop."))
    }
    /// Every account whose search the shell may use, in no order that matters: the gateway puts the free ones before the ones that cost
    /// money (#2121, step 2). Each is a target or why not. By default the one [`Self::search_account`] gives.
    fn search_accounts(&self) -> Vec<Result<Target, Refusal>> {
        vec![self.search_account()]
    }
    /// What the person said to the question of a search that costs money at this account (kept with the account).
    fn search_consent(&self, _account: &str) -> crate::account_search_price::Consent {
        crate::account_search_price::Consent::Unasked
    }
    /// What this account's model takes in one request ([`crate::fit`]). Unknown unless an
    /// implementation says: a request is then sent as it is.
    fn room(&self, _account: &str, _model: &str) -> crate::fit::Room {
        crate::fit::Room::default()
    }
    /// What this model's account allows a day (tokens and requests, and where the day ends), from
    /// the limits its tier publishes ([`crate::budget`]). Nothing unless an implementation says.
    fn daily(&self, _account: &str, _model: &str) -> crate::budget::Daily {
        crate::budget::Daily::default()
    }
    /// Whether the person may be offered this account as a way on when a day is spent: false for a
    /// free tier whose limit cannot carry a conversation
    /// (`yantrik_ml::provider::pool::tiers::FreeTier::is_usable`, the one rule). True unless an
    /// implementation says otherwise.
    fn offered(&self, _account: &str) -> bool {
        true
    }
    /// The effort the person picked for this harness and model, applied when a request names
    /// none: so a harness that never reads the turn's options still thinks as hard as was picked.
    fn effort_for(&self, _harness: &str, _model: &str) -> Option<yantrik_ml::model_caps::Effort> {
        None
    }
    /// The model [`crate::PICKED`] means for this harness, `<account>/<model>`. The refusal says,
    /// in a sentence the person can act on, why there is none: nothing picked or usable, or a pick
    /// that has gone with no default to use instead.
    fn picked_model(&self, _harness: &str) -> Result<String, Refusal> {
        Err(no_pick())
    }
    /// What the person themselves picked for this harness: the stored pick for it and the default pick, `<account>/<model>`, and nothing
    /// else: never the first model usable when nothing is picked, or when the pick is too small ([`Self::picked_model`] may give that).
    /// A model that searches by itself is sent only when it is one of these (#2121).
    fn picked_by_person(&self, _harness: &str) -> Vec<String> {
        Vec::new()
    }
    /// The address of this account as the person set it, without its key: what kind of account it is is known by it.
    fn address(&self, _account: &str) -> Option<String> {
        None
    }
    /// The private lane, `<account>/<model>`: the model on this machine or network that a call
    /// carrying private context goes to when the person keeps it on this computer for the account
    /// the call names. `None` when none is set up.
    fn private_lane(&self) -> Option<String> {
        None
    }
    /// Whether a call whose account is down (unreachable, timed out, or a 5xx before the first
    /// byte) may be answered by [`Self::private_lane`] instead: the person's setting "When my
    /// account or the network is down, answer from my private model". Read at each call, and
    /// again before the second send. Off unless an implementation says otherwise.
    fn fall_to_lane(&self) -> bool {
        false
    }
    /// Whether this harness's person asked for a spent day to be switched past by itself ("Do this
    /// automatically next time"). Only between accounts that are both off this computer; every
    /// other switch is asked on the card. On unless an implementation says otherwise, so a gateway
    /// with nobody to ask carries on as it always has.
    fn auto_switch(&self, _harness: &str) -> bool {
        true
    }
    /// Whether a person is there to be asked where to carry on (the desktop is). A gateway without
    /// one refuses a spent day at once instead of holding the call.
    fn asks_the_person(&self) -> bool {
        false
    }
}

pub struct Gateway {
    pub tokens: Arc<Tokens>,
    pub accounts: Arc<dyn Accounts>,
    pub upstream: Arc<dyn Upstream>,
    pub log: Arc<CallLog>,
    /// Accounts whose server answered 400 to the template thinking switch (`chat_template_kwargs`).
    /// A `custom` account is any endpoint the person typed, so a hosted service serving a Qwen3 can
    /// sit behind one; it is asked once more without the switch, and never sent it again this session.
    pub template_refused: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Sampling parameters ([`body::DROPPABLE`]) a model's provider answered 400 to, by
    /// `<account>/<model>`: "`temperature` is deprecated for this model". The call goes again
    /// without it, once, and later calls to that model are sent none: kept in a file ([`crate::refused_store`]) so a restart does not ask again. An Anthropic account is never sent sampling at all ([`body::known_refused`]).
    pub params_refused: Arc<crate::refused_store::Remembered>,
    /// Which accounts are known to be down ([`crate::health`]): a call for one that may fall goes
    /// straight to the private lane.
    pub health: Arc<crate::health::Health>,
    /// Accounts held for what the person asks after an asked call met a 429 ([`crate::hold`]).
    pub holds: Arc<crate::hold::Holds>,
    /// The beginning of each harness's last request, for a model at home to read ahead ([`crate::ahead`]).
    pub ahead: Arc<crate::ahead::Ahead>,
}

/// The most connections served at once. The mind account can reach this port (its kernel loopback
/// set opens it), and a thread per connection with no bound would let it, or anything else on this
/// machine, grow the shell until it falls over. One past this is closed unread.
pub const MAX_CONNECTIONS: usize = 64;

/// How long a request may take to arrive, head and body, however slowly it drips in.
pub const REQUEST_DEADLINE: Duration = Duration::from_secs(60);

/// A connection being served, counted until it ends.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether a request's `Host` names this machine's loopback: what a harness sends. A web page that
/// rebinds its own name to 127.0.0.1 still sends its own name, and is refused.
pub fn loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let name = match h.strip_prefix('[') {
        Some(inside) => inside.split(']').next().unwrap_or(""),
        None => match h.rsplit_once(':') {
            Some((name, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => name,
            _ => h.as_str(),
        },
    };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

/// Bind the gateway's address. Anything but a loopback address is refused: the gateway adds the
/// person's keys to what it forwards, and nothing off this machine may ask it to.
pub fn bind(addr: &str) -> Result<TcpListener, String> {
    let parsed: SocketAddr = addr.parse().map_err(|_| format!("{addr} is not an address"))?;
    if !parsed.ip().is_loopback() {
        return Err(format!("the model gateway listens on loopback only, not {addr}"));
    }
    TcpListener::bind(parsed).map_err(|e| format!("could not listen on {addr}: {e}"))
}

impl Gateway {
    /// Serve until the listener fails. Each connection on a thread of its own.
    pub fn serve(self: Arc<Self>, listener: TcpListener) {
        let open = Arc::new(AtomicUsize::new(0));
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                open.fetch_sub(1, Ordering::SeqCst);
                drop(stream);
                continue;
            }
            let slot = Slot(open.clone());
            let me = self.clone();
            let _ = std::thread::Builder::new().name("gateway-conn".into()).spawn(move || {
                let _slot = slot;
                me.handle(stream)
            });
        }
    }

    pub fn handle(&self, stream: TcpStream) {
        self.handle_within(stream, REQUEST_DEADLINE)
    }

    /// [`Self::handle`], with the time the request has to arrive.
    pub fn handle_within(&self, mut stream: TcpStream, deadline: Duration) {
        // Loopback only, whatever the socket was bound to.
        if !stream.peer_addr().is_ok_and(|p| p.ip().is_loopback()) {
            return;
        }
        let Some(_scope) = self.register_call(&stream) else { return };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30).min(deadline)));
        let read = http::read_request(http::Deadline { inner: &mut stream, until: Instant::now() + deadline });
        let req = match read {
            Ok(r) => r,
            Err((status, why)) => {
                let told = write_json(&mut stream, status, &error_body("bad_request", why));
                return http::hang_up(&mut stream, told.is_ok());
            }
        };
        let _ = stream.set_read_timeout(None);
        self.respond(&req, &mut stream);
    }

    /// Answer one request into `out`. Split from the socket so it is tested without one.
    pub fn respond(&self, req: &Request, out: &mut impl Write) {
        // A browser page on this machine can reach loopback; no web page has any business here.
        if req.header("origin").is_some() {
            let _ = write_json(out, 403, &error_body("origin_refused", "The model gateway does not answer web pages."));
            return;
        }
        // A page that rebound its own name to 127.0.0.1 still names itself in Host.
        if req.header("host").is_some_and(|h| !loopback_host(h)) {
            let _ = write_json(out, 403, &error_body("host_refused", "The model gateway answers 127.0.0.1 and localhost only."));
            return;
        }
        let Some(grant) = req.bearer().and_then(|t| self.tokens.verify(t)) else {
            let _ = write_json(
                out,
                401,
                &error_body("invalid_token", "This needs the token the desktop gave this mind (Settings → Minds → Use Yantrik models)."),
            );
            return;
        };
        let path = req.path.split('?').next().unwrap_or("");
        match (req.method.as_str(), path) {
            ("GET", "/v1/models") => {
                let _ = write_json(out, 200, &self.models_for(&grant));
            }
            ("POST", "/v1/chat/completions") => self.chat(&grant, req, out),
            // The shell's own search through the account (#2121): a mind's token is refused inside.
            ("POST", "/v1/search") => self.search(&grant, req, out),
            // Which harness this token is (E.SOCK2). The Mind asks it of a token it is offered
            // before it saves it, and takes only its own: a process running as the person could
            // otherwise hand the Mind that process's token, and the Mind's calls would then run
            // under another harness's grant and pick. It names only the holder's own harness,
            // which the holder of the token already is.
            ("GET", "/v1/whoami") => {
                let _ = write_json(out, 200, &serde_json::json!({ "harness": grant.harness }));
            }
            (_, "/v1/models") | (_, "/v1/chat/completions") | (_, "/v1/whoami") | (_, "/v1/search") => {
                let _ = write_json(out, 405, &error_body("method_not_allowed", "Not with that method."));
            }
            _ => {
                let _ = write_json(out, 404, &error_body("not_found", "The gateway serves /v1/models, /v1/chat/completions and /v1/whoami."));
            }
        }
    }

    /// The models this harness may use, in OpenAI's shape, with what each can do beside it.
    pub fn models_for(&self, grant: &Grant) -> Value {
        if self.accounts.private_mode() {
            return json!({"object":"list", "data":[]});
        }
        let mut data: Vec<Value> = vec![json!({
            "id": crate::PICKED,
            "object": "model",
            "owned_by": "yantrik",
            "yantrik": { "name": "The model picked in the ask bar", "picked": self.accounts.picked_model(&grant.harness).ok() },
        })];
        // A model that searches by itself is offered only when the person picked it: a mind that named it would be refused.
        let picks = self.accounts.picked_by_person(&grant.harness);
        let listed: Vec<Value> = self
            .accounts
            .models()
            .into_iter()
            .filter(|m| crate::route::parse(&m.id).is_some_and(|r| self.offers(&r.account, &r.model, &picks)))
            // An account set to Off would refuse this harness's every call; Private lane answers
            // them on this computer, so it stays listed.
            .filter(|m| !grant.private_context || m.at_home() || m.unasked || m.sharing != Sharing::Off)
            .map(|m| {
                json!({
                    "id": m.id,
                    "object": "model",
                    "owned_by": m.account,
                    "yantrik": {
                        "name": m.name,
                        "efforts": m.caps.efforts,
                        "vision": m.caps.vision,
                        "context": m.caps.context,
                        "tools": m.caps.tools,
                    },
                })
            })
            .collect();
        data.extend(listed);
        json!({ "object": "list", "data": data })
    }

    fn chat(&self, grant: &Grant, req: &Request, out: &mut impl Write) {
        let started = Instant::now();
        let mut call = Call {
            at: now(),
            rid: crate::log::new_rid(),
            harness: grant.harness.clone(),
            account: String::new(),
            model: String::new(),
            effort: None,
            status: 0,
            outcome: String::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
            ms: 0,
            lane_for: None,
            dropped: Vec::new(),
            waited_ms: 0,
            asked: None,
            shrunk: None,
            counted: None,
            limit: None,
            moved_from: None, moved_why: None, moved_via: None, resent_why: None, class: None, paced: None, cached_tokens: 0, dropped_thinking: 0, cost_cents: 0,
        };
        let result = self.tracked_forward(grant, req, out, &mut call);
        if let Err(refusal) = result {
            call.status = refusal.status;
            call.outcome = refusal.code.to_string();
            let _ = write_json(out, refusal.status, &refusal.body());
        }
        call.ms = started.elapsed().as_millis() as u64;
        self.settle_day(&call);
        self.log.record(call);
    }

    /// The call routed again, before it is sent a second time, by the same function the first send
    /// used ([`route_call`]): what was true at the first send may not be (a tier switched Off, a
    /// key removed, Don't share or Private mode turned on), and a refusal now stops the resend. A
    /// call that now routes to another account or model is not sent either: it is not the call
    /// that was checked.
    pub(crate) fn resolve_again(&self, grant: &Grant, asked: &str, target: &Target) -> Result<Target, Refusal> {
        let fresh = route_call(self.accounts.as_ref(), grant, asked, |_| {})?.target;
        // A call that may go only to a model at home is checked again here, so that every resend has it.
        if crate::asked::home_only_now() {
            crate::asked::at_home(&fresh, false)?;
        }
        if fresh.account != target.account || fresh.model != target.model || fresh.local != target.local || fresh.forwards != target.forwards || fresh.unasked != target.unasked {
            return Err(Refusal::new(
                503,
                "route_changed",
                "Where this call was going changed while it was being sent. Nothing more was sent. Ask again.",
            ));
        }
        Ok(fresh)
    }

    fn tracked_forward(&self, grant: &Grant, req: &Request, out: &mut impl Write, call: &mut Call) -> Result<(), Refusal> {
        // The whole forward of one call runs on this thread (an upstream's watcher threads only read), so
        // what `resolve_again` must know about the call travels with the thread, and is put back on drop.
        let _home_only = crate::asked::HomeOnlyScope::enter(crate::asked::home_only(req));
        if self.accounts.private_mode() || crate::interrupt::cancelled() {
            return Err(policy::paused());
        }
        let mut body: Value = serde_json::from_slice(&req.body)
            .map_err(|_| Refusal::new(400, "bad_request", "The request body is not JSON."))?;
        // A mind never searches through an account: before any turn is asked, any account is routed, anything is sent.
        let left_out = crate::own_search::admit(&mut body)?;
        if !left_out.is_empty() {
            tracing::info!(fields = ?left_out, "fields that are not on the safe list were left out of the request");
            crate::server::note_left_out(call, left_out);
        }
        crate::interrupt::note_harness(&grant.harness);
        // Tool names every provider takes on the way out, the mind's own on the way back.
        let out = &mut crate::tool_names::Own::new(out, crate::tool_names::Names::fit(&mut body));
        let user = body.get("messages").and_then(Value::as_array)
            .and_then(|m| m.iter().rev().find(|v| v["role"] == "user"))
            .and_then(|v| v["content"].as_str().or_else(|| {
                v["content"].as_array()?.iter().rev().find_map(|part| part["text"].as_str())
            }));
        // Which run the harness says this request belongs to, believed only when that run is the
        // harness's own: in flight, or one it cut. A label grants nothing and is not sent on.
        let label = self.run_label(grant, req);
        // Hermes's own continuation of a cut answer is the cut turn's, not a sibling's: it is refused
        // before any turn is asked, so nothing is booked to another chat open at the same time.
        // (A labelled continuation is dealt with by its label.)
        if label.is_none() && self.holds.cuts.is_continuation(&grant.harness, &body) {
            return Err(crate::recovery::stopped("The answer was cut off. Nothing was sent again."));
        }
        if let Some(label) = label {
            crate::interrupt::note_run(label);
        }
        let tracked = crate::interrupt::cancel_handle()
            .map(|cancel| self.accounts.model_call_labelled(&grant.harness, user, label.map(|l| l.turn), cancel)).transpose()?.flatten();
        // A main request that carries a tool's result after the person's message: the run acted.
        // Only the run's own request counts: a labelled one, or one matched by the person's words.
        // (The host marks nothing for a helper's call, such as a review that carries tool results.)
        if let (Some(_), Some(cancel)) = (&tracked, crate::interrupt::cancel_handle()) {
            // A labelled request looks after the person's goal by the run's own words.
            let words = label.and_then(|_| self.accounts.goal_words(&cancel));
            if carries_tool_result(&body, words.as_ref().map(|w| w as &dyn Fn(&str) -> bool)) {
                self.accounts.note_tool_result(&cancel);
            }
        }
        // A turn whose answer was cut after text ends at once, whether or not the host still has its
        // flight (it ended it): a later main request of it is refused, plainly.
        let refused = self.refuse_after_cut(grant, label, &body);
        let Some((agent, delivered)) = tracked else {
            refused?;
            return self.forward(grant, req, out, call, body);
        };
        crate::interrupt::identify(agent.clone());
        // A drop before any text is the harness's own retry, once; a further one is held for the person.
        if let Err(refusal) = refused {
            delivered();
            return Err(refusal);
        }
        // An offer that ended unpressed left the person without an answer: this call is not settled, so
        // the turn ends as interrupted and the harness's error text never passes for an answer.
        self.after_cut(grant, req, &agent, &body)?;
        let mut observed = crate::interrupt::Delivery {
            out, done: false, stream: false, body: false, marker: false, failed: false, line: Vec::new(),
        };
        let mut result = self.forward(grant, req, &mut observed, call, body);
        // One press, one send: when it could not be made, the harness is told plainly and not in a
        // status it retries on its own, which would be a send nobody pressed for.
        if crate::interrupt::pinned().is_some() && result.as_ref().is_err_and(|r| r.status == 429 || r.status >= 500) {
            result = Err(crate::recovery::stopped("The request could not be sent again. Nothing more was sent."));
        }
        // A call cut before anything was shown leaves no seam in the reply: it is settled as a refused
        // one is, so the whole answer of the ask that follows is not called interrupted.
        if !crate::interrupt::cancelled() && !observed.failed &&
            (result.is_err() || crate::interrupt::unshown() || !call.ok() || (observed.body && (!observed.stream || observed.done)
                && !call.outcome.ends_with("upstream_cut_off") && !call.outcome.ends_with("harness_left")))
        {
            delivered();
        }
        result
    }

    fn forward(&self, grant: &Grant, req: &Request, out: &mut impl Write, call: &mut Call, mut body: Value) -> Result<(), Refusal> {
        let named = body.get("model").and_then(Value::as_str).unwrap_or("").to_string();
        let mut named = named;
        let routed = route_call(self.accounts.as_ref(), grant, &named, |r| {
            call.account = r.account.clone();
            call.model = r.model.clone();
        })?;
        // The resolved pick precedes both the private lane and a move for quota.
        let requested_account = call.account.clone();
        let to_lane = routed.lane_for.is_some();
        // A call that may go only to a model at home goes to the one it names, and nowhere else: no lane, no
        // day's move, no fall to another account, and what is resolved again is checked again.
        let home_only = crate::asked::home_only(req);
        if home_only {
            crate::asked::at_home(&routed.target, to_lane)?;
        }
        // What the call named, before any move: what a cut keeps and a press must meet again.
        crate::interrupt::note_requested(format!("{}/{}", call.account, call.model));
        self.check_requested_named(&call.account, &call.model)?;
        let (mut asked, mut target) = (routed.asked, routed.target);
        if let Some(meant) = routed.lane_for {
            // The log keeps which model answered, and which account it was meant for.
            call.lane_for = Some(meant);
            call.account = target.account.clone();
            call.model = target.model.clone();
        }
        // What the companion started by itself is not sent to an account kept for what is asked.
        call.asked = crate::asked::mark(req).map(str::to_string);
        // An account that said its day is a small one is held back from the companion's own calls.
        target.tight = target.tight || self.learned_tight(&target);
        call.class = Some(self.holds.now.class_of(&grant.harness, grant.harness == crate::asked::COMPANION, call.asked.is_some()).as_str().into());
        if let Some(refusal) = crate::asked::kept_for_asked(grant, call.asked.as_deref(), &target)
            .or_else(|| crate::asked::held_for_asked(grant, call.asked.as_deref(), &target, &self.holds))
            .or_else(|| self.share_refusal(grant, call.asked.as_deref(), &target))
        {
            return Err(refusal);
        }
        // Know before sending what the day can take: moved to a model with room, or refused at once.
        if !to_lane {
            if let Some((moved_to, sibling)) = self.day_gate(grant, &target, &body, call)? {
                if home_only {
                    crate::asked::at_home(&sibling, true)?;
                }
                call.moved_from = Some(format!("{}/{}", target.account, target.model));
                call.moved_why.get_or_insert_with(|| "day".into());
                (named, asked, target) = (moved_to.clone(), moved_to, sibling);
                (call.account, call.model) = (target.account.clone(), target.model.clone());
            }
        }
        // Decided on what the call is going to now, after any move: the resolved account and model.
        self.may_be_sent_to(grant, &target)?;
        if let Some(map) = body.as_object_mut() {
            if !map.contains_key("effort") && !map.contains_key("reasoning_effort") {
                if let Some(e) = self.accounts.effort_for(&grant.harness, &asked) {
                    map.insert("effort".into(), Value::String(e.as_str().into()));
                }
            }
        }
        let switch = yantrik_ml::model_caps::Reasoning::ChatTemplateThinking;
        let refused_switch = target.reasoning == switch && self.template_refused.lock().is_ok_and(|s| s.contains(&target.account));
        if refused_switch {
            target.reasoning = yantrik_ml::model_caps::Reasoning::None;
            target.efforts = Vec::new();
        }
        // What a fall would send to the private lane, kept before this account's own rewriting.
        self.check_answered(&target)?;
        let pinned = crate::interrupt::pinned().is_some();
        let pristine = (!to_lane && !pinned && !home_only && self.can_move(&target)).then(|| body.clone());
        let writer = self.account_history(&mut body, &requested_account, &target);
        let effort = body::rewrite(&mut body, &target)?;
        if refused_switch {
            body::drop_template_switch(&mut body);
        }
        call.effort = effort.map(|e| e.as_str().to_string());
        // What this model is known to refuse goes before the first send: from the model's caps, or
        // from its provider's own 400 earlier in this run.
        let model_id = format!("{}/{}", target.account, target.model);
        let mut known: Vec<&'static str> = body::known_refused(&target).to_vec();
        if let Ok(refused) = self.params_refused.lock() {
            known.extend(refused.get(&model_id).into_iter().flatten().filter(|p| !known.contains(p)).collect::<Vec<_>>());
        }
        note_dropped(call, body::drop_params(&mut body, &known));
        // Thinking, once the effort mapping turned it on, narrows what sampling the provider takes.
        if let Some(map) = body.as_object_mut() {
            note_dropped(call, body::fit_sampling_to_thinking(map));
        }
        // The one place the call is fitted to the account before it is sent (and once more on a 413).
        let bytes = self.fit_before_send(grant, &named, &target, &mut body, call)?;
        // The same beginning may be on its way to the model already ([`crate::ahead`]).
        let target = self.after_reading(grant, req, &named, target, &body)?;
        let quiet = self.watch_send(&grant.harness, &target);
        let sent = match pristine.as_ref().map(|p| self.skip_dead(grant, &named, &target, p, call)).transpose()?.flatten() {
            Some(fall) => Err(fall),
            None => Ok(self.send_to(&target, &bytes)),
        };
        let mut reply = match sent {
            Err(fall) => return self.finish_fall(fall, &target, out, call, &body),
            Ok(Ok(reply)) => reply,
            // The person pressed Try again while this was quiet: the call ended, and the harness asks again.
            Ok(Err(_)) if quiet.as_ref().is_some_and(SendWatch::pressed) => {
                call.outcome = "quiet_ended".into();
                self.keep_cut(&target, &body, true);
                return Err(Refusal::new(502, "answer_cut", "Connection lost: the answer was cut off."));
            }
            Ok(Err(u)) if pinned => return Err(crate::recovery::stopped(&format!("{} Nothing was sent again.", u.message))),
            Ok(Err(u)) => match pristine.as_ref().map(|p| self.fall(grant, &named, &target, p, call, crate::fall::Cause::unreachable())).transpose()?.flatten() {
                Some(fall) => return self.finish_fall(fall, &target, out, call, &body),
                None => return Err(Refusal::new(502, u.code, u.message)),
            },
        };
        // A refusal that names the context window still teaches it, even when this is a pressed send.
        self.check_context(&target, &mut reply);
        if pinned && !(200..300).contains(&reply.status) {
            // One press, one send: a refusal of it is the harness's plain answer, not another wait.
            return Err(crate::recovery::stopped("The provider still refused the request. Nothing was sent again."));
        }
        if reply.status == 400 {
            reply = self.resend_without_refused(grant, &named, &target, &mut body, reply, call)?;
            self.check_context(&target, &mut reply);
        }
        if reply.status == 400 && target.reasoning == switch && effort.is_some() {
            // The switch was the gateway's, not the caller's: the call goes again without it, once.
            body::drop_template_switch(&mut body);
            let bytes = serde_json::to_vec(&body).map_err(|_| Refusal::new(400, "bad_request", "The request could not be re-encoded."))?;
            let fresh = self.resolve_again(grant, &named, &target)?;
            reply = self.send_to(&fresh, &bytes)
                .map_err(|u| Refusal::new(502, u.code, u.message))?;
            self.check_context(&target, &mut reply);
            // Remembered only when the switch was the difference: a 400 for another reason (a context
            // too long, a bad tool schema) fails again without it, and leaves the switch on.
            if (200..300).contains(&reply.status) {
                call.effort = None;
                if let Ok(mut refused) = self.template_refused.lock() {
                    refused.insert(target.account.clone());
                }
                tracing::info!(account = %target.account, "the account's server refused chat_template_kwargs; it is sent no switch from now on");
            }
        }
        self.learn_from_reply(&target, &mut reply, call.rid);
        self.hear_account(&target, &reply, call);
        if reply.status == 413 {
            reply = match self.refit_after_413(grant, &named, &target, pristine.as_ref(), &mut body, call, reply)? {
                crate::fit::Refit::Sent(r) => r,
                crate::fit::Refit::Fell(fall) => return self.finish_fall(fall, &target, out, call, &body),
            };
        }
        // An answer that is not an outage means the account is back, whatever happens to the wait
        // for a 429 that follows: a wait that is then refused must not leave it marked down.
        if pristine.is_some() && !crate::fall::outage(reply.status) {
            self.health.recovered(&target.account);
        }
        let reply = self.wait_out_429(grant, &named, &target, &body, self.resend_bad_tool_call(grant, &named, &target, &body, reply, call)?, call)?;
        if let Some(p) = &pristine {
            if crate::fall::outage(reply.status) || reply.status == 429 {
                if let Some(fall) = self.fall(grant, &named, &target, p, call, crate::fall::Cause::answered(&reply))? {
                    return self.finish_fall(fall, &target, out, call, &body);
                }
            } else {
                self.health.recovered(&target.account);
            }
        }
        // A 429 that said the day is spent, and nowhere to carry the call on to: the account's day said
        // in the gateway's own words, as one known beforehand is.
        if reply.status == 429 {
            if let Some(st) = self.said_standing(&target) {
                return Err(self.said_refusal(&target, &st));
            }
        }
        let (reply, pressed) = self.recover_refusal(grant, req, &named, &target, &body, call, reply)?;
        if (200..300).contains(&reply.status) {
            self.said_went_through(&target, &body);
        }
        // A personal decision authorizes exactly one provider request.
        let pristine = if pressed { None } else { pristine };
        call.status = reply.status;
        if !(200..300).contains(&reply.status) {
            call.outcome = format!("upstream_{}", reply.status);
        }
        let answered = format!("{}/{}", target.account, target.model);
        let said_shrunk = call.shrunk.map(crate::fit::shrunk_words);
        // A call moved to another model of the account says which answered and which was asked for.
        let mut extra: Vec<(&str, &str)> = vec![(crate::fall::ANSWERED_BY, &answered)]; // always: the model that answered, not the pick (#1407)
        extra.extend(call.moved_from.as_deref().map(|from| (crate::fall::FELL_FROM, from)));
        extra.extend(said_shrunk.as_deref().map(|s| (crate::fit::SHRUNK, s)));
        if quiet.is_some_and(SendWatch::finish) {
            // Quiet before any answer, and the person pressed Try again: the call is ended and the
            // harness asks again, to be sent once.
            call.outcome = "quiet_ended".into();
            self.keep_cut(&target, &body, true);
            return Err(Refusal::new(502, "answer_cut", "Connection lost: the answer was cut off."));
        }
        let _ = http::write_head_with(out, reply.status, &reply.content_type, &extra);
        let content_type = reply.content_type.clone();
        let (reply, watched) = self.watch(&grant.harness, &target, &body, reply);
        self.pump_continuing(grant, &target, pristine.as_ref(), writer.observe(reply), out, call);
        let watched_it = watched.is_some();
        if let Some(note) = watched {
            self.after_stream(&note, &body, call);
        }
        self.learn_spent(&target, call);
        if pristine.is_some() && !watched_it {
            crate::fall::say_cut(out, &content_type, call);
        }
        Ok(())
    }
}

/// Where a call goes, as the gateway decides it before any byte is sent: `asked` resolved
/// ([`crate::PICKED`] to the harness's pick), the account's target, and the private lane in its
/// place when the person keeps private context on this computer for that account. A refusal is
/// what the harness is shown, and means nothing is sent.
#[derive(Debug)]
pub struct Routed {
    /// `<account>/<model>`, with [`crate::PICKED`] resolved.
    pub asked: String,
    /// Where the call goes: the account it names, or the private lane.
    pub target: Target,
    /// When it goes to the private lane: the `<account>/<model>` it was meant for.
    pub lane_for: Option<String>,
    /// The call carries private context to a forwarding model the person was not asked about: whatever
    /// answers it (the private model), the composer asks once.
    pub unasked: bool,
}

/// The gateway's one routing decision: what [`Gateway`] does with each call, and what the desktop
/// says about where words typed to a mind on the gateway go (the chat composer's line), so the two
/// cannot disagree. `parsed` sees the account and model the call names before its target is
/// looked up (the call log keeps them even when that refuses). `accounts.target` may hand back a
/// target with no key: nothing here reads it.
pub fn route_call(accounts: &dyn Accounts, grant: &Grant, asked: &str, parsed: impl FnOnce(&route::Route)) -> Result<Routed, Refusal> {
    let mut asked = asked.to_string();
    if asked == crate::PICKED {
        asked = accounts.picked_model(&grant.harness)?;
    }
    let r = route::parse(&asked).ok_or_else(|| {
        Refusal::new(404, "model_not_found", format!("`{asked}` is not a model here: name one as <account>/<model>, from /v1/models."))
    })?;
    parsed(&r);
    let target = accounts.target(&r.account, &r.model)?;
    if policy::decide(grant, &target, accounts.private_mode())? == Decision::Lane {
        let lane = lane(accounts, &target)?;
        return Ok(Routed { asked, target: lane, lane_for: Some(format!("{}/{}", r.account, r.model)), unasked: target.unasked });
    }
    Ok(Routed { asked, target, lane_for: None, unasked: false })
}

/// The refusal for [`crate::PICKED`] when nothing is picked and nothing usable is there to pick.
pub const NO_PICK: &str = "No model is picked for this mind yet: pick one in the ask bar, or add an account under Settings → AI & Intelligence.";

pub fn no_pick() -> Refusal {
    Refusal::new(404, "model_not_found", NO_PICK)
}

/// The private lane's account and model, in place of `meant` for a call that carries private
/// context. Refused, with the fix named, when there is none or it is not on this machine or
/// network: a lane never sends anything off it.
fn refused_lane(meant: &Target) -> Refusal {
    if meant.unasked {
        policy::not_asked_yet(&meant.provider, &meant.model)
    } else {
        policy::not_shared(&meant.provider)
    }
}

fn lane(accounts: &dyn Accounts, meant: &Target) -> Result<Target, Refusal> {
    let lane = accounts.private_lane().and_then(|id| route::parse(&id)).ok_or_else(|| refused_lane(meant))?;
    let target = accounts.target(&lane.account, &lane.model)?;
    // A lane that passes requests on is no lane.
    if !target.at_home() {
        return Err(refused_lane(meant));
    }
    Ok(target)
}

/// Add the names of the fields left out of a call's body to its log line, once each.
pub(crate) fn note_left_out(call: &mut Call, names: Vec<String>) {
    for n in names {
        if !call.dropped.contains(&n) {
            call.dropped.push(n);
        }
    }
}

/// Add what was taken out of a call's body to its log line: the parameter's name, never its value.
pub(crate) fn note_dropped(call: &mut Call, dropped: Vec<&'static str>) {
    for p in dropped {
        if !call.dropped.iter().any(|d| d == p) {
            call.dropped.push(p.to_string());
        }
    }
}

/// Copy the answer through as it arrives, counting the tokens it reports.
pub(crate) fn pump(mut body: Box<dyn Read + Send>, out: &mut impl Write, call: &mut Call) {
    let mut buf = [0u8; 16 * 1024];
    let mut tail = Vec::new();
    loop {
        match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                    call.outcome = "harness_left".into();
                    break;
                }
                // Usage arrives at the end (the last event of a stream, or the whole body), so the
                // last bytes are enough; nothing else of the content is kept.
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 64 * 1024 {
                    tail.drain(..tail.len() - 32 * 1024);
                }
            }
            Err(_) => {
                call.outcome = "upstream_cut_off".into();
                break;
            }
        }
    }
    if let Some((p, c)) = usage(&tail) {
        call.prompt_tokens = p;
        call.completion_tokens = c;
        call.cached_tokens = crate::usage::cached(&tail);
    }
    call.dropped_thinking = crate::interrupt::thinking_dropped();
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A message a harness adds in its own voice after the person's: not the person's goal.
fn is_system_note(m: &Value) -> bool {
    crate::quiet::text_of(m).is_some_and(|t| t.trim_start().starts_with("[System:"))
}

/// Whether a tool's result follows the person's goal: whatever the tool did, it did. The goal is the
/// last user message that is not a harness's own note (Hermes's continuation nudge comes after tool
/// results), so a note is never taken for the goal and hides what the run did.
fn carries_tool_result(body: &Value, own_words: Option<&dyn Fn(&str) -> bool>) -> bool {
    let Some(messages) = body.get("messages").and_then(Value::as_array) else { return false };
    // The run's own words win: any user message a harness adds after a tool result must not hide it.
    // Only when they are not found does the last user message that is no system note stand for the goal.
    let by_words = own_words.and_then(|is_goal| {
        messages.iter().rposition(|m| m["role"] == "user" && crate::quiet::text_of(m).is_some_and(|t| is_goal(&t)))
    });
    let goal = by_words
        .or_else(|| messages.iter().rposition(|m| m["role"] == "user" && !is_system_note(m)))
        .or_else(|| messages.iter().rposition(|m| m["role"] == "user"));
    let after = goal.map_or(0, |i| i + 1);
    messages[after..].iter().any(|m| {
        m["role"] == "tool" || m["role"] == "function"
            || m["content"].as_array().is_some_and(|parts| parts.iter().any(|p| p["type"] == "tool_result"))
    })
}
