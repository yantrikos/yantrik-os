//! The Lens's conversation, put back when the Lens opens empty (#246).
//!
//! The Lens used to start every shell blank: `messages` is a fresh model at startup and nothing
//! filled it, so an update, a crash or a deploy wiped the chat a person was in the middle of. The
//! conversation was never lost. The Agents store keeps every turn of it, the Lens's own included
//! (`<mind>:main`, one line per turn in `~/.local/share/yantrik/agents`), and the Agents screen
//! shows it. The Lens just never read it. This reads it: the last turns of the answering mind's
//! conversation, as the bubbles the Lens draws. The request goes in a bubble of its own; the
//! reply carries its text as markdown blocks and each tool call as the card it was.

use slint::{Model, ModelRc, SharedString, VecModel};

use crate::agents::model::{Item, Turn};
use crate::{App, ContentBlock, MessageData, ToolCallData};

/// How many of the latest turns the Lens puts back: enough to see where the conversation was,
/// few enough that the Lens opens at the bottom of it rather than a day ago.
pub const RESTORED_TURNS: usize = 12;

/// The bubbles for the last `limit` turns of a conversation, oldest first, each reply signed by
/// `mind`, whose conversation it is. No reply names a model here: see [`bubbles_answered_by`].
#[cfg(test)]
pub fn bubbles(turns: &[Turn], limit: usize, mind: &str) -> Vec<MessageData> {
    bubbles_answered_by(turns, limit, mind, |_| String::new())
}

/// [`bubbles`], each reply naming the model `model_of` says answered its turn: a past answer keeps
/// the model that answered it, across a restart (#1162).
pub fn bubbles_answered_by<T: std::borrow::Borrow<Turn>>(turns: &[T], limit: usize, mind: &str, model_of: impl Fn(&Turn) -> String) -> Vec<MessageData> {
    let start = turns.len().saturating_sub(limit);
    let mut out = Vec::new();
    for turn in turns[start..].iter().map(|t| -> &Turn { std::borrow::Borrow::borrow(t) }) {
        if !turn.prompt.trim().is_empty() {
            out.push(MessageData {
                run: Default::default(),
                role: "user".into(),
                content: turn.prompt.as_str().into(),
                is_streaming: false,
                blocks: ModelRc::default(),
                mind: Default::default(),
                model: Default::default(),
            });
        }
        let (content, blocks) = reply(turn);
        if !blocks.is_empty() {
            out.push(MessageData {
                run: Default::default(),
                role: "assistant".into(),
                content: content.into(),
                is_streaming: false,
                blocks: ModelRc::new(VecModel::from(blocks)),
                mind: mind.into(),
                model: model_of(turn).into(),
            });
        }
    }
    out
}

