//! The spent-quota card in the conversation (#1532): when a free account's day runs out under a
//! call, the gateway holds the call and this puts the question where the mind's own questions sit,
//! drawn by the same `QuestionCard`, in plain words: the options, "Wait until <time>", and "Switch
//! automatically from now on". An answer goes back to the held call, which carries on with the
//! same request. No key, address or status code is ever in the words.

use std::time::Duration;

use yantrik_gateway::cards::{Card, Choice, Why};
use yantrik_gateway::spent::first_auto;

/// The card's request id in the Lens, `quota-<card id>`: how an answer is told from a mind's.
pub(crate) const PREFIX: &str = "quota-";
/// The most characters of a button's label (the Lens clips a mind's the same).
const LABEL_CHARS: usize = 40;
/// The most models offered as buttons, beside the two buttons that are not models.
const MOST_MODELS: usize = 3;

/// What a button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Switch { model: String, auto: bool },
    Wait,
}

/// "7:00 pm", the clock time `resets_in` from `now` (seconds since the epoch), the person's own.
pub(crate) fn clock_words(now: i64, resets_in: Duration) -> String {
    use chrono::TimeZone;
    let at = now.saturating_add(resets_in.as_secs() as i64);
    chrono::Local.timestamp_opt(at, 0).single().map_or_else(|| "tomorrow".to_string(), |t| t.format("%-I:%M %P").to_string())
}

fn clip(text: &str) -> String {
    text.chars().take(LABEL_CHARS).collect()
}

/// The sentence the card opens with: what happened to the account, as it happened.
pub(crate) fn prompt(card: &Card) -> String {
    let name = card.provider.split(" (").next().unwrap_or(&card.provider).trim();
    match card.why {
        Why::FreeDay => format!("{name}'s free use for today is spent. Continue this answer on:"),
        Why::Day => format!("{name}'s allowance for today is used up. Continue this answer on:"),
        Why::NoCredit => format!("{name} has no credit left. Continue this answer on:"),
    }
}

/// What the card says of why the call is held, for the For you card.
fn reason(card: &Card) -> &'static str {
    match card.why {
        Why::FreeDay => "Its free use for today ran out while it was answering. The answer is held for about two minutes and carries on where you choose.",
        Why::Day => "Its allowance for today ran out while it was answering. The answer is held for about two minutes and carries on where you choose.",
        Why::NoCredit => "Its account has no credit left. The answer is held for about two minutes and carries on where you choose.",
    }
}

/// The wait button: with a clock time only when the account named a time, else "Not now".
fn wait_label(card: &Card, resets_at: &str) -> String {
    if card.named { clip(&format!("Wait until {resets_at}")) } else { "Not now".to_string() }
}

/// The buttons, in the order they are drawn, each with its label and what it does: the ranked
/// models, then the wait, then (when the first switch that may be automatic exists) the automatic one.
pub(crate) fn buttons(card: &Card, resets_at: &str) -> Vec<(String, Press)> {
    let mut out: Vec<(String, Press)> = card
        .options
        .iter()
        .take(MOST_MODELS)
        .map(|o| {
            let place = if o.local { "stays here" } else { "leaves this computer" };
            (clip(&format!("{} · {place}", o.provider)), Press::Switch { model: o.id.clone(), auto: false })
        })
        .collect();
    out.push((wait_label(card, resets_at), Press::Wait));
    if let Some(o) = first_auto(card.from_local, &card.options) {
        out.push((clip("Switch automatically from now on"), Press::Switch { model: o.id.clone(), auto: true }));
    }
    out
}

