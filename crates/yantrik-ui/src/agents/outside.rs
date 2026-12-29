//! Turns that did not stand in the chat on the screen (#2128).
//!
//! A word a program sent through the shell's `send_message`, or one that came by phone, is answered by the mind and kept with the
//! turns, but the person did not read it in their chat. What is handed to a mind as "what was said in this chat" is what the person
//! sees there, so these turns are left out of it. The numbers are kept with the agent's file, so that a start of the shell leaves them out too.

use std::collections::{BTreeMap, BTreeSet};

use super::model::AgentId;
use crate::turn_source::Source;

#[derive(Default)]
pub struct Outside(BTreeMap<AgentId, BTreeSet<u64>>);

impl Outside {
    pub fn mark(&mut self, id: &AgentId, n: u64) {
        self.0.entry(id.clone()).or_default().insert(n);
    }

    pub fn has(&self, id: &AgentId, n: u64) -> bool {
        self.0.get(id).is_some_and(|s| s.contains(&n))
    }

    /// The marked numbers of `id`, as they are saved (the newest `KEPT` only: older turns are let go from the file anyway).
    pub fn of(&self, id: &AgentId) -> Vec<u64> {
        let all: Vec<u64> = self.0.get(id).map(|s| s.iter().copied().collect()).unwrap_or_default();
        all[all.len().saturating_sub(KEPT)..].to_vec()
    }

    pub fn set(&mut self, id: &AgentId, numbers: Vec<u64>) {
        if !numbers.is_empty() {
            self.0.insert(id.clone(), numbers.into_iter().collect());
        }
    }
}

/// More than the turns a file keeps (`store::PERSIST_TURNS`) are never needed.
const KEPT: usize = 200;

/// Whether the words stood in the person's chat on the screen: typed there, or the whole utterance of one press of the talk key. A
/// program on the socket is not that; neither is speech that no press made (a phone, follow mode, a wake word): the person did not
/// read it as one of their words in the chat, so it is not handed to a mind as one.
pub fn stands_on_screen(typed: bool, source: Source, pressed: bool) -> bool {
    typed && match source {
        Source::Typed => true,
        Source::Spoken => pressed,
        Source::Program => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_from_the_chat_stand_on_the_screen() {
        assert!(stands_on_screen(true, Source::Typed, false));
        assert!(stands_on_screen(true, Source::Spoken, true), "one press of the talk key");
        assert!(!stands_on_screen(true, Source::Spoken, false), "a phone or follow mode");
        assert!(!stands_on_screen(false, Source::Program, false), "a program on the socket");
        assert!(!stands_on_screen(true, Source::Program, true), "a socket call always wins");
        assert!(!stands_on_screen(false, Source::Typed, false));
    }

    #[test]
    fn the_numbers_are_kept_per_agent() {
        let (a, b) = (AgentId::new("mind", AgentId::MAIN), AgentId::new("pi", AgentId::MAIN));
        let mut outside = Outside::default();
        outside.mark(&a, 3);
        assert!(outside.has(&a, 3) && !outside.has(&a, 2) && !outside.has(&b, 3));
        let mut again = Outside::default();
        again.set(&a, outside.of(&a));
        assert!(again.has(&a, 3));
    }
}
