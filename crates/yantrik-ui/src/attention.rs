//! One answer to "does anything need me?" (#1708).
//!
//! The shell owns one immutable, versioned [`AttentionSnapshot`] of outstanding human decisions. The
//! stores keep owning their requests and their resolution; this module only folds what each source
//! reports into typed, de-duplicated decisions and says honestly how much of the picture it has.
//! Identity is always a typed key: no model-written text, title or display name is ever one.
//!
//! This file is pure (no locks, no I/O) so every rule is testable. Feeding it from the live stores is
//! the caller's job; each source is read on its own and never while another source's lock is held.

use std::collections::BTreeSet;

/// What a decision is identified by. Two reports with one key are one decision.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DecisionKey {
    Approval(String),
    Question { agent: String, run: String, request: String },
    Job { agent: String, job: String },
    Gateway(String),
    Recipe { recipe: String, execution: String, step: String },
}

/// Where Review / Answer leads. Navigation only: reaching a destination approves nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Approval,
    Question,
    Terminal,
    Gateway,
    Recipe,
}

impl Destination {
    pub fn as_str(self) -> &'static str {
        match self {
            Destination::Approval => "approval",
            Destination::Question => "question",
            Destination::Terminal => "terminal",
            Destination::Gateway => "gateway",
            Destination::Recipe => "recipe",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecisionKind {
    MailApproval,
    CommandApproval,
    OtherApproval,
    Question,
    GatewayChoice,
    Recipe,
    TerminalPrompt,
}

impl DecisionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DecisionKind::MailApproval => "mail_approval",
            DecisionKind::CommandApproval => "command_approval",
            DecisionKind::OtherApproval => "other_approval",
            DecisionKind::Question => "question",
            DecisionKind::GatewayChoice => "gateway_choice",
            DecisionKind::Recipe => "recipe",
            DecisionKind::TerminalPrompt => "terminal_prompt",
        }
    }

    /// 1 is most urgent (the table in the issue, section 1.5).
    pub fn priority(self) -> u8 {
        match self {
            DecisionKind::MailApproval | DecisionKind::CommandApproval | DecisionKind::OtherApproval => 1,
            DecisionKind::Question | DecisionKind::GatewayChoice => 2,
            DecisionKind::Recipe | DecisionKind::TerminalPrompt => 3,
        }
    }
}

/// The sources the snapshot is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Approvals,
    Questions,
    Terminals,
    Gateway,
    Recipes,
    Notifications,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Approvals => "approvals",
            Source::Questions => "questions",
            Source::Terminals => "terminals",
            Source::Gateway => "gateway",
            Source::Recipes => "recipes",
            Source::Notifications => "notifications",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Checking,
    Complete,
    Partial,
    Private,
    Locked,
}

impl Coverage {
    pub fn as_str(self) -> &'static str {
        match self {
            Coverage::Checking => "checking",
            Coverage::Complete => "complete",
            Coverage::Partial => "partial",
            Coverage::Private => "private",
            Coverage::Locked => "locked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttentionItem {
    pub key: DecisionKey,
    pub kind: DecisionKind,
    /// The name the shell verified for the asker, if it did. Never a claimed or model-written name.
    pub verified_actor: Option<String>,
    pub destination: Destination,
    /// Where the source presents this decision (an approval's index in `cards()`). Not a clock: a
    /// time would change every second and bump the generation with nothing new to read.
    pub shown_at: Option<u64>,
    /// Unix seconds; `Instant` cannot be compared across snapshots in a test.
    pub deadline: Option<u64>,
}

/// How a source answered when it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Read successfully (an empty list is a real answer).
    Read(Vec<AttentionItem>),
    /// Explicitly failed, lost its worker or missed a heartbeat.
    Unavailable,
    /// Deliberately off or never configured; outside coverage.
    NotConfigured,
    /// Not read yet.
    Pending,
}

