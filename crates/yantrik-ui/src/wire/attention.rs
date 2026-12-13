//! Feeding the attention snapshot (#1708): every source is read on its own, never while another
//! source's lock is held, and folded by [`crate::attention`]. This file only reads and translates;
//! the rules (identity, de-duplication, order, copy) live in the pure module.

use std::collections::BTreeSet;

use crate::agents::model::Item;
use crate::attention::{self, AttentionItem, DecisionKey, DecisionKind, Destination, Reading, RecipeLink, Source};
use crate::App;

/// The mind's name as the shell knows it (the harness that holds the agent), never a title the agent
/// or a model wrote.
fn mind_of(harness: &str) -> Option<String> {
    let name = crate::notification_groups::mind_name(&crate::answering::mind_name(harness));
    (!name.trim().is_empty()).then_some(name)
}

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
                    verified_actor: mind_of(a.meta.id.harness()),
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
            verified_actor: Some(v.name.clone()).filter(|n| !n.trim().is_empty()),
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

/// What the shell is doing around the read: a locked or onboarding desktop shows nothing, Private
/// shows only that it is on.
fn gate_now(ui: &App) -> attention::Gate {
    if crate::session_lock::is_locked() || ui.get_onboarding_step() > 0 {
        attention::Gate::Locked
    } else if crate::private_mode::is_on() {
        attention::Gate::Private
    } else {
        attention::Gate::Open
    }
}

/// Read every source, each on its own, and publish when the snapshot changed. Every pass revalidates
/// against the stores (an approval's expiry included: `approvals::cards` reports its effective status),
/// so an approval that expired while the screen was locked is gone when it opens, and nothing is
/// granted or renewed by looking.
pub fn refresh(ui: &App, jobs: &[(crate::agents::AgentId, String)]) {
    let gate = gate_now(ui);
    let gate_changed = attention::set_gate(gate);
    if gate != attention::Gate::Open {
        // Nothing is read, drawn or kept while locked or private.
        if gate_changed {
            super::for_you::repaint_line(ui);
        }
        attention::publish(ui);
        return;
    }
    // Approvals first, alone: the store's lock is gone before the agents store is read.
    let cards = crate::approvals::cards();
    let pending: BTreeSet<String> = cards.iter().filter(|c| c.status == crate::approvals::Status::Pending).map(|c| c.id.clone()).collect();
    let mut changed = attention::feed_approvals(&cards);
    let agents = crate::agents::store().read(|s| read_agents(s, &pending, jobs));
    changed |= attention::feed(Source::Questions, Reading::Read(agents.questions));
    changed |= attention::feed(Source::Terminals, Reading::Read(agents.terminals));
    changed |= attention::feed(Source::Gateway, read_gateway());
    let (reading, links, unlinked) = read_recipes(crate::recipes::in_flight(), &agents.agents_with_a_decision);
    changed |= attention::feed_recipes(reading, links, unlinked);
    if changed {
        super::for_you::repaint_line(ui);
    }
    attention::publish(ui);
}