/// What pressing `label` on `card` does; `None` for a label the card does not have.
pub(crate) fn press_of(card: &Card, resets_at: &str, label: &str) -> Option<Press> {
    buttons(card, resets_at).into_iter().find(|(l, _)| l == label).map(|(_, p)| p)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The Lens's waiting questions with the spent-quota cards of the mind on screen added.
pub(crate) fn with_cards(mut questions: Vec<crate::QuestionRequest>) -> Vec<crate::QuestionRequest> {
    let Some(active) = crate::wire::harness::host().map(|h| h.active_id()) else { return questions };
    let name = crate::picker::mind_seen(&active).map(|m| m.name).unwrap_or_default();
    for card in super::pending_cards().into_iter().filter(|c| c.harness == active) {
        let at = clock_words(now(), card.resets_in);
        let labels: Vec<slint::SharedString> = buttons(&card, &at).into_iter().map(|(l, _)| l.into()).collect();
        questions.push(crate::QuestionRequest {
            agent: "".into(),
            mind: name.as_str().into(),
            request: format!("{PREFIX}{}", card.id).into(),
            prompt: prompt(&card).into(),
            options: slint::ModelRc::new(slint::VecModel::from(labels)),
            asked: "".into(),
            removes: "".into(),
            recommended: 0,
            in_reply: false,
        });
    }
    questions
}

/// The cards the Lens is not showing, as For you cards (#1532): a mind that is not on screen, or
/// the panel closed, so a held call is never waiting on a question nobody can see. Up to three
/// models take the card's first three buttons and the wait the last.
pub(crate) fn for_you_cards(active: &str, lens_open: bool) -> Vec<crate::NoticeCardData> {
    let mut out = Vec::new();
    for card in super::pending_cards().into_iter().filter(|c| !(c.harness == active && lens_open)) {
        let at = clock_words(now(), card.resets_in);
        let all = buttons(&card, &at);
        let model = |i: usize| all.iter().filter(|(_, p)| matches!(p, Press::Switch { auto: false, .. })).nth(i).map(|(l, _)| l.clone()).unwrap_or_default();
        let wait = all.iter().find(|(_, p)| *p == Press::Wait).map(|(l, _)| l.clone()).unwrap_or_default();
        let name = crate::picker::mind_seen(&card.harness).map(|m| m.name).unwrap_or_else(|| card.harness.clone());
        out.push(crate::NoticeCardData {
            id: format!("{PREFIX}{}", card.id).into(),
            title: format!("{name}'s answer is waiting on you").into(),
            body: prompt(&card).into(),
            why: reason(&card).into(),
            sender: name.into(),
            family: "Models".into(),
            action_label: model(0).into(),
            ask_label: model(1).into(),
            folder_label: model(2).into(),
            discard_label: wait.into(),
            interrupt: false,
            unread: true,
            note: "".into(),
            ..Default::default()
        });
    }
    out
}

/// A press on one of a For you card's four buttons (`slot` 0 to 2 the models, 3 the wait). `true`
/// when `id` was a spent-quota card's.
pub(crate) fn pressed_in_for_you(id: &str, slot: usize) -> bool {
    let Some(n) = id.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok()) else { return false };
    if let Some(card) = super::pending_cards().into_iter().find(|c| c.id == n) {
        let all = buttons(&card, &clock_words(now(), card.resets_in));
        let label = if slot == 3 {
            all.iter().find(|(_, p)| *p == Press::Wait)
        } else {
            all.iter().filter(|(_, p)| matches!(p, Press::Switch { auto: false, .. })).nth(slot)
        };
        if let Some((label, _)) = label {
            answered("", id, label);
        }
    }
    true
}

