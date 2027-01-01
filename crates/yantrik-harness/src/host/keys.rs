//! An agent's tokens, and where the requests they were given for came from (#2112, #2211).
//!
//! An agent has one token at a time, and a token is for one origin: pressed, heard, asked from a
//! phone, or a program's. When a turn of another origin is handed over, the host makes a new token
//! and retires the old one. Turns of one origin keep the token, so nothing changes for a person who
//! only types or presses.
//!
//! A retired token still names its agent, with its own origin: a call that arrives late is judged
//! by the request it was made for, never by the turn that runs now.

use std::collections::VecDeque;

use yantrik_talk::Origin;

use super::*;

/// How many retired tokens an agent keeps. Past it the oldest is forgotten and names nobody.
pub(super) const RETIRED_MOST: usize = 32;

/// Told which tokens an agent answers to from now on, before the newest of them is handed out.
pub(super) type Rekeyed = Arc<dyn Fn(&AgentId, &[String]) -> Result<(), String> + Send + Sync>;

/// Who a token names, and where the turns it was given for came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bearer {
    pub agent: AgentId,
    /// The process that attached, which the caller must descend from.
    pub pid: Option<u32>,
    pub origin: Origin,
    /// A later token took its place. It acts as before, and begins nothing new of the person's.
    pub retired: bool,
}

pub(super) struct Keys {
    token: String,
    /// `None` until the first turn: that turn names it, and a role held on it stays held.
    origin: Option<Origin>,
    /// Oldest first.
    retired: VecDeque<(String, Origin)>,
    /// The token the harness has, as far as the host knows.
    with_harness: Option<String>,
}

impl Keys {
    /// A new agent's: given for no turn yet.
    pub(super) fn fresh(token: String) -> Keys {
        Keys { token, origin: None, retired: VecDeque::new(), with_harness: None }
    }

    /// A token the harness holds already, or is given outside any turn.
    pub(super) fn given(token: String, origin: Origin) -> Keys {
        Keys { with_harness: Some(token.clone()), token, origin: Some(origin), retired: VecDeque::new() }
    }

    pub(super) fn now(&self) -> &str {
        &self.token
    }

    pub(super) fn origin(&self) -> Origin {
        self.origin.unwrap_or_default()
    }

    /// Every token this agent answers to, the current one first, then the retired, newest first.
    pub(super) fn all(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.token).chain(self.retired.iter().rev().map(|(token, _)| token))
    }

    /// Whether a turn that was `asked` so needs a token of its own.
    pub(super) fn wants_another(&self, asked: Origin) -> bool {
        self.origin.is_some_and(|origin| origin != asked)
    }

    /// The turn that was `asked` so begins. `fresh` is its new token when it needs one.
    fn begin(&mut self, asked: Origin, fresh: Option<String>) {
        match (self.origin, fresh) {
            (None, _) => self.origin = Some(asked),
            (Some(origin), _) if origin == asked => {}
            (Some(origin), Some(fresh)) => {
                self.retired.push_back((std::mem::replace(&mut self.token, fresh), origin));
                self.origin = Some(asked);
                while self.retired.len() > RETIRED_MOST {
                    self.retired.pop_front();
                }
            }
            // No token was made for it. One that is given out already never gets looser.
            (Some(_), None) => self.tighten(asked),
        }
    }

    /// Hand the current token over. Whether it is a new one for a conversation the harness has.
    fn hand_over(&mut self) -> bool {
        let before = self.with_harness.replace(self.token.clone());
        before.is_some_and(|token| token != self.token)
    }

    /// The harness attached again and shows `token`. Nothing is made current by it.
    pub(super) fn came_back_with(&mut self, token: &str) {
        self.with_harness = (!token.is_empty()).then(|| token.to_string());
    }

    /// For a token that every turn of a harness shares: it can only get stricter.
    fn tighten(&mut self, asked: Origin) {
        self.origin = Some(self.origin().inherit(asked));
    }

    pub(super) fn knows(&self, token: &str) -> bool {
        self.find(|held| same_secret(held, token)).is_some()
    }

    /// The origin of the token `is` picks, and whether it is a retired one.
    fn find(&self, is: impl Fn(&str) -> bool) -> Option<(Origin, bool)> {
        if is(&self.token) {
            return Some((self.origin(), false));
        }
        self.retired.iter().find(|(token, _)| is(token)).map(|(_, origin)| (*origin, true))
    }
}