/// A turn's reply as the Lens draws one: its text, and the blocks the bubble renders.
fn reply(turn: &Turn) -> (String, Vec<ContentBlock>) {
    let mut text = Vec::new();
    let mut blocks = Vec::new();
    // The calls go above the words, as a reply's timeline does: never in the middle of them.
    let mut steps = Vec::new();
    let mut saves = 0;
    // Where the list numbering starts afresh: a call between two pieces of text breaks a list, as
    // the tool block between them does live.
    let mut segment = 0;
    for item in &turn.items {
        if !matches!(item, Item::Card(_)) {
            saves = 0;
        }
        match item {
            Item::Text(capped) => {
                let said = capped.text();
                if said.trim().is_empty() {
                    continue;
                }
                blocks.extend(crate::markdown_blocks::content_blocks(crate::markdown::parse_blocks(&said)));
                text.push(said);
            }
            // A step of the reply's timeline, in the Lens's words, as the reply had it live.
            Item::Card(card) => {
                crate::markdown_blocks::number_lists(&mut blocks[segment..]);
                segment = blocks.len();
                crate::wire::lens_timeline::restored_step(&mut steps, &mut saves, card);
            }
            // What the mind was told of the person's day is for the mind, and openable in Agents: the Lens did not
            // show it while the reply was made, and does not after a restart (seen on VM 541, 24 December 2026).
            Item::Note(note) if note.starts_with("Told: ") => {}
            Item::Note(note) => blocks.push(line(note)),
            // Never the question's words: a bubble is a copy the Lens keeps on screen, which an
            // erasure of them could not reach. The question itself is in Agents.
            Item::Question(q) => blocks.push(line(&match (q.answer.as_str(), q.closed.as_str()) {
                ("", "") => "Asked you a question (in Agents)".to_string(),
                ("", why) => format!("Asked you a question (in Agents; not answered: {why})"),
                (answer, _) => format!("Asked you a question (in Agents; you answered: {answer})"),
            })),
            Item::Approval(approval) => {
                let record = approval.record.as_str();
                let record = if record.trim().is_empty() { approval.what.as_str() } else { record };
                blocks.push(line(record));
            }
            // Folded in the Agents pane, and not part of what was said.
            Item::Thinking(_) => {}
        }
    }
    // A turn still open in the saved session did not finish while the shell was there to see
    // it: the shell stopped mid-answer. Say so rather than leave a reply that just ends.
    if turn.open() && !turn.prompt.trim().is_empty() {
        blocks.push(line("This had not finished when the desktop last stopped; what came of it is in Agents."));
    }
    // A list a turn split across text items counts on through them. Numbered before the trail
    // lines go, so a call between two lists breaks them here as it does live.
    crate::markdown_blocks::number_lists(&mut blocks[segment..]);
    // A reply's own trail lines are the same calls told again; the store's are kept.
    blocks.retain(|b| b.block_type != "tool");
    let mut steps = crate::wire::lens_timeline::blocks(&steps);
    steps.extend(blocks);
    (text.join("\n\n"), steps)
}

fn line(text: &str) -> ContentBlock {
    ContentBlock { block_type: "text".into(), text: text.into(), styled: slint::StyledText::from_plain_text(text), ..Default::default() }
}

