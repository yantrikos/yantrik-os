//! A machine with no mind set up is not a machine with an error (#1989). What the desktop says then, and to whom, as words
//! and rules the shell only shows.
//!
//! A sentence that is not one of this crate's, on a machine where no mind can think, gets **one calm answer, once**, in the place
//! of the reply: what it can do when a mind is chosen, one button to choose one, and under it, small, what it can do without. No
//! amber bar, no "Try again", no path through Settings and no "did not answer": nothing is wrong, nothing failed, and nothing was
//! sent anywhere. (For a mind that was set up and lost its model, the two older sentences stand: that *is* a thing gone wrong.)
//!
//! The people who read this have never heard of a model or a provider. Words are short, calm and true.

/// The answer, once, where the reply would be.
pub const ANSWER: &str = "I can do that once you choose a mind.";

/// The one button under it: it opens the chooser of the first run.
pub const BUTTON: &str = "Choose a mind";

/// Under the button, small: what is done with no mind. The list is the lane's own: open, find, note, remind, play, calculate.
pub const WITHOUT: &str = "Without one I can open, find, note, remind, play and calculate.";

/// What the composer says on such a machine where it otherwise says where words are sent. It is said **only** while no mind
/// is set up: then it is a fact (a sentence the desktop does not read goes nowhere), and said of a mind that is set up it would be false.
pub const NOTHING_LEAVES: &str = "Nothing leaves this computer";

/// Whether any mind is set up on this machine, as the shell knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mind {
    /// None has ever been chosen: the first run's "Not now", or a machine nobody has set up.
    NoneSetUp,
    /// One is set up. What it does when it cannot be reached is another thing, and has its own sentences.
    SetUp,
    /// One was set up and has been removed since: that is a thing gone away, and has the older sentences, not "once you choose".
    Removed,
}

impl Mind {
    /// From the one fact the shell has: whether the companion has anything to think with.
    pub fn from_fact(has_something_to_think_with: bool) -> Mind {
        if has_something_to_think_with { Mind::SetUp } else { Mind::NoneSetUp }
    }
}

impl Mind {
    /// From the facts the shell has. "None set up" is said only when the built-in is the one answering (a mind attached beside it
    /// answers for itself), nothing is there to think with, and no provider was removed (that is a loss, not a beginning).
    pub fn of(builtin_answering: bool, has_something_to_think_with: bool, removed: bool) -> Mind {
        if !builtin_answering || has_something_to_think_with {
            Mind::SetUp
        } else if removed {
            Mind::Removed
        } else {
            Mind::NoneSetUp
        }
    }
}

/// Whether the button that opens the chooser of minds is offered. On the live system screen 2 is the disk installer, not a chooser:
/// the sentence is still said, with no button.
pub fn button_offered(live_installer: bool) -> bool {
    !live_installer
}

/// What the reply's place shows for a sentence the desktop does not do itself: `Some` only while no mind is set up.
pub fn answer_for(mind: Mind) -> Option<&'static str> {
    (mind == Mind::NoneSetUp).then_some(ANSWER)
}

/// What the composer's small line is given to say where words go. `destination` is what the desktop knows of it (empty when it
/// does not: the composer then says "Not known where {the mind} sends your words", and that stays true of a mind that is set up).
/// With no mind set up nothing is sent anywhere, and that is said; otherwise the destination is passed on as it is, never made up.
pub fn composer_destination(mind: Mind, destination: &str) -> String {
    match mind {
        Mind::NoneSetUp => NOTHING_LEAVES.to_string(),
        Mind::SetUp | Mind::Removed => destination.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_mind_the_reply_is_one_calm_sentence_and_with_one_there_is_none() {
        assert_eq!(answer_for(Mind::from_fact(false)), Some("I can do that once you choose a mind."));
        assert_eq!(answer_for(Mind::from_fact(true)), None, "a mind that was set up keeps its own sentences");
    }

    #[test]
    fn no_mind_is_said_only_when_the_built_in_answers_and_nothing_was_ever_removed() {
        assert_eq!(Mind::of(true, false, false), Mind::NoneSetUp);
        assert_eq!(Mind::of(true, true, false), Mind::SetUp);
        // An attached mind answers for itself, whatever the built-in has.
        assert_eq!(Mind::of(false, false, false), Mind::SetUp);
        // A provider that was removed is a loss: the older sentences, never "once you choose a mind", never "nothing leaves".
        assert_eq!(Mind::of(true, false, true), Mind::Removed);
        assert_eq!(answer_for(Mind::of(true, false, true)), None);
        assert_eq!(composer_destination(Mind::of(true, false, true), ""), "");
        assert_eq!(composer_destination(Mind::of(false, false, false), "Answered online"), "Answered online");
    }

    #[test]
    fn the_button_is_not_offered_where_the_chooser_is_the_disk_installer() {
        assert!(button_offered(false));
        assert!(!button_offered(true));
    }

    #[test]
    fn the_words_have_nothing_of_an_error_or_of_a_machine_room() {
        for said in [ANSWER, BUTTON, WITHOUT, NOTHING_LEAVES] {
            let low = said.to_lowercase();
            for banned in [
                "error", "failed", "try again", "settings", "did not answer", "needs attention", "provider", "model", "api", "token", "llm", "ai ", " ai",
                "not set up", "went wrong", "sorry", "unfortunately", "!",
            ] {
                assert!(!low.contains(banned), "{said:?} has {banned:?}");
            }
            assert!(said.chars().count() <= 70, "short: {said:?}");
        }
        assert_eq!(BUTTON, "Choose a mind");
    }

    #[test]
    fn nothing_leaves_is_said_only_when_it_is_true() {
        assert_eq!(composer_destination(Mind::NoneSetUp, ""), "Nothing leaves this computer");
        assert_eq!(composer_destination(Mind::NoneSetUp, "Answered online by AIG"), "Nothing leaves this computer");
        // Said of nothing else: a mind that is set up keeps what is known of where it sends words, or nothing (the composer's own
        // "Not known where it sends your words", which is true of it).
        assert_eq!(composer_destination(Mind::SetUp, ""), "");
        assert_eq!(composer_destination(Mind::SetUp, "Answered online by AIG"), "Answered online by AIG");
        assert_eq!(composer_destination(Mind::SetUp, "Stays on this machine \u{b7} qwen3.5-4b"), "Stays on this machine \u{b7} qwen3.5-4b");
    }

    /// What the small line promises is what the lane does: each word is a sentence the crate takes.
    #[test]
    fn what_is_said_to_be_done_without_a_mind_is_done_without_one() {
        for said in ["open", "find", "note", "remind", "play", "calculate"] {
            assert!(WITHOUT.contains(said), "{said}");
        }
    }

    /// The screen draws the button and the small line from the same words.
    #[test]
    fn the_screen_says_what_this_says() {
        let chat = include_str!("../../yantrik-ui-slint/ui/components/chat_message.slint");
        assert!(chat.contains(&format!("\"{BUTTON}\"")) && chat.contains(&format!("\"{WITHOUT}\"")));
    }
}
