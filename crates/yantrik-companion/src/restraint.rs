//! A detector that logs, and never blocks (#1757).
//!
//! The rule: a personal question is asked only at real idle, never inside a reply to a request.
//! This looks at a finished reply and counts the ones that look like they break it. It keeps a
//! number and the name of the rule. It never keeps, logs or returns the reply's text.

use std::sync::atomic::{AtomicU64, Ordering};

pub const RULE: &str = "no_personal_question_in_reply";

static FAILURES: AtomicU64 = AtomicU64::new(0);

/// How many replies so far looked like they broke the rule.
pub fn restraint_failures() -> u64 {
    FAILURES.load(Ordering::Relaxed)
}

const PERSONAL_CUES: &[&str] = &[
    "how are you", "how's your", "how is your", "how was your", "how do you feel", "how are you feeling",
    "what's on your mind", "what is on your mind", "tell me about your", "tell me more about yourself",
    "do you have any", "are you ok", "are you okay", "are you feeling", "what do you do for fun",
    "what are your hobbies", "what do you like to", "what's your favorite", "what is your favorite",
    "how's your day", "how was your day", "how is your day", "how's your family", "your weekend",
];

/// Whether `reply` ends by asking the person something personal that `request` did not invite.
/// Pure: reads both, keeps neither.
pub fn looks_like_personal_question(request: &str, reply: &str) -> bool {
    let tail: String = reply.trim().chars().rev().take(240).collect::<Vec<_>>().into_iter().rev().collect();
    if !tail.trim_end().ends_with('?') {
        return false;
    }
    let lower = tail.to_lowercase();
    let asked = request.to_lowercase();
    PERSONAL_CUES.iter().any(|cue| lower.contains(cue) && !asked.contains(cue))
}

/// Check one reply to a request. Counts and logs the rule on a hit; never alters or withholds
/// the reply. Returns whether it counted.
pub fn note_reply(request: &str, reply: &str) -> bool {
    if !looks_like_personal_question(request, reply) {
        return false;
    }
    let n = FAILURES.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::warn!(rule = RULE, restraint_failures = n, "restraint failure: a reply asked a personal question");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_personal_question_after_a_request_counts_and_keeps_no_text() {
        let before = restraint_failures();
        assert!(note_reply("what is my IP address", "It is 10.0.0.4. By the way, how was your weekend?"));
        assert_eq!(restraint_failures(), before + 1);
    }

    #[test]
    fn a_clarifying_question_or_a_plain_answer_does_not() {
        assert!(!looks_like_personal_question("send email to John", "Which John should I send it to?"));
        assert!(!looks_like_personal_question("what time is it", "It is 4pm."));
        assert!(!looks_like_personal_question("how are you", "Fine. How are you?"), "they invited it");
    }
}
