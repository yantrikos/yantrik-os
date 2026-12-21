//! Feeding the attention snapshot (#1708): every source is read on its own, never while another
//! source's lock is held, and folded by [`crate::attention`]. This file only reads and translates;
//! the rules (identity, de-duplication, order, copy) live in the pure module.

use std::collections::BTreeSet;

use crate::agents::model::Item;
use crate::attention::{self, AttentionItem, DecisionKey, DecisionKind, Destination, Reading, RecipeLink, Source};
use crate::App;

/// What the agents store holds that waits on the person: questions and terminal prompts, and the set
/// of agents that have any decision at all (so a recipe waiting on one adds nothing). `approved` are
/// the ids of approval cards still pending: a question carrying one is that approval, counted once.
pub struct AgentReading {
    pub questions: Vec<AttentionItem>,
    pub terminals: Vec<AttentionItem>,
    pub agents_with_a_decision: BTreeSet<String>,
}

pub fn read_agents(s: &crate::agents::Store, pending_cards: &BTreeSet<String>, jobs: &[(crate::agents::AgentId, String)]) -> AgentReading {
    let mut out = AgentReading { questions: Vec::new(), terminals: Vec::new(), agents_with_a_decision: BTreeSet::new() };
    for (n, a) in s.agents().iter().enumerate() {
        let id = a.meta.id.0.clone();
        if a.pending_approvals.iter().any(|r| pending_cards.contains(r)) {
            out.agents_with_a_decision.insert(id.clone());
        }
        if let Some(turn) = a.open_turn().filter(|_| a.retry.is_some()) {
            out.agents_with_a_decision.insert(id.clone());
            out.questions.push(AttentionItem {
                key: DecisionKey::Retry { agent: id.clone(), turn: turn.n },
                kind: DecisionKind::Retry,
                verified_actor: None,
                destination: Destination::Agents,
                shown_at: Some(n as u64),
                deadline: None,
            });
        }
        for turn in &a.turns {
            for item in &turn.items {
                let Item::Question(q) = item else { continue };
                // A companion action question rides an approval's id: that approval is the decision.
                if !q.waiting() || pending_cards.contains(&q.request) {
                    continue;
                }
                out.agents_with_a_decision.insert(id.clone());
                out.questions.push(AttentionItem {
                    key: DecisionKey::Question { agent: id.clone(), run: turn.n.to_string(), request: q.request.clone() },
                    kind: DecisionKind::Question,
                    verified_actor: attention::actor_of(&a.meta.id.0),
                    destination: Destination::Question,
                    shown_at: Some(n as u64),
                    deadline: None,
                });
            }
        }
    }
    for (i, (agent, job)) in jobs.iter().enumerate() {
        out.agents_with_a_decision.insert(agent.0.clone());
        out.terminals.push(AttentionItem {
            key: DecisionKey::Job { agent: agent.0.clone(), job: job.clone() },
            kind: DecisionKind::TerminalPrompt,
            verified_actor: None,
            destination: Destination::Terminal,
            shown_at: Some(i as u64),
            deadline: None,
        });
    }
    out
}

/// Gateway choices waiting: one decision per live card, however many surfaces draw it.
pub fn read_gateway() -> Reading {
    if !crate::gateway::running() {
        return Reading::NotConfigured;
    }
    Reading::Read(
        crate::gateway::pending_cards()
            .into_iter()
            .enumerate()
            .map(|(i, c)| AttentionItem {
                key: DecisionKey::Gateway(c.id.to_string()),
                kind: DecisionKind::GatewayChoice,
                verified_actor: None,
                destination: Destination::Gateway,
                shown_at: Some(i as u64),
                deadline: None,
            })
            .collect(),
    )
}