/// What the shell is doing around the read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Open,
    Private,
    Locked,
}

/// A recipe wait that is known to be an agent's own pending approval or question (the typed
/// `waiting_on`). It adds context to that decision and never a second one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeLink(pub DecisionKey);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttentionSnapshot {
    pub generation: u64,
    pub coverage: Coverage,
    pub items: Vec<AttentionItem>,
    pub unavailable: Vec<Source>,
}

impl AttentionSnapshot {
    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// Two snapshots that differ only in `generation` are the same to a reader: publish a new model
    /// only when this is false.
    pub fn same_content(&self, other: &AttentionSnapshot) -> bool {
        self.coverage == other.coverage && self.items == other.items && self.unavailable == other.unavailable
    }
}

fn order(a: &AttentionItem, b: &AttentionItem) -> std::cmp::Ordering {
    // Ascending priority, then earliest deadline (none last), the source's own order (none last). The sort is stable and never compares ids
    // ("appr-10" < "appr-9"), so equal items keep the order they were read in.
    let none_last = |x: Option<u64>| (x.is_none(), x.unwrap_or(0));
    a.kind.priority().cmp(&b.kind.priority())
        .then(none_last(a.deadline).cmp(&none_last(b.deadline)))
        .then(none_last(a.shown_at).cmp(&none_last(b.shown_at)))
}

/// Fold every source's reading into one snapshot.
///
/// * Items with one key are one decision (the first reported wins, in `Source` order, so an approval
///   outranks a mirror of itself).
/// * A recipe `link` that names a decision already present adds nothing; a recipe that waits but
///   cannot be linked stays its own item, and `unlinked_recipe_waits` marks the count incomplete.
/// * Locked and Private show nothing: no items, no unavailable list.
pub fn build(generation: u64, gate: Gate, readings: &[(Source, Reading)], links: &[RecipeLink], unlinked_recipe_waits: bool) -> AttentionSnapshot {
    match gate {
        Gate::Locked => return AttentionSnapshot { generation, coverage: Coverage::Locked, items: Vec::new(), unavailable: Vec::new() },
        Gate::Private => return AttentionSnapshot { generation, coverage: Coverage::Private, items: Vec::new(), unavailable: Vec::new() },
        Gate::Open => {}
    }
    let mut sorted: Vec<&(Source, Reading)> = readings.iter().collect();
    sorted.sort_by_key(|(s, _)| *s);
    let mut seen: BTreeSet<DecisionKey> = BTreeSet::new();
    let mut items = Vec::new();
    let mut unavailable = Vec::new();
    let mut pending = false;
    for (source, reading) in sorted {
        match reading {
            Reading::Read(list) => {
                for item in list {
                    if seen.insert(item.key.clone()) {
                        items.push(item.clone());
                    }
                }
            }
            Reading::Unavailable => unavailable.push(*source),
            Reading::NotConfigured => {}
            Reading::Pending => pending = true,
        }
    }
    // A link to a decision that is not in the list is context for something that resolved; it is not a decision.
    let _ = links;
    items.sort_by(order);
    if unlinked_recipe_waits && !unavailable.contains(&Source::Recipes) {
        unavailable.push(Source::Recipes);
    }
    let coverage = if !unavailable.is_empty() {
        Coverage::Partial
    } else if pending {
        Coverage::Checking
    } else {
        Coverage::Complete
    };
    AttentionSnapshot { generation, coverage, items, unavailable }
}

