//! The question of a search that costs money (#2121, step 2): "Search with your Claude account? A search costs about 1 cent. The words you
//! search for go to Claude." with three answers, drawn where the mind's own questions sit (and as a For you card when the Lens is not
//! showing), once per account, in every mode: it is about money. No search at that account is sent before it is answered.
//!
//! The answer is kept with the account ([`crate::ai_accounts::search_paid`]): "Yes, from now on" and "No, use the free engines" stay,
//! "Only this time" is for the one search that waited for it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use yantrik_gateway::account_search_price::{self as price, Consent, ANSWERS};

use crate::ai_accounts::search_paid;

/// The card's request id in the Lens, `paidsearch-<n>`: how an answer is told from a mind's.
pub(crate) const PREFIX: &str = "paidsearch-";
/// How long the question waits for an answer: as long as a card of this kind lives.
const WAITS: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    FromNowOn,
    OnlyThisTime,
    No,
}

impl Answer {
    /// The answer a button's label stands for.
    pub(crate) fn of(label: &str) -> Option<Answer> {
        match ANSWERS.iter().position(|a| *a == label.trim())? {
            0 => Some(Answer::FromNowOn),
            1 => Some(Answer::OnlyThisTime),
            _ => Some(Answer::No),
        }
    }

    fn at(slot: usize) -> Option<Answer> {
        Answer::of(ANSWERS.get(slot)?)
    }
}

struct Open {
    id: u64,
    account: String,
    tx: mpsc::Sender<Answer>,
}

static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn open() -> std::sync::MutexGuard<'static, Vec<Open>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A question that is on the screen and waited on. Gone from the screen when this is dropped.
pub(crate) struct Asked {
    id: u64,
    account: String,
    rx: mpsc::Receiver<Answer>,
}

/// Put the question of `account` on the screen. Never waits.
pub(crate) fn raise(account: &str) -> Asked {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    open().push(Open { id, account: account.to_string(), tx });
    Asked { id, account: account.to_string(), rx }
}

impl Drop for Asked {
    fn drop(&mut self) {
        open().retain(|o| o.id != self.id);
    }
}

impl Asked {
    pub(crate) fn press(&self, words: &str, answer: Answer) -> price::Press {
        price::Press::new(&self.account, words, answer == Answer::OnlyThisTime)
    }

    /// The person's answer; `None` when nobody is waiting for the search any more (`wanted`) or no one answered in time.
    pub(crate) fn wait(&self, wanted: &dyn Fn() -> bool) -> Option<Answer> {
        let until = std::time::Instant::now() + WAITS;
        while wanted() && std::time::Instant::now() < until {
            if let Ok(answer) = self.rx.recv_timeout(Duration::from_millis(250)) {
                return Some(answer);
            }
        }
        None
    }

    /// Keep what `answer` says with the account, and tell the gateway's look-up that the place may have changed.
    pub(crate) fn settle(&self, answer: Answer) -> Result<(), String> {
        // Do not overwrite a decision made in Settings while the card was open.
        if super::GATEWAY.get().and_then(|g| g.search_question()).as_deref() != Some(self.account.as_str()) {
            return Err("the account or its search choice changed. Ask again".into());
        }
        let consent = match answer {
            Answer::FromNowOn => Some(Consent::Always),
            Answer::No => Some(Consent::Never),
            Answer::OnlyThisTime => None,
        };
        let kept = consent.map_or(Ok(()), |c| search_paid::set_answer(&search_paid::path(), &self.account, c));
        super::search::look_up();
        kept
    }
}

/// The question, on the screen, when the search that would be made is one that costs money and the person has not answered yet.
pub(crate) fn due() -> Option<Asked> {
    super::search::question().map(|account| raise(&account))
}

/// What the question says, for a card.
fn prompt(account: &str) -> String {
    format!("Claude · {account} — {}", price::question())
}

