//! An agent's tokens, and where the requests they were given for came from (#2112, #2211).
//!
//! An agent has one token at a time, and a token is for one way of asking: pressed or a program's
//! (no gate tells those apart, so they share one), heard, or asked from a phone. When a turn of
//! another kind is handed over, the host makes a new token and retires the old one. A person who
//! only types or presses never sees a new one.
//!
//! A retired token still names its agent. A late call with it is judged by the request it was made
//! for, or by a stricter one that came after: a mind that kept a pressed token has nothing looser in
//! hand during a turn that was heard or came from a phone.

use std::collections::VecDeque;

use yantrik_talk::Origin;

use super::*;

/// How many retired tokens an agent keeps. Past it the oldest is forgotten and names nobody.
pub(super) const RETIRED_MOST: usize = 32;

pub(super) const HEARD_NOT_TAKEN: &str =
    "This mind takes only what you type, or say with the talk key held, so what was said was not sent to it.";
pub(super) const PHONE_NOT_TAKEN: &str = "This mind cannot be asked from a phone, so nothing was sent to it.";
pub(super) const NOT_KEPT: &str = "The desktop could not keep how this was asked, so it was not sent. Try again.";

/// What the shell knows about minds and keeps about their tokens. Called with the host locked: it
/// must not ask the host anything.
pub trait Witness: Send + Sync {
    /// Whether a process of `uid` runs under the mind account.
    fn mind_account(&self, uid: u32) -> bool;

    /// `agent` answers to `tokens` from now on, the newest first and not yet handed out. How the
    /// strict ones were asked must outlive the shell, and so must what was kept of it before: after a
    /// restart the host knows only the token it was shown. An `Err`, and the token is not handed out.
    fn keep(&self, agent: &AgentId, tokens: &[(String, Origin)]) -> Result<(), String>;

    /// How a token was asked that a harness brought back to a shell that started again.
    fn kept(&self, agent: &AgentId, token: &str) -> Origin;

    /// The agent ended, and no token names it any more.
    fn ended(&self, agent: &AgentId);
}

/// How a turn was asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub origin: Origin,
    /// It really was said aloud, for the words of a card. `heard` is also what nobody can vouch for.
    pub voice: bool,
}

impl From<Origin> for Asked {
    fn from(origin: Origin) -> Asked {
        Asked { origin, voice: false }
    }
}

/// Who a token names, and how the turns it was given for were asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bearer {
    pub agent: AgentId,
    /// The process that attached, which the caller must descend from.
    pub pid: Option<u32>,
    pub origin: Origin,
    /// A turn it was given for was said aloud ([`Asked::voice`]).
    pub voice: bool,
    /// A later token took its place. It acts still, and begins nothing new of the person's.
    pub retired: bool,
}

#[derive(Clone)]
struct Key {
    token: String,
    /// `None` until the first turn: that turn names it, and a role held on it stays held.
    asked: Option<Asked>,
}

impl Key {
    fn asked(&self) -> Asked {
        self.asked.unwrap_or_default()
    }

    fn tighten(&mut self, origin: Origin) {
        let asked = self.asked();
        self.asked = Some(Asked { origin: asked.origin.inherit(origin), ..asked });
    }
}

#[derive(Clone)]
pub(super) struct Keys {
    now: Key,
    /// Oldest first.
    retired: VecDeque<Key>,
    /// The token the harness has, as far as the host knows.
    with_harness: Option<String>,
}

/// Whether one token does for both: nothing judges a program's turn and a pressed one apart.
fn alike(a: Origin, b: Origin) -> bool {
    a == b || a.inherit(b) <= Origin::Program
}

impl Keys {
    /// A new agent's: given for no turn yet.
    pub(super) fn fresh(token: String) -> Keys {
        Keys { now: Key { token, asked: None }, retired: VecDeque::new(), with_harness: None }
    }

    /// A token the harness holds already, or is given outside any turn.
    pub(super) fn given(token: String, origin: Origin) -> Keys {
        Keys { with_harness: Some(token.clone()), now: Key { token, asked: Some(origin.into()) }, retired: VecDeque::new() }
    }

    pub(super) fn now(&self) -> &str {
        &self.now.token
    }

    pub(super) fn asked(&self) -> Asked {
        self.now.asked()
    }

    /// Every token this agent answers to, the current one first, then the retired, newest first.
    pub(super) fn all(&self) -> impl Iterator<Item = (&String, Origin)> {
        std::iter::once(&self.now).chain(self.retired.iter().rev()).map(|key| (&key.token, key.asked().origin))
    }

    /// Whether a turn that was `asked` so needs a token of its own.
    pub(super) fn wants_another(&self, asked: Asked) -> bool {
        self.now.asked.is_some_and(|now| !alike(now.origin, asked.origin))
    }

    /// Whether the shell has to keep word of a token before a turn that was `asked` so goes out.
    fn needs_word(&self, asked: Asked) -> bool {
        self.wants_another(asked) || (self.now.asked.is_none() && asked.origin >= Origin::Heard)
    }

    /// The turn that was `asked` so begins. `fresh` is its new token when it needs one.
    fn begin(&mut self, asked: Asked, fresh: Option<String>) {
        match fresh {
            _ if self.now.asked.is_none() => self.now.asked = Some(asked),
            Some(fresh) if self.wants_another(asked) => {
                let old = std::mem::replace(&mut self.now, Key { token: fresh, asked: Some(asked) });
                self.retired.push_back(old);
                while self.retired.len() > RETIRED_MOST {
                    self.retired.pop_front();
                }
                // Not each its own for good, as the design first had it. A mind can keep a token, and
                // a pressed one in hand during a heard turn would be a way around every rule for that
                // turn. So a late pressed call asks for a card after a heard turn, and after a phone's
                // it is refused.
                self.retired.iter_mut().for_each(|key| key.tighten(asked.origin));
            }
            // The same token. One that is given out already never gets looser.
            _ => {
                self.now.tighten(asked.origin);
                if let Some(now) = &mut self.now.asked {
                    now.voice |= asked.voice;
                }
            }
        }
    }