/// The Desk headline for the leading decision (section 1.5). `name` is the verified actor only.
pub fn headline(item: &AttentionItem) -> String {
    let named = item.verified_actor.as_deref().filter(|n| !n.trim().is_empty());
    match (item.kind, named) {
        (DecisionKind::MailApproval, _) => "An email needs your approval.".into(),
        (DecisionKind::CommandApproval, Some(n)) => format!("{n} needs permission to run a command."),
        (DecisionKind::CommandApproval, None) | (DecisionKind::OtherApproval, _) => "A request needs your approval.".into(),
        (DecisionKind::Question, Some(n)) => format!("{n} has a question for you."),
        (DecisionKind::Question, None) => "A question needs your answer.".into(),
        (DecisionKind::GatewayChoice, _) => "Choose how to continue this answer.".into(),
        (DecisionKind::Recipe, Some(n)) => format!("{n} needs your answer."),
        (DecisionKind::Recipe, None) => "A recipe needs your answer.".into(),
        (DecisionKind::TerminalPrompt, _) => "A command is waiting for your input.".into(),
    }
}

/// The button on the leading decision.
pub fn action(item: &AttentionItem) -> &'static str {
    match item.kind {
        DecisionKind::MailApproval => "Review email",
        DecisionKind::CommandApproval | DecisionKind::OtherApproval => "Review request",
        DecisionKind::Question => "Answer",
        DecisionKind::GatewayChoice => "Review choices",
        DecisionKind::Recipe => "Review recipe",
        DecisionKind::TerminalPrompt => "Open terminal",
    }
}

/// What the Desk says when there is no decision to lead with, or `None` when a decision leads (or the
/// caller should fall through to the secondary notice, which only a complete, empty snapshot allows).
pub fn unknown_line(s: &AttentionSnapshot) -> Option<&'static str> {
    match (s.coverage, s.items.is_empty()) {
        (Coverage::Locked, _) => None,
        (Coverage::Private, _) => Some("Private mode is on."),
        (Coverage::Checking, true) => Some("Checking for requests…"),
        (Coverage::Partial, true) if s.unavailable == [Source::Notifications] => Some("Notifications are unavailable."),
        (Coverage::Partial, true) => Some("Some requests could not be checked."),
        (Coverage::Complete, true) => Some("No decisions are waiting."),
        _ => None,
    }
}

/// "1 more decision" / "{n} more decisions"; `None` when nothing is left over.
pub fn more_line(s: &AttentionSnapshot) -> Option<String> {
    match s.items.len() {
        0 | 1 => None,
        2 => Some("1 more decision".into()),
        n => Some(format!("{} more decisions", n - 1)),
    }
}

/// The note added under a known decision when coverage is incomplete.
pub fn incomplete_note(s: &AttentionSnapshot) -> Option<&'static str> {
    (s.coverage == Coverage::Partial && !s.items.is_empty()).then_some("Other requests could not be checked.")
}

/// The bar chip text, or `None` to hide it. Shown for decisions only; unknown without a positive says so.
pub fn chip(s: &AttentionSnapshot) -> Option<String> {
    let n = s.items.len();
    match (s.coverage, n) {
        (Coverage::Locked | Coverage::Private, _) => None,
        (Coverage::Partial, 0) | (Coverage::Checking, 0) => Some("Requests unavailable".into()),
        (Coverage::Partial, 1) => Some("At least 1 decision".into()),
        (Coverage::Partial, n) => Some(format!("At least {n} decisions")),
        (_, 0) => None,
        (_, 1) => Some("1 decision".into()),
        (_, n) => Some(format!("{n} decisions")),
    }
}

/// The `attention` object of `describe shell`: counts and kinds only, never a name or a summary.
pub fn describe(s: &AttentionSnapshot) -> serde_json::Value {
    let lead = s.items.first();
    serde_json::json!({
        "generation": s.generation,
        "coverage": s.coverage.as_str(),
        "count": s.items.len(),
        "kind": lead.map(|i| i.kind.as_str()),
        "destination": lead.map(|i| i.destination.as_str()),
        "unavailable": s.unavailable.iter().map(|u| u.as_str()).collect::<Vec<_>>(),
    })
}

