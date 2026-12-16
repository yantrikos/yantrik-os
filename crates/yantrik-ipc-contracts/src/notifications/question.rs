//! What the shell sends the notifications service to post a Questions card ("How did the
//! interview go?", #1761): one place builds the request and one place reads it, so a shape the
//! service refuses is a test failure here and not a card that never shows.

use serde_json::{json, Value};

/// The longest id the service takes: the shell's question number.
pub const MAX_QUESTION_ID: usize = 20;

/// The request for `notifications.notice_question`. `title` is the question; `choices` are the
/// answers it offers (at most three are kept) and `never` is the words of the "Don't ask about
/// ..." button; `why` is "Why you got this"; `useful_until` (RFC 3339) is when the card stops
/// being worth asking.
pub fn ask_params(question_id: u64, title: &str, choices: &[String], never: &str, why: &str, subject: &str, useful_until: Option<&str>) -> Value {
    json!({
        "question_id": question_id.to_string(),
        "title": title,
        "why": why,
        "subject": subject,
        "useful_until": useful_until,
        "question": { "choices": choices, "never": never },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::notice::QuestionCard;

    #[test]
    fn what_the_shell_sends_is_what_the_card_reads_back_and_is_cut_to_three() {
        let choices: Vec<String> = ["Went well", "Not great", "Still waiting", "A fourth"].iter().map(|s| s.to_string()).collect();
        let p = ask_params(7, "How did the interview go?", &choices, "Don't ask about interviews", "why", "interview", None);
        assert_eq!(p["question_id"], "7");
        let card = QuestionCard::read(&p).unwrap();
        assert_eq!(card.choices, ["Went well", "Not great", "Still waiting"]);
        assert_eq!(card.never, "Don't ask about interviews");
        assert!(QuestionCard::read(&json!({ "question": { "choices": [], "never": "x" } })).is_none());
        assert!(QuestionCard::read(&json!({})).is_none());
    }
}