/// Fill an empty Lens with the answering mind's conversation. Says how many bubbles it put back:
/// none when the Lens already holds a conversation, when the built-in companion is answering (its
/// conversation is not an agent's), or when the mind has said nothing yet.
pub fn restore_if_empty(ui: &App) -> usize {
    // Once per shell start: the empty Lens this is for is the one a start leaves. An empty Lens
    // later is one the person emptied with New chat (#246), and filling it again would undo the
    // press the next time the Lens opened.
    static TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if TRIED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return 0;
    }
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<MessageData>>() else {
        return 0;
    };
    if model.row_count() > 0 {
        return 0;
    }
    let Some(host) = crate::wire::harness::host() else {
        return 0;
    };
    let agent = crate::agents::feed::main_agent(&host.active_id());
    // A reply keeps the model that answered it, read from the gateway's call log (it is on disk, so
    // it survives the restart this is for). A mind off the gateway has no rows, and names none.
    let calls = crate::gateway::log().recent();
    let mind_id = host.active_id();
    let accounts: Vec<String> = crate::ai_accounts::accounts().into_iter().map(|a| a.id).collect();
    let restored = crate::agents::store()
        .read(|s| {
            s.agent(&agent).map(|a| {
                // What follows the last New chat, and nothing a program asked that the person did not see.
                let known: Vec<_> = a.turns.iter().filter(|t| s.stands_in_the_lens(&agent, t.n)).collect();
                bubbles_answered_by(&known, RESTORED_TURNS, &a.meta.mind, |t| {
                    // The call this very turn ended on (`answered_turns`), never one found by time.
                    let rid = crate::answered_turns::ledger().call_of(&agent.0, t.n);
                    crate::answered_turns::model_of_call(&calls, &mind_id, rid, |id| accounts.iter().any(|a| a == id))
                })
            })
        })
        .unwrap_or_default();
    for bubble in &restored {
        model.push(bubble.clone());
    }
    if !restored.is_empty() {
        tracing::info!(agent = %agent.0, bubbles = restored.len(), "The Lens opened on its saved conversation");
    }
    restored.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::model::{Capped, Card, Provenance};

    fn capped(text: &str) -> Capped {
        let mut c = Capped::new(4096, 65536);
        c.push(text.as_bytes());
        c
    }

    fn turn(n: u64, prompt: &str, items: Vec<Item>, ended: bool) -> Turn {
        Turn {
            n,
            prompt: prompt.into(),
            started: 100 + n,
            ended: ended.then_some(200 + n),
            ok: ended.then_some(true),
            lost: false, origin: Default::default(),
            items,
            events: false,
            trail_seq: 0,
        }
    }

    fn kinds(m: &MessageData) -> Vec<String> {
        m.blocks.iter().map(|b| b.block_type.to_string()).collect()
    }

    #[test]
    fn restored_desktop_steps_leave_the_receipt_in_the_card() {
        let mut c = Card::new("c1", "os_act", "shell.time_in", serde_json::json!({"args":{"city":"Tokyo"}}), Provenance::Reported, 150);
        c.state = crate::agents::model::CallState::Ok;
        c.summary = "accepted: True, settled: True".into();
        let (_, blocks) = reply(&turn(1, "Time?", vec![Item::Card(c)], true));
        assert_eq!(blocks[0].text, "Looked up the time in Tokyo");
    }

    #[test]
    fn restored_memory_saves_match_the_live_timeline() {
        let saves = (0..16).map(|n| {
            let mut c = Card::new(&format!("c{n}"), "memory_remember", "", serde_json::Value::Null, Provenance::Reported, 150);
            c.state = crate::agents::model::CallState::Ok;
            c.summary = "{\n  \"saved\": true\n}".into();
            Item::Card(c)
        });
        let (_, blocks) = reply(&turn(1, "Remember", saves.collect(), true));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text, "Saved 16 facts to memory");
    }

    #[test]
    fn a_turn_becomes_the_request_and_the_reply_with_its_calls_as_steps_above_the_words() {
        let card = Card::new(
            "c1",
            "os_act",
            "notes.create",
            serde_json::json!({"app": "notes", "action": "create", "title": "Market status"}),
            Provenance::Reported,
            150,
        );
        let turns = vec![turn(
            1,
            "Create a note for tomorrow's market status meeting",
            vec![Item::Card(card), Item::Text(capped("Done. **Market status** is in Notes:\n\n- agenda\n- owners"))],
            true,
        )];
        let b = bubbles(&turns, RESTORED_TURNS, "Yantrik Mind");
        assert_eq!(b.len(), 2, "the request and the reply");
        assert_eq!(b[0].role, "user");
        assert_eq!(b[0].content, "Create a note for tomorrow's market status meeting");
        assert_eq!(b[1].role, "assistant");
        assert!(!b[1].is_streaming, "a restored reply is finished, not streaming");
        assert_eq!(kinds(&b[1]), vec!["step", "text", "item", "item"], "the call as a step of the timeline, then the text as markdown, a list entry by entry");
        let step = b[1].blocks.row_data(0).unwrap();
        assert!(!step.text.contains("os_act"), "said in the Lens's words: {}", step.text);
        let call = step.call;
        assert_eq!(call.name, "os_act");
        assert!(call.summary.contains("notes.create"), "the card's line names what it touched: {}", call.summary);
    }

    #[test]
    fn what_the_mind_was_told_of_the_day_is_not_part_of_the_reply_after_a_restart() {
        let told = "Told: what's going on (1 item)
What's going on for the person: - dentist, Mon 28 Dec, 09:00";
        let b = bubbles(&[turn(1, "events on 9 december", vec![Item::Note(told.into()), Item::Text(capped("Three events."))], true)], RESTORED_TURNS, "Yantrik Mind");
        assert_eq!(kinds(&b[1]), vec!["text"]);
        // Any other note is still said.
        let b = bubbles(&[turn(1, "hi", vec![Item::Note("Erased 9 places.".into()), Item::Text(capped("Hello."))], true)], RESTORED_TURNS, "Yantrik Mind");
        assert_eq!(b[1].blocks.row_count(), 2);
    }

    /// A turn's list can be split across its text items (a Hermes turn holds many). Put back from
    /// the store, each piece is parsed alone, and the list still counts on through them (#1346).
    #[test]
    fn a_numbered_list_split_across_text_items_is_numbered_in_order() {
        let items = vec![Item::Text(capped("Steps:\n\n1. open it")), Item::Text(capped("1. close it")), Item::Text(capped("3. leave"))];
        let b = bubbles(&[turn(1, "how", items, true)], RESTORED_TURNS, "Yantrik Mind");
        let marks: Vec<String> = b[1].blocks.iter().filter(|x| x.block_type == "item").map(|x| x.marker.to_string()).collect();
        assert_eq!(marks, vec!["1.", "2.", "3."]);
    }

    /// A call between two lists breaks them, in the restored view as in the live one: both read
    /// 1. 2. and again 1. 2., never 1. 2. 3. 4.
    #[test]
    fn a_call_between_two_lists_restarts_the_numbering_live_and_restored() {
        let card = Card::new("c1", "os_act", "notes.create", serde_json::json!({"app": "notes", "action": "create"}), Provenance::Reported, 150);
        let items = vec![
            Item::Text(capped("1. a\n2. b")),
            Item::Card(card),
            Item::Text(capped("1. c\n2. d")),
        ];
        let b = bubbles(&[turn(1, "how", items, true)], RESTORED_TURNS, "Yantrik Mind");
        let marks: Vec<String> = b[1].blocks.iter().filter(|x| x.block_type == "item").map(|x| x.marker.to_string()).collect();
        assert_eq!(marks, vec!["1.", "2.", "1.", "2."], "restored");
        // The same reply live: the call's block sits between the two lists.
        let live = crate::markdown_blocks::content_blocks(crate::markdown::parse_blocks("1. a\n2. b\n⚙️ os_act\n1. c\n2. d"));
        let marks: Vec<String> = live.iter().filter(|x| x.block_type == "item").map(|x| x.marker.to_string()).collect();
        assert_eq!(marks, vec!["1.", "2.", "1.", "2."], "live");
    }

    #[test]
    fn only_the_latest_turns_come_back_oldest_first() {
        let turns: Vec<Turn> = (1..=20).map(|n| turn(n, &format!("question {n}"), vec![Item::Text(capped("answer"))], true)).collect();
        let b = bubbles(&turns, 3, "Yantrik Mind");
        let asked: Vec<String> = b.iter().filter(|m| m.role == "user").map(|m| m.content.to_string()).collect();
        assert_eq!(asked, vec!["question 18", "question 19", "question 20"]);
    }

    #[test]
    fn a_turn_the_shell_stopped_in_the_middle_of_says_so() {
        let turns = vec![turn(1, "create a small town model", vec![Item::Text(capped("Starting on the terrain."))], false)];
        let b = bubbles(&turns, RESTORED_TURNS, "Yantrik Mind");
        let last = b[1].blocks.row_data(b[1].blocks.row_count() - 1).unwrap();
        assert!(last.text.contains("had not finished"), "the reply ends by saying it was cut off: {}", last.text);
    }

    #[test]
    fn a_turn_with_nothing_said_draws_no_empty_reply() {
        let turns = vec![turn(1, "hello", vec![Item::Thinking(capped("hmm"))], true)];
        let b = bubbles(&turns, RESTORED_TURNS, "Yantrik Mind");
        assert_eq!(b.len(), 1, "the request alone; thinking is not a reply");
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    fn turn_at(started: u64, ended: Option<u64>) -> Turn {
        Turn { n: 1, prompt: "hi".into(), started, ended, ok: ended.map(|_| true), lost: false, origin: Default::default(), items: Vec::new(), events: false, trail_seq: 0 }
    }

    /// #1162: a restored reply carries the model of the call its turn was tied to, and the request
    /// carries none. Which call that is is `answered_turns`'s to say, and tested there.
    #[test]
    fn restored_replies_carry_the_model_and_the_requests_do_not() {
        let mut t = turn_at(100, Some(120));
        t.items.push(Item::Text({
            let mut c = crate::agents::model::Capped::new(4096, 65536);
            c.push(b"Done.");
            c
        }));
        let b = bubbles_answered_by(&[t], RESTORED_TURNS, "Hermes Agent", |_| "deepseek-v4.1-flash".to_string());
        assert_eq!((b[0].role.as_str(), b[0].model.as_str()), ("user", ""));
        assert_eq!((b[1].role.as_str(), b[1].model.as_str(), b[1].mind.as_str()), ("assistant", "deepseek-v4.1-flash", "Hermes Agent"));
    }
}