/// `describe shell`'s `attention` object for the snapshot as last published; before the first feed it
/// says `checking`, never an empty complete picture.
pub fn describe_now() -> serde_json::Value {
    match current() {
        Some(s) => describe(&s),
        None => serde_json::json!({"generation": 0, "coverage": "checking", "count": 0, "kind": null, "destination": null, "unavailable": []}),
    }
}

// ── The live snapshot (step 1: fed from the approval store) ─────────────────────────────────────

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// What each source last reported, and the snapshot folded from them. Every source is read on its own
/// and fed here; this lock is held only to fold, never while a source's own lock is held.
struct Live {
    readings: std::collections::BTreeMap<Source, Reading>,
    links: Vec<RecipeLink>,
    unlinked_recipe_waits: bool,
    gate: Gate,
    snapshot: Option<AttentionSnapshot>,
}

fn fresh_readings() -> std::collections::BTreeMap<Source, Reading> {
    use Source::*;
    // Every source starts unread. Notifications are read from the mirror's first applied poll and
    // from the poll's health after (`wire::notifications::apply_tick`), never from the service being up.
    [Approvals, Questions, Terminals, Gateway, Recipes, Notifications].into_iter().map(|s| (s, Reading::Pending)).collect()
}

static CURRENT: Mutex<Option<Live>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut cur = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let live = cur.get_or_insert_with(|| Live { readings: fresh_readings(), links: Vec::new(), unlinked_recipe_waits: false, gate: Gate::Open, snapshot: None });
    f(live)
}

/// Fold again. Returns whether anything a reader would see changed (and then bumps the generation).
fn refold(live: &mut Live) -> bool {
    let readings: Vec<(Source, Reading)> = live.readings.iter().map(|(s, r)| (*s, r.clone())).collect();
    let fresh = build(0, live.gate, &readings, &live.links, live.unlinked_recipe_waits);
    if live.snapshot.as_ref().is_some_and(|c| c.same_content(&fresh)) {
        return false;
    }
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    live.snapshot = Some(AttentionSnapshot { generation, ..fresh });
    true
}

/// One source's reading. Returns whether the snapshot changed.
pub fn feed(source: Source, reading: Reading) -> bool {
    with_live(|l| {
        if l.readings.get(&source) == Some(&reading) && l.snapshot.is_some() {
            return false;
        }
        l.readings.insert(source, reading);
        refold(l)
    })
}

/// The recipes' reading together with what linked to an agent's own decision and whether a wait could
/// not be linked.
pub fn feed_recipes(reading: Reading, links: Vec<RecipeLink>, unlinked: bool) -> bool {
    with_live(|l| {
        l.readings.insert(Source::Recipes, reading);
        l.links = links;
        l.unlinked_recipe_waits = unlinked;
        refold(l)
    })
}

/// Locked or Private show nothing; on the way back to Open every source is read again before an
/// empty state may be shown, so a reading taken under the gate is never reused.
pub fn set_gate(gate: Gate) -> bool {
    with_live(|l| {
        if l.gate == gate {
            return false;
        }
        if gate == Gate::Open {
            l.readings = fresh_readings();
            l.links.clear();
            l.unlinked_recipe_waits = false;
        }
        l.gate = gate;
        refold(l)
    })
}

/// The line id the desk uses for a decision, so its buttons know they are not a notification's.
pub const LINE_ID: &str = "attention";

fn approval_kind(app: &str, action: &str, named: bool, open_ended: bool) -> DecisionKind {
    match (app, action) {
        ("shell", "send_mail") => DecisionKind::MailApproval,
        ("shell", "agent_run") if named => DecisionKind::CommandApproval,
        // Terminal and keystroke actions run whatever they are given: a command, for a verified agent.
        _ if named && open_ended => DecisionKind::CommandApproval,
        _ => DecisionKind::OtherApproval,
    }
}

