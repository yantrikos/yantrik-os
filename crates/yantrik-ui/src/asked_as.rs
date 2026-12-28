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