/// A press on a card's button. `true` when `request` was a spent-quota card's, answered or not.
/// Only a card the shell drew is one: it has no agent. A mind's own question that takes a
/// `quota-` id (the harness picks its ids) is the mind's, answered as the mind's, and never turns
/// a card's choice or a setting.
pub(crate) fn answered(agent: &str, request: &str, label: &str) -> bool {
    if !agent.is_empty() {
        return false;
    }
    let Some(id) = request.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok()) else { return false };
    let Some(card) = super::pending_cards().into_iter().find(|c| c.id == id) else { return true };
    let at = clock_words(now(), card.resets_in);
    let Some(press) = press_of(&card, &at, label.trim()) else { return true };
    let choice = match &press {
        Press::Switch { model, auto } => Choice::Switch { model: model.clone(), auto: *auto },
        Press::Wait => Choice::Wait,
    };
    match super::choose_card(id, choice) {
        Ok(()) => {
            if let Press::Switch { auto: true, .. } = press {
                super::auto::set(&card.harness, true);
            }
            tracing::info!(harness = %card.harness, wait = press == Press::Wait, "the person answered the spent-quota card");
        }
        Err(why) => tracing::info!(why, "the spent-quota card was not answered"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_gateway::spent::{Kind, SpentOption};

    fn option(id: &str, provider: &str, kind: Kind, local: bool) -> SpentOption {
        SpentOption { id: id.into(), provider: provider.into(), kind, local, room: None, order: 0 }
    }

    fn card(from_local: bool) -> Card {
        Card {
            id: 7,
            harness: "hermes".into(),
            provider: "Groq (free)".into(),
            from_local,
            resets_in: Duration::from_secs(3_600),
            why: Default::default(),
            named: true,
            need: 1,
            options: vec![option("aig/m", "AIG", Kind::Own, true), option("ovh/m", "OVHcloud (free)", Kind::Free, false)],
        }
    }

    #[test]
    fn the_card_says_what_happened_and_offers_each_choice_in_plain_words() {
        let c = card(false);
        assert_eq!(prompt(&c), "Groq's free use for today is spent. Continue this answer on:");
        let labels: Vec<String> = buttons(&c, "7:00 pm").into_iter().map(|(l, _)| l).collect();
        assert_eq!(
            labels,
            ["AIG · stays here", "OVHcloud (free) · leaves this computer", "Wait until 7:00 pm", "Switch automatically from now on"]
        );
        for l in &labels {
            assert!(l.chars().count() <= LABEL_CHARS && !l.contains("http") && !l.contains("sk-") && !l.contains("429"), "{l}");
        }
    }

    #[test]
    fn the_card_fits_what_happened_to_the_account() {
        let mut c = card(false);
        c.provider = "Groq".into();
        c.why = Why::Day;
        assert_eq!(prompt(&c), "Groq's allowance for today is used up. Continue this answer on:");
        assert!(!prompt(&c).contains("free use"));
        c.provider = "OpenAI".into();
        c.why = Why::NoCredit;
        assert_eq!(prompt(&c), "OpenAI has no credit left. Continue this answer on:");
        assert!(reason(&c).contains("no credit left") && !reason(&c).contains("free use"));
        c.why = Why::Day;
        assert!(reason(&c).contains("allowance for today") && !reason(&c).contains("free use"));
        c.why = Why::FreeDay;
        assert!(reason(&c).contains("free use"));
    }

    #[test]
    fn wait_until_is_offered_only_when_the_account_named_a_time() {
        let mut c = card(false);
        assert_eq!(buttons(&c, "7:00 pm").iter().find(|(_, p)| *p == Press::Wait).map(|(l, _)| l.as_str()), Some("Wait until 7:00 pm"));
        c.named = false;
        let b = buttons(&c, "7:00 pm");
        assert_eq!(b.iter().find(|(_, p)| *p == Press::Wait).map(|(l, _)| l.as_str()), Some("Not now"));
        assert_eq!(press_of(&c, "7:00 pm", "Not now"), Some(Press::Wait));
        assert!(b.iter().all(|(l, _)| !l.contains("7:00")));
    }

    #[test]
    fn the_automatic_button_is_never_there_for_a_switch_that_leaves_or_enters_this_computer() {
        // From a model on this computer: nothing is ever switched by itself.
        let from_home = buttons(&card(true), "7:00 pm");
        assert!(from_home.iter().all(|(_, p)| !matches!(p, Press::Switch { auto: true, .. })));
        // From a cloud account, the first automatic one is the cloud one, not the model on this network.
        let from_cloud = buttons(&card(false), "7:00 pm");
        assert_eq!(from_cloud.last().map(|(_, p)| p.clone()), Some(Press::Switch { model: "ovh/m".into(), auto: true }));
    }

    #[test]
    fn a_label_is_matched_to_what_it_does_and_an_unknown_one_to_nothing() {
        let c = card(false);
        assert_eq!(press_of(&c, "7:00 pm", "Wait until 7:00 pm"), Some(Press::Wait));
        assert_eq!(press_of(&c, "7:00 pm", "AIG · stays here"), Some(Press::Switch { model: "aig/m".into(), auto: false }));
        assert_eq!(press_of(&c, "7:00 pm", "Delete everything"), None);
    }

    #[test]
    fn the_wait_is_a_clock_time_the_person_reads() {
        let words = clock_words(1_764_000_000, Duration::from_secs(7_200));
        assert!(words.ends_with("am") || words.ends_with("pm"), "{words}");
        assert!(words.contains(':'), "{words}");
    }

    #[test]
    fn a_press_on_a_for_you_card_that_is_not_ours_is_left_alone_and_one_that_is_gone_is_taken() {
        assert!(!pressed_in_for_you("notice-12", 0));
        assert!(pressed_in_for_you("quota-424242", 3), "gone: still not a store notice");
    }

    #[test]
    fn a_press_on_something_that_is_not_a_quota_card_is_left_to_the_mind() {
        assert!(!answered("pi", "q-describe-1", "Yes"));
        assert!(answered("", "quota-999", "Wait until 7:00 pm"), "a card that is gone is still not a mind's question");
        assert!(!answered("hermes", "quota-999", "Switch automatically from now on"), "a mind's question that borrows the id is the mind's");
    }
}