/// The decision an approval card is: mail, a command run for a verified agent, or any other request.
pub fn approval_item(card: &crate::approvals::Card, index: usize) -> AttentionItem {
    // Only the agent the shell verified (the token, believed only for a descendant of its harness) is
    // named; the requester string is the caller's own word and never is.
    let named = if card.verified.agent.is_empty() {
        None
    } else {
        let mind = card.verified.agent.split_once(':').map_or(card.verified.agent.as_str(), |(m, _)| m);
        let name = crate::notification_groups::mind_name(&crate::answering::mind_name(mind));
        (!name.trim().is_empty()).then_some(name)
    };
    AttentionItem {
        key: DecisionKey::Approval(card.id.clone()),
        kind: approval_kind(&card.app, &card.action, named.is_some(), card.open_ended),
        verified_actor: named,
        destination: Destination::Approval,
        shown_at: Some(index as u64),
        deadline: None,
    }
}

/// Fold what the approval store holds into the snapshot. Only `Pending` cards count. Returns whether
/// anything a reader would see changed.
pub fn feed_approvals(cards: &[crate::approvals::Card]) -> bool {
    // In the order the store presents them, which is the order the host shows the first one.
    let items: Vec<AttentionItem> = cards.iter().enumerate().filter(|(_, c)| c.status == crate::approvals::Status::Pending).map(|(i, c)| approval_item(c, i)).collect();
    feed(Source::Approvals, Reading::Read(items))
}

/// Hand the snapshot to the `AttentionState` global, touching a property only when it changed: every
/// surface that counts decisions reads these, so they all show one generation.
pub fn publish(ui: &crate::App) {
    use slint::ComponentHandle;
    let g = ui.global::<crate::AttentionState>();
    let cur = current();
    let (generation, count, chip, known) = match &cur {
        Some(s) => (s.generation as i32, s.count() as i32, chip(s).unwrap_or_default(), s.count() > 0 || s.coverage == Coverage::Complete),
        None => (0, 0, String::new(), true),
    };
    if g.get_generation() != generation { g.set_generation(generation); }
    if g.get_count() != count { g.set_count(count); }
    if g.get_chip() != chip.as_str() { g.set_chip(chip.into()); }
    if g.get_known() != known { g.set_known(known); }
}

/// The snapshot as last published, or `None` before the first feed.
pub fn current() -> Option<AttentionSnapshot> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|l| l.snapshot.clone())
}

/// The words before any source has been read: never an all-clear.
pub const CHECKING: &str = "Checking for requests…";