impl Attached {
    /// Whether a turn that was `asked` so may be given to this harness at all. One whose tools all
    /// run under the gateway's token gives nothing to tell its turns apart by.
    pub(super) fn may_take(&self, asked: Origin) -> Result<(), String> {
        if asked == Origin::Phone && self.agents.contains_key(AgentId::GATEWAY) {
            return Err(format!(
                "{} has one connection to the desktop for all its work, so it takes nothing asked from a phone",
                self.announced.name
            ));
        }
        Ok(())
    }

    /// A turn of `conversation` is handed over: the token it carries, and whether the harness has
    /// to take a new one. What the harness answers itself (`/stop`, `/new`) reaches no mind, so it
    /// changes no token. The gateway's own token is used for every turn, so it keeps the strictest
    /// origin it has had until the harness attaches again.
    pub(super) fn hand_turn(&mut self, conversation: &str, text: &str, asked: Origin, fresh: Option<String>) -> Option<(String, bool)> {
        let for_the_mind = !answered_by_the_harness(text);
        if for_the_mind {
            if let Some(shared) = self.agents.get_mut(AgentId::GATEWAY) {
                shared.keys.tighten(asked);
            }
        }
        let keys = &mut self.agents.get_mut(conversation)?.keys;
        if for_the_mind {
            keys.begin(asked, fresh);
        }
        let rekeyed = keys.hand_over();
        Some((keys.now().to_string(), rekeyed))
    }
}

impl Host {
    /// The same host, telling `hook` the tokens an agent answers to when it is about to be given a
    /// new one: what the shell holds an agent to hangs on its tokens. An `Err` keeps the turn back.
    pub fn with_rekeyed(mut self, hook: impl Fn(&AgentId, &[String]) -> Result<(), String> + Send + Sync + 'static) -> Host {
        self.rekeyed = Some(Arc::new(hook));
        self
    }

    /// `fresh` is about to join `tokens`, the ones `agent` has.
    pub(super) fn tell_rekeyed(&self, agent: &AgentId, fresh: &str, tokens: &[String]) -> Result<(), String> {
        let Some(hook) = &self.rekeyed else { return Ok(()) };
        let all: Vec<String> = std::iter::once(fresh.to_string()).chain(tokens.iter().cloned()).collect();
        hook(agent, &all)
    }

    /// Whose token this is and where it came from: the one lookup every door's question ends in.
    ///
    /// The token comes from the caller and the pid from the kernel at attach; the shell checks
    /// that the caller descends from that pid before it believes the token.
    pub fn bearer(&self, token: &str) -> Option<Bearer> {
        let token = token.trim();
        if token.len() != TOKEN_HEX_LEN {
            return None;
        }
        self.bearer_where(|held| same_secret(held, token))
    }

    /// The same, asked by the token's digest, digests computed by `hash` (the caller's, so this
    /// crate needs no hash of its own). What a door outside the shell asks (#411, #1687).
    pub fn bearer_by_digest(&self, digest: &str, hash: impl Fn(&str) -> String) -> Option<Bearer> {
        self.bearer_where(|held| hash(held) == digest)
    }

    fn bearer_where(&self, is: impl Fn(&str) -> bool) -> Option<Bearer> {
        let mut state = self.lock();
        self.reap(&mut state);
        for (harness_id, harness) in &state.attached {
            for (conversation, agent) in &harness.agents {
                let Some((origin, retired)) = agent.keys.find(&is) else { continue };
                if self.can_act(harness, conversation) {
                    return Some(Bearer { agent: AgentId::new(harness_id, conversation), pid: harness.pid, origin, retired });
                }
            }
        }
        None
    }

    /// Which live agent a token names, and the pid of the harness process that holds it. For a
    /// question that does not turn on where the request came from: that one is [`Host::bearer`]'s.
    pub fn agent_for_token(&self, token: &str) -> Option<(AgentId, Option<u32>)> {
        self.bearer(token).map(|b| (b.agent, b.pid))
    }

    /// The origin of the token `agent` has now: a word another agent sends it is never looser.
    pub fn origin_of(&self, agent: &AgentId) -> Option<Origin> {
        let mut state = self.lock();
        self.reap(&mut state);
        Some(state.attached.get(agent.harness())?.agents.get(agent.conversation())?.keys.origin())
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