    /// Hand the current token over. Whether it is a new one for a conversation the harness has.
    fn hand_over(&mut self) -> bool {
        let before = self.with_harness.replace(self.now.token.clone());
        before.is_some_and(|token| token != self.now.token)
    }

    /// The harness attached again and shows `token`. Nothing is made current by it.
    pub(super) fn came_back_with(&mut self, token: &str) {
        self.with_harness = (!token.is_empty()).then(|| token.to_string());
    }

    pub(super) fn knows(&self, token: &str) -> bool {
        self.find(|held| same_secret(held, token)).is_some()
    }

    /// How the token `is` picks was asked, and whether it is a retired one.
    fn find(&self, is: impl Fn(&str) -> bool) -> Option<(Asked, bool)> {
        if is(&self.now.token) {
            return Some((self.asked(), false));
        }
        self.retired.iter().find(|key| is(&key.token)).map(|key| (key.asked(), true))
    }
}

impl Attached {
    /// A turn of `conversation` is handed over: the token it carries, and whether the harness has
    /// to take a new one. What the harness answers itself (`/stop`, `/new`) reaches no mind, so it
    /// changes no token.
    pub(super) fn hand_turn(&mut self, conversation: &str, text: &str, asked: Asked, fresh: Option<String>) -> Option<(String, bool)> {
        let keys = &mut self.agents.get_mut(conversation)?.keys;
        if !answered_by_the_harness(text) {
            keys.begin(asked, fresh);
        }
        let rekeyed = keys.hand_over();
        Some((keys.now().to_string(), rekeyed))
    }
}

impl Host {
    /// The same host, with what the shell knows and keeps about minds' tokens.
    pub fn with_witness(mut self, witness: Arc<dyn Witness>) -> Host {
        self.witness = Some(witness);
        self
    }

    /// Whether a turn that was `asked` so may be given to `h` at all. A rule about tokens holds only a
    /// mind that has nothing but the desktop's tools to act with: one that runs as the person, or has a
    /// shell of its own, can leave the token out or show another's. So what was heard or came from a
    /// phone is for a harness that the kernel says runs under the mind account, and that says it has no
    /// such shell. One whose tools all run under the gateway's token has nothing to tell its turns
    /// apart by.
    pub(super) fn may_take(&self, h: &Attached, asked: Asked) -> Result<(), &'static str> {
        let why = match asked.origin {
            Origin::Pressed | Origin::Program => return Ok(()),
            Origin::Heard => HEARD_NOT_TAKEN,
            Origin::Phone => PHONE_NOT_TAKEN,
        };
        let held = self.witness.as_ref().is_some_and(|w| h.uid.is_some_and(|uid| w.mind_account(uid)));
        if held && h.announced.no_shell_of_its_own && !h.agents.contains_key(AgentId::GATEWAY) {
            Ok(())
        } else {
            Err(why)
        }
    }

    /// The new token of a turn that was `asked` so, when it needs one (`propose` makes it). The shell
    /// has kept word of it by the time this returns. `None`: the turn goes under the token there is.
    pub(super) fn fresh_for(
        &self,
        agent: &AgentId,
        keys: &Keys,
        asked: Asked,
        propose: impl FnOnce() -> Result<String, String>,
    ) -> Result<Option<String>, String> {
        if !keys.needs_word(asked) {
            return Ok(None);
        }
        let fresh = if keys.wants_another(asked) { Some(propose()?) } else { None };
        if let Some(witness) = &self.witness {
            let mut next = keys.clone();
            next.begin(asked, fresh.clone());
            let tokens: Vec<(String, Origin)> = next.all().map(|(token, origin)| (token.clone(), origin)).collect();
            witness.keep(agent, &tokens)?;
        }
        Ok(fresh)
    }

    /// How a token was asked that a harness brings back and this host never saw.
    pub(super) fn kept(&self, agent: &AgentId, token: &str) -> Origin {
        self.witness.as_ref().map(|w| w.kept(agent, token)).unwrap_or_default()
    }

    pub(super) fn tokens_ended(&self, agent: &AgentId) {
        if let Some(witness) = &self.witness {
            witness.ended(agent);
        }
    }

    /// Whose token this is and how it was asked: the one lookup every door's question ends in.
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
                let Some((Asked { origin, voice }, retired)) = agent.keys.find(&is) else { continue };
                if self.can_act(harness, conversation) {
                    return Some(Bearer { agent: AgentId::new(harness_id, conversation), pid: harness.pid, origin, voice, retired });
                }
            }
        }
        None
    }

    /// Which live agent a token names, and the pid of the harness process that holds it. For a
    /// question that does not turn on how the request was asked: that one is [`Host::bearer`]'s.
    pub fn agent_for_token(&self, token: &str) -> Option<(AgentId, Option<u32>)> {
        self.bearer(token).map(|b| (b.agent, b.pid))
    }

    /// The origin of the token `agent` has now: a word another agent sends it is never looser. `None`
    /// before its first turn.
    pub fn origin_of(&self, agent: &AgentId) -> Option<Origin> {
        let mut state = self.lock();
        self.reap(&mut state);
        Some(state.attached.get(agent.harness())?.agents.get(agent.conversation())?.keys.now.asked?.origin)
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
