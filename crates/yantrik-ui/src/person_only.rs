//! Who may press an action that is the person's alone: not an agent's token, not the mind
//! account, and not any caller the shell sorts as a Mind (`mind_view::classify`): a command run
//! from an agent's terminal, a process launched in Mind View, the companion's own process.
//! `agent_is_calling()` alone lets the last two through, so every person-only action asks this.
//! Used by `take_back` (`control_receipts`) and `reveal` (`control_reveal`).

use crate::mind_view::Requester;

/// Whether this call is the person's own.
pub fn is_the_person(agent_calling: bool, requester: &Requester) -> bool {
    !agent_calling && *requester == Requester::Person
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind_view::{classify, CallerFacts};

    const OWN: u32 = 100;

    fn facts(f: impl FnOnce(&mut CallerFacts)) -> Requester {
        let mut facts = CallerFacts { pid: Some(7), ..CallerFacts::default() };
        f(&mut facts);
        classify(&facts, OWN)
    }

    #[test]
    fn the_person_is_the_person() {
        assert!(is_the_person(false, &facts(|_| {})), "a program the person runs themselves");
        assert!(is_the_person(false, &classify(&CallerFacts::default(), OWN)), "a click: no socket at all");
    }

    #[test]
    fn every_kind_of_mind_is_refused() {
        let kinds = [
            ("an agent's token", facts(|f| f.agent = Some(true))),
            ("a token that was not believed", facts(|f| f.agent = Some(false))),
            ("the companion, inside the shell's own process", facts(|f| f.pid = Some(OWN))),
            ("a process launched in Mind View", facts(|f| f.attached_mind = Some("pi".into()))),
            ("the mind account", facts(|f| f.mind_account = true)),
        ];
        for (name, who) in kinds {
            assert!(matches!(who, Requester::Mind(_)), "{name} is sorted as a Mind");
            assert!(!is_the_person(false, &who), "{name}");
        }
        // A token on a caller sorted as the person is still refused.
        assert!(!is_the_person(true, &Requester::Person));
    }
}