/// What the recipes wait on the person for. A direct question is its own decision; a wait on an
/// agent's own approval or question adds context to that decision (a link) and no second one; a wait
/// that cannot be linked stays visible as an item and marks the count incomplete.
pub fn read_recipes(views: Option<Vec<yantrik_companion::recipe_view::RecipeView>>, agents_with_a_decision: &BTreeSet<String>) -> (Reading, Vec<RecipeLink>, bool) {
    let Some(views) = views else { return (Reading::Pending, Vec::new(), false) };
    let (mut items, mut links, mut unlinked) = (Vec::new(), Vec::new(), false);
    for (i, v) in views.iter().enumerate() {
        let execution = (v.created_at as u64).to_string();
        let item = |step: String| AttentionItem {
            key: DecisionKey::Recipe { recipe: v.id.clone(), execution: execution.clone(), step },
            kind: DecisionKind::Recipe,
            // A recipe's title is model-written; the desk says only "A recipe needs your answer."
            verified_actor: None,
            destination: Destination::Recipe,
            shown_at: Some(i as u64),
            deadline: None,
        };
        if let (true, Some(q)) = (v.can.answer, v.question.as_ref()) {
            items.push(item(q.step.to_string()));
        } else if v.needs_you.is_some() {
            if !v.waiting_on.is_empty() && v.waiting_on.iter().all(|a| agents_with_a_decision.contains(a)) {
                // Context for decisions already counted (the agent's approval, question or prompt): the
                // recipe adds nothing of its own, so there is no item and no incompleteness.
                links.push(RecipeLink(DecisionKey::Approval(v.id.clone())));
            } else {
                unlinked = true;
                items.push(item("wait".into()));
            }
        }
    }
    (Reading::Read(items), links, unlinked)
}

/// The attached harnesses as (id, announced name, built-in), read here and never inside a store's
/// lock: the host has its own.
fn attached_names() -> Vec<(String, String, bool)> {
    crate::wire::harness::host().map(|h| h.list().into_iter().map(|e| (e.id, e.name, e.builtin)).collect()).unwrap_or_default()
}