/// The Lens's waiting questions with the question of money added.
pub(crate) fn with_card(mut questions: Vec<crate::QuestionRequest>) -> Vec<crate::QuestionRequest> {
    let Some(active) = crate::wire::harness::host().map(|h| h.active_id()) else { return questions };
    let name = crate::picker::mind_seen(&active).map(|m| m.name).unwrap_or_default();
    for o in open().iter() {
        let labels: Vec<slint::SharedString> = ANSWERS.iter().map(|l| (*l).into()).collect();
        questions.push(crate::QuestionRequest {
            agent: "".into(),
            mind: name.as_str().into(),
            request: format!("{PREFIX}{}", o.id).into(),
            prompt: prompt(&o.account).into(),
            options: slint::ModelRc::new(slint::VecModel::from(labels)),
            asked: "".into(),
            removes: "".into(),
            recommended: 0,
            in_reply: false,
        });
    }
    questions
}

/// The question as a For you card while the Lens is not open, so that a search is never waiting on a question nobody can see: the three
/// answers take the card's first three buttons.
pub(crate) fn for_you_cards(lens_open: bool) -> Vec<crate::NoticeCardData> {
    if lens_open {
        return Vec::new();
    }
    open()
        .iter()
        .map(|o| crate::NoticeCardData {
            id: format!("{PREFIX}{}", o.id).into(),
            title: "A web search waits on you".into(),
            body: prompt(&o.account).into(),
            why: "A search at this account costs money, so it is asked once before the first one.".into(),
            sender: "Web search".into(),
            family: "Models".into(),
            action_label: ANSWERS[0].into(),
            ask_label: ANSWERS[1].into(),
            folder_label: ANSWERS[2].into(),
            discard_label: "".into(),
            interrupt: false,
            unread: true,
            note: "".into(),
            ..Default::default()
        })
        .collect()
}

fn give(id: u64, answer: Answer) {
    if let Some(o) = open().iter().find(|o| o.id == id) {
        let _ = o.tx.send(answer);
    }
}

/// A press on a button of a For you card (`slot` 0 to 2). `true` when `id` was the question's.
pub(crate) fn pressed_in_for_you(id: &str, slot: usize) -> bool {
    let Some(n) = id.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok()) else { return false };
    if let Some(answer) = Answer::at(slot) {
        give(n, answer);
    }
    true
}

/// A press on a button of the Lens. `true` when `request` was the question's, answered or not. Only a card the shell drew is one: it has no
/// agent; a mind's own question that takes this id is the mind's.
pub(crate) fn answered(agent: &str, request: &str, label: &str) -> bool {
    if !agent.is_empty() {
        return false;
    }
    let Some(n) = request.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok()) else { return false };
    if let Some(answer) = Answer::of(label) {
        give(n, answer);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_one_of_the_three_answers_and_nothing_else() {
        assert_eq!(Answer::of("Yes, from now on"), Some(Answer::FromNowOn));
        assert_eq!(Answer::of(" Only this time "), Some(Answer::OnlyThisTime));
        assert_eq!(Answer::of("No, use the free engines"), Some(Answer::No));
        assert_eq!(Answer::of("Allow"), None);
        assert_eq!((Answer::at(0), Answer::at(1), Answer::at(2), Answer::at(3)), (Some(Answer::FromNowOn), Some(Answer::OnlyThisTime), Some(Answer::No), None));
    }

    #[test]
    fn a_pressed_answer_reaches_the_search_that_waits_and_a_mind_cannot_press_it() {
        let asked = raise("claude");
        assert_ne!(prompt("work"), prompt("home"));
        let request = format!("{PREFIX}{}", asked.id);
        assert!(!answered("some-mind", &request, "Yes, from now on"), "a mind's own question that borrows the id is the mind's");
        assert!(answered("", &request, "Only this time"));
        assert_eq!(asked.wait(&|| true), Some(Answer::OnlyThisTime));
        drop(asked);
        assert!(open().iter().all(|o| format!("{PREFIX}{}", o.id) != request), "gone from the screen once the search has it");
    }

    #[test]
    fn a_search_that_is_no_longer_wanted_does_not_wait() {
        let asked = raise("claude");
        assert_eq!(asked.wait(&|| false), None);
    }
}
