//! Whose card it is when an agent asks on behalf of the turn it is answering (#2049, web 2c).
//!
//! Hermes has one bridge for every turn, so its calls carry `hermes:gateway` while the person's turn is open for `hermes:main`.
//! A card raised for the call alone stood under the gateway, called "Hermes (background)", and a Stop of `hermes:main` did not take
//! it back. The shell's own code (`control_web`) says whose turn it answers, from `web_send::who_answers`, which comes from the
//! verified token and the shell's records: [`answering`] holds it for the one thread and the one call, and [`card_agent`] is the
//! only place it is read. A caller cannot set it: no action, argument or environment reaches it.

use std::cell::RefCell;

/// What the card says about a request whose agent token did not check out. One line, like every discrepancy, and no detail of the token.
pub const UNBELIEVED_TOKEN: &str = "Its agent token was not issued to it; no agent's pane shows this.";

thread_local! {
    static ANSWERING: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// While it lives, a card raised on this thread is the card of `agent`, the one whose turn is answered.
pub struct Answering(Option<String>);

pub fn answering(agent: &str) -> Answering {
    Answering(ANSWERING.with(|a| a.replace(Some(agent.to_string()))))
}

impl Drop for Answering {
    fn drop(&mut self) {
        ANSWERING.with(|a| *a.borrow_mut() = self.0.take());
    }
}

/// The agent a card is raised for, if one was set on this thread.
pub fn current() -> Option<String> {
    ANSWERING.with(|a| a.borrow().clone())
}

/// The agent a card names, and the sentence owed the person when a token was not believed. `calling` is what the shell verified of
/// the caller (`None`: not an agent). `answering` is the agent whose turn it answers: it replaces the caller only when both are of
/// the same harness, so it can never name another mind's agent.
pub fn card_agent(calling: Option<Result<String, String>>, answering: Option<&str>) -> (String, Option<String>) {
    match calling {
        None => (String::new(), None),
        Some(Ok(agent)) => match answering {
            Some(turn) if harness(turn) == harness(&agent) && !harness(turn).is_empty() => (turn.to_string(), None),
            _ => (agent, None),
        },
        Some(Err(_)) => (String::new(), Some(UNBELIEVED_TOKEN.to_string())),
    }
}

/// Who spends the grant of a card for `card` (see [`card_agent`]): the verified caller, kept beside the card's agent when the two differ
/// (Hermes's bridge `hermes:gateway` beside the chat's `hermes:main`); empty when the caller is the card's agent or is no agent.
pub fn spender(caller: Option<String>, card: &str) -> String {
    caller.filter(|caller| caller != card).unwrap_or_default()
}

/// The agent a call is for, when it may be answering a turn of the person (mail asked by an agent): the chat's agent where `attached`
/// says the call answers the chat's open turn (Hermes calls as `hermes:gateway`, which has no turn number of its own), else the caller
/// itself, which may have no turn. The one way, as the web finds its agent (`web_send::who_answers`). `None`: not an agent; `Err`: its
/// token was not believed.
pub fn who_asks(calling: Option<Result<String, String>>, attached: impl FnOnce() -> Option<String>) -> Option<Result<String, String>> {
    use crate::web_send::{who_answers, NotAsked};
    let caller = calling.clone().and_then(Result::ok);
    match who_answers(calling, attached) {
        Ok(chat) => Some(Ok(chat)),
        Err(NotAsked::NoTurn) => caller.map(Ok),
        Err(NotAsked::Why(why)) => Some(Err(why)),
        Err(NotAsked::NotAnAgent) => None,
    }
}

/// [`who_asks`] for the call being served now.
pub fn who_is_asking() -> Option<Result<String, String>> {
    let calling = crate::control_agent_terminal::calling_agent().map(|who| who.map(|agent| agent.to_string()));
    who_asks(calling, || crate::turn_source::calling_attached_mind_in_persons_turn().map(|agent| agent.to_string()))
}

fn harness(agent: &str) -> &str {
    agent.split(':').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(agent: &str) -> Option<Result<String, String>> {
        Some(Ok(agent.to_string()))
    }

    #[test]
    fn the_spender_is_kept_beside_the_chats_agent_only_when_it_is_another() {
        assert_eq!(spender(Some("hermes:gateway".into()), "hermes:main"), "hermes:gateway");
        assert_eq!(spender(Some("pi:main".into()), "pi:main"), "", "the caller is the card's agent: nothing beside it");
        assert_eq!(spender(None, "hermes:main"), "");
    }

    #[test]
    fn mail_asked_by_hermes_is_the_chats_agent_in_its_turn_and_the_caller_without_one() {
        assert_eq!(who_asks(ok("hermes:gateway"), || Some("hermes:main".into())), ok("hermes:main"));
        assert_eq!(who_asks(ok("hermes:gateway"), || None), ok("hermes:gateway"), "no open turn: the caller, as before");
        assert_eq!(who_asks(ok("pi:main"), || None), ok("pi:main"));
        assert_eq!(who_asks(None, || Some("hermes:main".into())), None, "not an agent");
        assert_eq!(who_asks(Some(Err("forged".into())), || Some("hermes:main".into())), Some(Err("forged".into())));
    }

    #[test]
    fn hermes_gateway_asking_in_the_chats_turn_is_the_chats_agent() {
        assert_eq!(card_agent(ok("hermes:gateway"), Some("hermes:main")), ("hermes:main".to_string(), None));
    }

    #[test]
    fn without_an_answered_turn_the_caller_is_the_agent_as_before() {
        assert_eq!(card_agent(ok("hermes:gateway"), None).0, "hermes:gateway");
        assert_eq!(card_agent(ok("pi:main"), None).0, "pi:main");
        assert_eq!(card_agent(None, None), (String::new(), None));
    }

    #[test]
    fn it_never_names_another_minds_agent_nor_makes_an_agent_of_a_stranger() {
        assert_eq!(card_agent(ok("pi:main"), Some("hermes:main")).0, "pi:main");
        assert_eq!(card_agent(ok("hermes:gateway"), Some("pi:main")).0, "hermes:gateway");
        assert_eq!(card_agent(None, Some("hermes:main")), (String::new(), None));
        let (agent, doubt) = card_agent(Some(Err("forged".into())), Some("hermes:main"));
        assert!(agent.is_empty() && doubt.is_some_and(|d| !d.contains("forged")));
    }

    #[test]
    fn it_is_for_one_call_on_one_thread_and_goes_when_the_call_ends() {
        assert_eq!(current(), None);
        {
            let _outer = answering("hermes:main");
            assert_eq!(current().as_deref(), Some("hermes:main"));
            {
                let _inner = answering("pi:main");
                assert_eq!(current().as_deref(), Some("pi:main"));
            }
            assert_eq!(current().as_deref(), Some("hermes:main"));
            std::thread::spawn(|| assert_eq!(current(), None)).join().unwrap();
        }
        assert_eq!(current(), None);
    }
}
