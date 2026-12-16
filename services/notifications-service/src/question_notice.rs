//! "How did the interview go?": the card the desktop posts when its question book has one due
//! (#1761). The shell decides *whether* to ask (the urge gate, ten quiet minutes, five without
//! input, one a day); this stores the card and the store grants its attention through the same
//! path as every other card (`add_os_notice_at`, family `question`): quiet hours, the person's
//! On / Inbox only / Off for the family and the day's interrupts all apply.
//!
//! The answers are the card's own words, drawn as plain text; pressing one is carried out by the
//! shell against its question book. The service stores and shows words.

use chrono::{DateTime, Local, Utc};
use yantrik_ipc_contracts::notifications::notice::QuestionCard;

use crate::store::Store;

const NAME: &str = "Yantrik";

/// What the shell says it wants asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub question_id: String,
    pub title: String,
    pub why: String,
    pub subject: Option<String>,
    pub useful_until: Option<String>,
    pub card: QuestionCard,
}

impl Ask {
    pub fn parse(params: &serde_json::Value) -> Result<Ask, String> {
        let text = |k: &str| params[k].as_str().unwrap_or_default().trim().to_string();
        let question_id = text("question_id");
        if question_id.is_empty() || question_id.len() > yantrik_ipc_contracts::notifications::question::MAX_QUESTION_ID || !question_id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("`question_id` is the question book's number".into());
        }
        let (title, why) = (text("title"), text("why"));
        if title.is_empty() || why.is_empty() {
            return Err("`title` and `why` are needed".into());
        }
        let Some(card) = QuestionCard::read(params) else {
            return Err("`question` needs at least one choice and the words of the Don't ask button".into());
        };
        let useful_until = Some(text("useful_until")).filter(|s| !s.is_empty());
        if useful_until.as_deref().is_some_and(|t| DateTime::parse_from_rfc3339(t).is_err()) {
            return Err("`useful_until` must be an RFC 3339 time".into());
        }
        Ok(Ask { question_id, title, why, subject: Some(text("subject")).filter(|s| !s.is_empty()), useful_until, card })
    }
}

/// The card's id: `question:<n>`, so the question's number is the card's.
pub fn notice_id(question_id: &str) -> String {
    format!("question:{question_id}")
}

pub fn announce(store: &Store, ask: &Ask, now: DateTime<Local>) -> serde_json::Value {
    let mut notice = serde_json::json!({
        "notice_id": notice_id(&ask.question_id),
        "family": "question",
        "title": ask.title,
        "why": ask.why,
        "attention": "interrupt",
        "question": { "choices": ask.card.choices, "never": ask.card.never },
    });
    if let Some(until) = &ask.useful_until {
        notice["useful_until"] = until.as_str().into();
    }
    if let Some(subject) = &ask.subject {
        notice["subject"] = subject.as_str().into();
    }
    store.add_os_notice_at(NAME, notice, now.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ipc_contracts::notifications::notice::Family;
    use yantrik_ipc_contracts::notifications::question::ask_params;

    fn test_store() -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("question-notice-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_file(&path);
        Store::open(path)
    }

    fn params() -> serde_json::Value {
        let choices: Vec<String> = ["Went well", "Not great", "Still waiting"].iter().map(|s| s.to_string()).collect();
        ask_params(7, "How did the interview go?", &choices, "Don't ask about interviews", "You told me you had an interview on Fri 18 Dec.", "interview", Some("2099-01-01T00:00:00+00:00"))
    }

    #[test]
    fn a_bad_request_is_refused() {
        assert!(Ask::parse(&params()).is_ok());
        for (key, bad) in [("question_id", "../x"), ("title", ""), ("why", ""), ("useful_until", "tomorrow")] {
            let mut p = params();
            p[key] = bad.into();
            assert!(Ask::parse(&p).is_err(), "{key}");
        }
        let mut p = params();
        p["question"]["choices"] = serde_json::json!([]);
        assert!(Ask::parse(&p).is_err());
    }

    #[test]
    fn the_card_is_a_question_with_its_answers_and_is_stored_once() {
        let store = test_store();
        let ask = Ask::parse(&params()).unwrap();
        let now = Local::now();
        let answer = announce(&store, &ask, now);
        assert_eq!(answer["stored"], true, "{answer}");
        let (title, card) = store.list().into_iter().find_map(|n| n.notice.map(|c| (n.title, c))).expect("a card");
        assert_eq!(title, "How did the interview go?");
        assert_eq!(card.notice_id, "question:7");
        assert_eq!(card.family, Family::Question);
        assert!(!card.family.is_obligation());
        let q = card.question.expect("its answers");
        assert_eq!(q.choices, ["Went well", "Not great", "Still waiting"]);
        assert_eq!(q.never, "Don't ask about interviews");
        assert_eq!(announce(&store, &ask, now)["duplicate"], true, "once per question");
    }

    #[test]
    fn a_minds_notice_cannot_carry_answers() {
        let store = test_store();
        let mut raw = serde_json::json!({ "notice_id": "q-1", "family": "question", "title": "How did it go?", "why": "w", "attention": "inbox" });
        raw["question"] = serde_json::json!({ "choices": ["a"], "never": "b" });
        let post = yantrik_ipc_contracts::notifications::notice::NoticePost {
            notice: raw,
            harness: yantrik_ipc_contracts::notifications::notice::NoticeHarness { id: "mind".into(), uid: Some(1), verified: "v".into(), name: "Mind".into(), program: String::new() },
            os_id: false,
        };
        let answer = store.add_notice(post, std::path::Path::new("/home/p"));
        assert_eq!(answer["stored"], true, "{answer}");
        let card = store.list().into_iter().find_map(|n| n.notice).expect("a card");
        assert!(card.question.is_none(), "a mind's answers are dropped");
        assert!(card.clamped.iter().any(|c| c == "question"));
    }
}