/// What the desk's line says about the snapshot, ahead of any notification: a leading decision, or
/// "Checking for requests…" with no snapshot yet. `None` means no decision is pending, so the
/// notification picker may speak.
pub fn desk_line(s: Option<&AttentionSnapshot>) -> Option<crate::one_line::Line> {
    use crate::one_line::Line;
    let Some(s) = s else {
        return Some(Line { first: CHECKING.into(), ..Line::default() });
    };
    let Some(lead) = s.items.first() else {
        // Nothing to lead with: a doubt is said, a locked screen says nothing, and only a complete,
        // empty picture lets the notification picker speak (and, with none, "No decisions are waiting.").
        return match s.coverage {
            Coverage::Locked => Some(Line::default()),
            Coverage::Complete => None,
            _ => unknown_line(s).map(|t| Line { first: t.into(), ..Line::default() }),
        };
    };
    Some(Line {
        id: LINE_ID.into(),
        first: headline(lead),
        second: incomplete_note(s).unwrap_or_default().into(),
        did: more_line(s).unwrap_or_default(),
        show_label: action(lead).into(),
        show: LINE_ID.into(),
        decision: true,
        ..Line::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: DecisionKey, kind: DecisionKind, dest: Destination, since: Option<u64>) -> AttentionItem {
        AttentionItem { key, kind, verified_actor: None, destination: dest, shown_at: since, deadline: None }
    }
    fn approval(id: &str, since: u64) -> AttentionItem {
        item(DecisionKey::Approval(id.into()), DecisionKind::CommandApproval, Destination::Approval, Some(since))
    }
    fn question(run: &str, req: &str) -> AttentionItem {
        item(DecisionKey::Question { agent: "pi".into(), run: run.into(), request: req.into() }, DecisionKind::Question, Destination::Question, Some(5))
    }
    fn all_read(mut v: Vec<(Source, Vec<AttentionItem>)>) -> Vec<(Source, Reading)> {
        for s in [Source::Approvals, Source::Questions, Source::Terminals, Source::Gateway, Source::Recipes, Source::Notifications] {
            if !v.iter().any(|(x, _)| *x == s) {
                v.push((s, Vec::new()));
            }
        }
        v.into_iter().map(|(s, l)| (s, Reading::Read(l))).collect()
    }

    #[test]
    fn two_approvals_for_one_agent_are_two_decisions() {
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1), approval("b", 2)])]);
        let s = build(1, Gate::Open, &r, &[], false);
        assert_eq!((s.count(), s.coverage), (2, Coverage::Complete));
        assert_eq!(chip(&s).as_deref(), Some("2 decisions"));
        assert_eq!(more_line(&s).as_deref(), Some("1 more decision"));
    }

    #[test]
    fn an_approval_seen_by_two_sources_is_one_decision() {
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1)]), (Source::Questions, vec![approval("a", 1)])]);
        assert_eq!(build(1, Gate::Open, &r, &[], false).count(), 1);
    }

    #[test]
    fn two_questions_from_one_agent_are_two_decisions() {
        let r = all_read(vec![(Source::Questions, vec![question("r1", "q1"), question("r1", "q2")])]);
        assert_eq!(build(1, Gate::Open, &r, &[], false).count(), 2);
    }

    #[test]
    fn a_recipe_link_to_a_present_decision_adds_none() {
        let linked = DecisionKey::Approval("a".into());
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1)])]);
        assert_eq!(build(1, Gate::Open, &r, &[RecipeLink(linked)], false).count(), 1);
    }

    #[test]
    fn an_unlinkable_recipe_wait_makes_the_count_incomplete() {
        let r = all_read(vec![]);
        let s = build(1, Gate::Open, &r, &[], true);
        assert_eq!(s.coverage, Coverage::Partial);
        assert_eq!(unknown_line(&s), Some("Some requests could not be checked."));
    }

    #[test]
    fn approvals_lead_questions_and_earlier_shown_leads() {
        let r = all_read(vec![(Source::Questions, vec![question("r", "q")]), (Source::Approvals, vec![approval("new", 9), approval("old", 2)])]);
        let s = build(1, Gate::Open, &r, &[], false);
        assert_eq!(s.items[0].key, DecisionKey::Approval("old".into()));
        assert_eq!(s.items[2].kind, DecisionKind::Question);
    }

    #[test]
    fn an_earlier_deadline_leads_within_a_priority() {
        let mut a = approval("a", 1);
        let mut b = approval("b", 9);
        a.deadline = None;
        b.deadline = Some(100);
        let s = build(1, Gate::Open, &all_read(vec![(Source::Approvals, vec![a, b])]), &[], false);
        assert_eq!(s.items[0].key, DecisionKey::Approval("b".into()));
    }

    #[test]
    fn empty_is_all_clear_only_when_every_source_was_read() {
        let s = build(1, Gate::Open, &all_read(vec![]), &[], false);
        assert_eq!(unknown_line(&s), Some("No decisions are waiting."));
        let mut r = all_read(vec![]);
        r[0].1 = Reading::Unavailable;
        let s = build(2, Gate::Open, &r, &[], false);
        assert_eq!(s.coverage, Coverage::Partial);
        assert_eq!(unknown_line(&s), Some("Some requests could not be checked."));
        assert_eq!(chip(&s).as_deref(), Some("Requests unavailable"));
        let mut r = all_read(vec![]);
        r[1].1 = Reading::Pending;
        let s = build(3, Gate::Open, &r, &[], false);
        assert_eq!(unknown_line(&s), Some("Checking for requests…"));
    }

    #[test]
    fn only_notifications_down_says_so() {
        let mut r = all_read(vec![]);
        r.iter_mut().find(|(s, _)| *s == Source::Notifications).unwrap().1 = Reading::Unavailable;
        let s = build(1, Gate::Open, &r, &[], false);
        assert_eq!(unknown_line(&s), Some("Notifications are unavailable."));
    }

    #[test]
    fn a_known_decision_with_a_dead_source_still_leads_and_counts_at_least() {
        let mut r = all_read(vec![(Source::Approvals, vec![approval("a", 1)])]);
        r.iter_mut().find(|(s, _)| *s == Source::Gateway).unwrap().1 = Reading::Unavailable;
        let s = build(1, Gate::Open, &r, &[], false);
        assert_eq!(unknown_line(&s), None);
        assert_eq!(chip(&s).as_deref(), Some("At least 1 decision"));
        assert_eq!(incomplete_note(&s), Some("Other requests could not be checked."));
    }

    #[test]
    fn a_source_not_configured_is_outside_coverage() {
        let mut r = all_read(vec![]);
        r.iter_mut().find(|(s, _)| *s == Source::Terminals).unwrap().1 = Reading::NotConfigured;
        assert_eq!(build(1, Gate::Open, &r, &[], false).coverage, Coverage::Complete);
    }

    #[test]
    fn private_and_locked_show_nothing() {
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1)])]);
        for (gate, cov) in [(Gate::Private, Coverage::Private), (Gate::Locked, Coverage::Locked)] {
            let s = build(1, gate, &r, &[], false);
            assert_eq!((s.coverage, s.count(), s.unavailable.len()), (cov, 0, 0));
            assert_eq!(chip(&s), None);
        }
        assert_eq!(unknown_line(&build(1, Gate::Private, &r, &[], false)), Some("Private mode is on."));
        assert_eq!(unknown_line(&build(1, Gate::Locked, &r, &[], false)), None);
    }

    #[test]
    fn the_copy_is_the_table() {
        let mut c = approval("a", 1);
        assert_eq!(headline(&c), "A request needs your approval.");
        c.verified_actor = Some("Pi".into());
        assert_eq!(headline(&c), "Pi needs permission to run a command.");
        assert_eq!(action(&c), "Review request");
        let mut q = question("r", "q");
        assert_eq!(headline(&q), "A question needs your answer.");
        q.verified_actor = Some("Pi".into());
        assert_eq!(headline(&q), "Pi has a question for you.");
        let m = item(DecisionKey::Approval("m".into()), DecisionKind::MailApproval, Destination::Approval, None);
        assert_eq!((headline(&m).as_str(), action(&m)), ("An email needs your approval.", "Review email"));
    }

    #[test]
    fn the_desk_says_what_is_pending_and_never_an_all_clear_without_a_snapshot() {
        let none = desk_line(None).unwrap();
        assert_eq!((none.first.as_str(), none.show.as_str()), ("Checking for requests…", ""));
        let pending = |n: usize| {
            let items: Vec<AttentionItem> = (0..n).map(|i| approval(&format!("a{i}"), i as u64)).collect();
            build(1, Gate::Open, &all_read(vec![(Source::Approvals, items)]), &[], false)
        };
        assert!(desk_line(Some(&pending(0))).is_none(), "nothing pending and every source read: the notification line may speak");
        let mut doubt = all_read(vec![]);
        doubt[0].1 = Reading::Unavailable;
        let doubted = desk_line(Some(&build(1, Gate::Open, &doubt, &[], false))).unwrap();
        assert_eq!(doubted.first, "Some requests could not be checked.", "a source that could not be read is never an all-clear");
        let private = desk_line(Some(&build(1, Gate::Private, &doubt, &[], false))).unwrap();
        assert_eq!(private.first, "Private mode is on.");
        let locked = desk_line(Some(&build(1, Gate::Locked, &doubt, &[], false))).unwrap();
        assert!(locked.first.is_empty() && locked.show.is_empty(), "locked: no text and no target");
        let one = desk_line(Some(&pending(1))).unwrap();
        assert_eq!((one.first.as_str(), one.show_label.as_str(), one.did.as_str()), ("A request needs your approval.", "Review request", ""));
        let two = desk_line(Some(&pending(2))).unwrap();
        assert_eq!((two.first.as_str(), two.did.as_str()), ("A request needs your approval.", "1 more decision"));
    }

    #[test]
    fn mail_and_verified_commands_are_told_apart() {
        assert_eq!(approval_kind("shell", "send_mail", false, false), DecisionKind::MailApproval);
        assert_eq!(approval_kind("shell", "agent_run", true, false), DecisionKind::CommandApproval);
        // A command request with no verified agent is the generic line, never a guessed name.
        assert_eq!(approval_kind("shell", "agent_run", false, true), DecisionKind::OtherApproval);
        assert_eq!(approval_kind("calendar", "delete_event", true, false), DecisionKind::OtherApproval);
    }

    #[test]
    fn an_open_ended_action_for_a_verified_agent_is_a_command() {
        for (app, action) in [("terminal", "run"), ("keyboard", "type_keys")] {
            assert_eq!(approval_kind(app, action, true, true), DecisionKind::CommandApproval);
            assert_eq!(approval_kind(app, action, false, true), DecisionKind::OtherApproval, "never a guessed name");
            assert_eq!(approval_kind(app, action, true, false), DecisionKind::OtherApproval);
        }
    }

    #[test]
    fn the_line_names_the_card_the_host_shows_first() {
        // Equal age, ids that sort the other way as text: the store's order decides, not the id.
        let r = all_read(vec![(Source::Approvals, vec![approval("appr-9", 0), approval("appr-10", 1)])]);
        let s = build(1, Gate::Open, &r, &[], false);
        assert_eq!(s.items[0].key, DecisionKey::Approval("appr-9".into()));
        let r = all_read(vec![(Source::Approvals, vec![approval("appr-10", 0), approval("appr-9", 1)])]);
        assert_eq!(build(1, Gate::Open, &r, &[], false).items[0].key, DecisionKey::Approval("appr-10".into()));
    }

    #[test]
    fn same_content_ignores_the_generation() {
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1)])]);
        let (a, b) = (build(1, Gate::Open, &r, &[], false), build(2, Gate::Open, &r, &[], false));
        assert!(a.same_content(&b));
    }

    /// The only test that touches the live snapshot (a process-wide static).
    #[test]
    fn a_reading_taken_behind_a_gate_is_never_reused() {
        set_gate(Gate::Open);
        feed(Source::Approvals, Reading::Read(vec![approval("a", 0)]));
        assert_eq!(current().unwrap().count(), 1);
        assert!(set_gate(Gate::Locked));
        let locked = current().unwrap();
        assert_eq!((locked.count(), locked.coverage), (0, Coverage::Locked), "no decision shown while locked");
        assert!(set_gate(Gate::Open));
        let back = current().unwrap();
        assert_eq!((back.count(), back.coverage), (0, Coverage::Checking), "every source is read again before an empty state may be shown");
        assert_eq!(unknown_line(&back), Some("Checking for requests…"));
    }

    #[test]
    fn describe_carries_counts_and_kinds_only() {
        let r = all_read(vec![(Source::Approvals, vec![approval("a", 1)])]);
        let v = describe(&build(42, Gate::Open, &r, &[], false));
        assert_eq!(v, serde_json::json!({"generation": 42, "coverage": "complete", "count": 1, "kind": "command_approval", "destination": "approval", "unavailable": []}));
    }
}