/// Read every source, each on its own, and publish when the snapshot changed. Every pass revalidates
/// against the stores (an approval's expiry included: `approvals::cards` reports its effective status),
/// so an approval that expired while the screen was locked is gone when it opens, and nothing is
/// granted or renewed by looking.
pub fn refresh(ui: &App, jobs: &[(crate::agents::AgentId, String)]) {
    let gate_changed = attention::note_onboarding(ui.get_onboarding_step() > 0);
    let gate = attention::gate_now();
    if gate != attention::Gate::Open {
        // Nothing is read, drawn or kept while locked or private.
        if gate_changed {
            super::for_you::repaint_line(ui);
        }
        attention::publish(ui);
        return;
    }
    // Who may be named, taken from the host before any store is read or locked.
    attention::set_roster(attention::verified_names(&attached_names()));
    // Approvals first, alone: the store's lock is gone before the agents store is read.
    let cards = crate::approvals::cards();
    let pending: BTreeSet<String> = cards.iter().filter(|c| c.status == crate::approvals::Status::Pending).map(|c| c.id.clone()).collect();
    let mut changed = attention::feed_approvals(&cards);
    let agents = crate::agents::store().read(|s| read_agents(s, &pending, jobs));
    changed |= attention::feed(Source::Questions, Reading::Read(agents.questions));
    changed |= attention::feed(Source::Terminals, Reading::Read(agents.terminals));
    changed |= attention::feed(Source::Gateway, read_gateway());
    // A source that stayed unread past the deadline is down, not "checking".
    changed |= attention::expire();
    let (reading, links, unlinked) = read_recipes(crate::recipes::in_flight(), &agents.agents_with_a_decision);
    changed |= attention::feed_recipes(reading, links, unlinked);
    if changed {
        super::for_you::repaint_line(ui);
    }
    attention::publish(ui);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{AgentId, AgentMeta, Event, Provenance, Store};
    use yantrik_companion::recipe_view::{Controls, QuestionView, RecipeView};

    fn agent_asking(s: &mut Store, agent: &str, request: &str) -> AgentId {
        let a = AgentId(agent.to_string());
        s.upsert_agent(AgentMeta::new(a.clone(), "pi"));
        s.open_turn(&a, "do the thing");
        ask_more(s, &a, request);
        a
    }

    /// Another question from an agent already in a turn.
    fn ask_more(s: &mut Store, a: &AgentId, request: &str) {
        s.event(a, &Event::Request { request_id: request.into(), prompt: "Which?".into(), options: vec![], recommended: None }, Provenance::Reported);
    }

    fn recipe(id: &str, name: &str) -> RecipeView {
        RecipeView { id: id.into(), name: name.into(), status: "waiting".into(), ..Default::default() }
    }

    #[test]
    fn a_recipes_title_is_never_the_actor() {
        let mut v = recipe("r1", "Your bank");
        v.can = Controls { answer: true, ..Default::default() };
        v.question = Some(QuestionView { step: 2, text: "Which?".into(), choices: vec![], store_as: "x".into() });
        let (Reading::Read(items), _, _) = read_recipes(Some(vec![v]), &BTreeSet::new()) else { panic!("read") };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].verified_actor, None);
        assert_eq!(attention::headline(&items[0]), "A recipe needs your answer.");
    }

    #[test]
    fn a_recipe_waiting_on_an_agents_own_decision_adds_none() {
        let mut v = recipe("r1", "Digest");
        v.needs_you = Some("your Allow on the card".into());
        v.waiting_on = vec!["pi:1".into()];
        let with: BTreeSet<String> = ["pi:1".to_string()].into();
        let (reading, _, unlinked) = read_recipes(Some(vec![v.clone()]), &with);
        assert_eq!((reading, unlinked), (Reading::Read(Vec::new()), false));
        // The agent's decision is gone: the wait is no longer linked, and says so.
        let (reading, _, unlinked) = read_recipes(Some(vec![v]), &BTreeSet::new());
        assert!(unlinked);
        assert!(matches!(reading, Reading::Read(items) if items.len() == 1));
    }

    #[test]
    fn a_put_off_start_is_never_dropped() {
        // `waiting_on` is empty for a start put off (recipe_view), so it cannot be mistaken for a link.
        let mut v = recipe("r1", "Digest");
        v.needs_you = Some("a place: the desktop is running 6 agents".into());
        let (reading, _, unlinked) = read_recipes(Some(vec![v]), &["pi:1".to_string()].into());
        assert!(unlinked, "marks the count incomplete");
        assert!(matches!(reading, Reading::Read(items) if items.len() == 1), "and stays listed");
    }

    #[test]
    fn recipes_not_yet_published_are_pending_not_empty() {
        assert_eq!(read_recipes(None, &BTreeSet::new()).0, Reading::Pending);
    }

    #[test]
    fn two_questions_are_two_and_a_question_riding_an_approval_is_that_approval() {
        let mut s = Store::new();
        let a1 = agent_asking(&mut s, "pi:c-1", "q1");
        ask_more(&mut s, &a1, "q2");
        agent_asking(&mut s, "pi:c-2", "appr-7");
        let read = read_agents(&s, &["appr-7".to_string()].into(), &[]);
        assert_eq!(read.questions.len(), 2, "q1 and q2; appr-7 is the approval's, counted there");
        assert!(read.agents_with_a_decision.contains("pi:c-1"));
        // A terminal prompt is its own decision, and its agent has one.
        let job = read_agents(&s, &BTreeSet::new(), &[(AgentId("pi:c-3".into()), "j1".into())]);
        assert_eq!((job.terminals.len(), job.agents_with_a_decision.contains("pi:c-3")), (1, true));
    }

    #[test]
    fn an_asker_is_named_only_when_the_shell_can_vouch_for_the_name() {
        let names = attention::verified_names(&[
            ("companion".into(), "Yantrik".into(), true),
            ("a".into(), "Claude".into(), false),
            ("b".into(), "claude".into(), false),
            ("c".into(), "Hermes".into(), false),
            ("d".into(), "   ".into(), false),
        ]);
        assert_eq!(names.get("companion").map(String::as_str), Some("Yantrik"));
        assert_eq!(names.get("c").map(String::as_str), Some("Hermes"));
        assert!(!names.contains_key("a") && !names.contains_key("b"), "two harnesses announcing one name: neither is named");
        assert!(!names.contains_key("d"), "an empty name is no name");
    }

    #[test]
    fn a_lookalike_of_the_built_ins_or_anothers_name_is_never_named() {
        let built_in = "Yantrik Companion";
        // Every way the review found, and the ones a table of confusables cannot list.
        let impostors = [
            "Y\u{430}ntrik Companion",   // Cyrillic a
            "Yantrik Companion.",         // punctuation
            "\u{ff39}antrik Companion",   // fullwidth Y
            "\u{4ae}antrik Companion",    // Cyrillic Ү
            "\u{13a9}antrik Companion",   // Cherokee
            "Yantrik C\u{585}mpanion",    // Armenian o
            "Yantrik Compa\u{578}ion",    // Armenian n
            "Yantr\u{131}k Companion",    // dotless i
            "Yantrik Companio\u{3b7}",    // Greek eta
            "Yantrik Companio\u{2c9}",    // a letter nobody mapped: any non-ASCII stand-in
            "Yantrik C0mpanion",          // digit for a letter
            "Yantr1k Companion",
            "Yantrik Cornpanion",         // rn for m
            "yantrik   companion",        // case and spaces
            "\u{3a5}antrik Companion",    // capital Greek upsilon, drawn like Y
            "Yantrik Cor\u{578}panion",   // rn with an Armenian n
            "Yantrik Cor\u{3b7}panion",   // rn with a Greek eta
            "Yantrik Co\u{433}npanion",   // rn with a Cyrillic ge
            "Yantrik Companion\u{345}",   // a combining mark that counts as a letter
            "Yantrik Companion\u{363}",
        ];
        let mut entries: Vec<(String, String, bool)> = vec![("companion".into(), built_in.into(), true)];
        entries.extend(impostors.iter().enumerate().map(|(i, n)| (format!("x{i}"), (*n).to_string(), false)));
        entries.push(("plain".into(), "Pi".into(), false));
        entries.push(("hermes".into(), "Hermes".into(), false));
        let names = attention::verified_names(&entries);
        assert_eq!(names.get("companion").map(String::as_str), Some(built_in), "the built-in is never suppressed by an attacker's lookalike");
        for (i, n) in impostors.iter().enumerate() {
            assert!(!names.contains_key(&format!("x{i}")), "{n:?} looks like the built-in: neutral line");
        }
        assert_eq!(names.get("plain").map(String::as_str), Some("Pi"));
        assert_eq!(names.get("hermes").map(String::as_str), Some("Hermes"));
        // Two attached minds that look alike: neither is named; one whose look is nobody else's still is.
        let two = attention::verified_names(&[
            ("a".into(), "Hermes".into(), false),
            ("b".into(), "H\u{3b5}rm\u{3b5}s".into(), false),
            ("c".into(), "Mind 1".into(), false),
            ("d".into(), "Mind 2".into(), false),
        ]);
        assert!(!two.contains_key("a") && !two.contains_key("b"));
        // "rn" spelt with a stand-in for the n: both names are put aside, as with the plain pair.
        let rn = attention::verified_names(&[("a".into(), "Hermes".into(), false), ("b".into(), "Herr\u{578}es".into(), false)]);
        assert!(rn.is_empty(), "{rn:?}");
        // Capital Greek eta drawn as the H it is: the two names fold to one, so neither can be told from
        // the other and neither is named.
        let eta = attention::verified_names(&[("a".into(), "Hermes".into(), false), ("b".into(), "\u{397}ermes".into(), false)]);
        assert!(eta.is_empty(), "{eta:?}");
        // A stand-in the table does not know: only the imitation is put aside, because the stand-in is judged
        // on the character as written, so a table gap cannot hide it.
        let gap = attention::verified_names(&[("a".into(), "Hermes".into(), false), ("b".into(), "\u{2c9}ermes".into(), false)]);
        assert!(gap.contains_key("a") && !gap.contains_key("b"), "{gap:?}");
        assert!(attention::looks_like("\u{2c9}ermes", "Hermes"), "an unmapped non-ASCII stand-in is still judged alike");
        // A digit on either side against a letter: both names are put aside. A digit against a digit is a
        // different number.
        for pair in [("Agent 007", "Agent OO7"), ("Mind 1", "Mind l"), ("Mind 1", "Mind I"), ("Pi", "P1"), ("Hermes", "Herm3s")] {
            let names = attention::verified_names(&[("a".into(), pair.0.into(), false), ("b".into(), pair.1.into(), false)]);
            assert!(names.is_empty(), "{pair:?} are alike, neither is named: {names:?}");
        }
        assert!(two.contains_key("c") && two.contains_key("d"), "Mind 1 and Mind 2 are different names, not lookalikes");
    }

    #[test]
    fn what_a_gated_describe_says_is_what_a_fresh_session_says() {
        let room = crate::wire::agents::workroom_gated(false);
        assert_eq!((room["page"].as_str(), room["requests"].as_u64(), room["working"].as_u64(), room["runs_finished"].as_u64()), (Some("workroom"), Some(0), Some(0), Some(0)));
        assert_eq!((room["minds"].as_array().map(Vec::len), room["desks"].as_array().map(Vec::len), room["requests_waiting"].as_array().map(Vec::len)), (Some(0), Some(0), Some(0)));
        let agents = attention::neutral::agents();
        assert_eq!((agents["needs_you"].as_u64(), agents["agents"].as_array().map(Vec::len)), (Some(0), Some(0)));
        let recipes = crate::recipes::for_describe_gated();
        assert_eq!((recipes["loaded"].as_bool(), recipes["in_flight"].as_u64(), recipes["waiting_for_you"].as_u64()), (Some(false), Some(0), Some(0)));
        assert_eq!(attention::neutral::turns()["open_turns"], serde_json::json!([]));
        assert_eq!(attention::neutral::empty_list(), serde_json::json!([]));
    }

    /// The Lens is drawn on the desktop only, so a chip click for a gateway choice goes to the desktop
    /// first, as the dock and Super do (#219, #241), puts the app grid away, then opens it. From
    /// Agents or Recipes it would otherwise open a Lens nobody can see and leave `lens-open` true.
    #[test]
    fn the_chip_click_for_a_gateway_choice_goes_to_the_desktop_before_it_opens_the_lens() {
        const APP: &str = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        let from = APP.find("AttentionState.destination == \"gateway\"").expect("the gateway branch of the chip click");
        let rest = &APP[from..];
        // The branch ends where the next `else` begins, however long it grows.
        let branch = &rest[..rest.find("} else {").expect("the gateway branch is followed by the last else")];
        let screen = branch.find("if (root.current-screen != 1)").expect("it checks the screen");
        let go = branch.find("root.navigate(1)").expect("it goes to the desktop");
        let grid = branch.find("root.app-grid-open = false").expect("it puts the app grid away");
        let open = branch.find("root.lens-open = true").expect("it opens the Lens");
        let ask = branch.find("root.open-lens()").expect("it tells the shell");
        assert!(screen < go && go < grid && grid < open && open < ask, "desktop, grid, then the Lens. As written:\n{branch}");
    }

    /// The gated `overlay`, `inbox` and `notifications` keep every key of the live shape with nothing in
    /// it, and each `describe` takes the gate before it reads anything.
    #[test]
    fn the_gated_overlay_inbox_and_notifications_keep_their_keys_and_gate_first() {
        let keys = |v: &serde_json::Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
        assert_eq!(keys(&crate::wire::shell_overlays::OverlayCoordinator::describe_gated()), ["blocked_by_approval", "child", "focus", "kind", "open"]);
        let inbox = crate::wire::for_you::describe_gated();
        assert_eq!(keys(&inbox), ["count", "desk", "newest", "unread"]);
        assert_eq!((inbox["count"].as_u64(), inbox["unread"].as_u64(), inbox["newest"].as_array().map(Vec::len)), (Some(0), Some(0), Some(0)));
        let notices = crate::wire::notifications::describe_summary_gated();
        assert_eq!(keys(&notices), ["latest", "service", "showing", "unread"]);
        assert_eq!((notices["unread"].as_u64(), notices["showing"].as_u64(), notices["latest"].as_array().map(Vec::len)), (Some(0), Some(0), Some(0)));
        // Each one takes the gate before it reads a store, a mirror or a property of the shell.
        for (src, head) in [
            (include_str!("shell_overlays.rs"), "pub(crate) fn describe(ui: &App)"),
            (include_str!("for_you.rs"), "pub fn describe(ahead_drawn: usize)"),
            (include_str!("notifications.rs"), "pub fn describe_summary()"),
        ] {
            let body = &src[src.find(head).unwrap()..];
            let gate = body.find("crate::attention::describe_gated()").expect("it takes the gate");
            for reads in ["with_mirror(", "open_now(", "get_pending_approvals", "a_mind_is_calling"] {
                assert!(body.find(reads).map_or(true, |at| gate < at), "{head}: the gate comes before {reads}");
            }
        }
    }
}
