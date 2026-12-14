//! Panes: going to more or fewer, moving between them, resizing them, and typing into several.
//!
//! The model is `panes.rs`; a pane is a shell in `Model::tabs` with a `group`. Everything that
//! starts or ends a shell goes through the code the tabs already use (`tabs::spawn`,
//! `tabs::remove`, `life::check`), so the 32-session limit, the question on closing something
//! that is running, and the end of the shells on a close or a logout are the same rules for a
//! pane as for a tab. A Mind may open a pane beside the person's (an outside shell of its own,
//! `outside.rs`) and move to its own panes; it never closes one, never types into the person's
//! and never turns "Type in all panes" on, and a pane of a Mind's is never one of its targets.

use yantrik_app::effects::Effects;

use super::{frame, life, refuse, say, tabs};
use crate::answers;
use crate::command::{Command, Spawned, Split, Why};
use crate::layout::{self, Sizes, Way, MAX_PANES};
use crate::model::{Model, MAX_TABS, PART_FOCUS, PART_PANES};
use crate::owner::Owner;
use crate::panes::{self, Group};
use crate::saved::Saved;
use crate::Terminal;

type Fx = Effects<Terminal>;

pub const AT_MOST: &str = "A tab holds at most 6 panes.";
pub const SESSIONS_FULL: &str =
    "Terminal is at its limit of 32 sessions, tabs and panes together. Close a pane or a tab before opening another.";
pub const MIND_CLOSES_NONE: &str = "A Mind opens panes beside the person's but does not close them. Nothing was closed.";
pub const NOT_YOUR_PANE: &str = "That pane is not one you opened: the person's panes, and another Mind's, are theirs to move between. \
    Nothing changed. `split_pane` opens one of your own.";
pub const STILL_STARTING: &str = "Terminal is still starting panes for this tab. Try again in a moment.";
const NO_TAB: &str = "No tab is open in this Terminal; `new_tab` starts one.";
const ALL_NEEDS_TWO: &str = "Type in all panes needs two or more panes with a running shell.";
const ONE_PANE: &str = "This tab has one pane; pick a layout with more first.";

/// The refusal for starting `more` sessions, or `None` when there is room.
fn full(m: &Model, more: usize) -> Option<&'static str> {
    (m.tabs.len() + m.spawning + m.reserved() + more > MAX_TABS).then_some(SESSIONS_FULL)
}

/// Start one more pane for the window tab `gid`, in the folder its focused pane is in.
fn start_pane(m: &mut Model, fx: &mut Fx, gid: u64, at: Option<usize>, focus: bool, owner: Option<Owner>) {
    let Some(from) = m.group(gid).and_then(|g| m.tab_by_id(g.focus)).map(|t| t.session.clone()) else {
        return;
    };
    if let Some(g) = m.group_mut(gid) {
        g.pending += 1;
    }
    m.spawning += 1;
    // A pane in a Mind's window is that Mind's, in the outside view, whoever asked.
    let owner = owner.or_else(|| m.window.owner());
    let (rows, cols, notify) = (m.rows, m.cols, m.hub.notifier());
    fx.spawn_or(Command::PaneLost(gid), move |_| {
        Command::Spawned(Box::new(Spawned {
            why: Why::Pane { group: gid, at, focus },
            owner,
            result: tabs::spawn(None, Some(from), rows, cols, notify, owner.is_some()),
        }))
    });
}

/// `set_layout`, the layout picker and its buttons: this many panes in a tab.
pub fn set_layout(m: &mut Model, fx: &mut Fx, tab: Option<usize>, want: usize, owner: Option<Owner>) {
    if m.planned < m.plan.len() {
        return refuse(m, fx, STILL_STARTING);
    }
    if !(1..=MAX_PANES).contains(&want) {
        return refuse(m, fx, "`panes` is how many panes the tab has, from 1 to 6.");
    }
    let Some(gi) = tab.or_else(|| m.active_group_index()) else {
        return refuse(m, fx, NO_TAB);
    };
    let Some(g) = m.groups.get(gi) else {
        return refuse(m, fx, format!("There is no tab {gi}: the tabs are numbered from 0 to {}.", m.groups.len().saturating_sub(1)));
    };
    let (gid, have, mine) = (g.id, g.panes.len() + g.pending, g.panes.len());
    if want == have {
        return answers::settle(m, fx, body(m, gid));
    }
    if want > have {
        if let Some(sentence) = full(m, want - have) {
            return refuse(m, fx, sentence);
        }
        for _ in have..want {
            start_pane(m, fx, gid, None, false, owner);
        }
        return;
    }
    if owner.is_some() {
        return refuse(m, fx, MIND_CLOSES_NONE);
    }
    if mine != have {
        return refuse(m, fx, STILL_STARTING);
    }
    life::close_panes(m, fx, gid, want);
}

/// `split_pane` and the split keys: one more pane, placed after the focused one.
pub fn split(m: &mut Model, fx: &mut Fx, how: Split, owner: Option<Owner>) {
    // A saved layout is still being made: its tab is not finished, and a pane added now would
    // take a place the plan owes.
    if m.planned < m.plan.len() {
        return refuse(m, fx, STILL_STARTING);
    }
    let Some(g) = m.active_group() else {
        return refuse(m, fx, NO_TAB);
    };
    let have = g.panes.len() + g.pending;
    if have >= MAX_PANES {
        return refuse(m, fx, AT_MOST);
    }
    if let Some(sentence) = full(m, 1) {
        return refuse(m, fx, sentence);
    }
    let at = match how {
        Split::Right => g.focus_index() + 1,
        // After the row or column the focused pane is in.
        Split::Down => {
            let (mut start, at) = (0, g.focus_index());
            let mut end = g.panes.len();
            for &n in layout::shape(g.panes.len()).1 {
                if at < start + n {
                    end = start + n;
                    break;
                }
                start += n;
            }
            end
        }
    };
    let gid = g.id;
    // A Mind's pane never takes the keyboard: only the person's key or press does that.
    start_pane(m, fx, gid, Some(at.min(m.group(gid).map_or(0, |g| g.panes.len()))), owner.is_none(), owner);
}

/// The keyboard goes to this shell, and what belonged to the last pane (Find's matches, the
/// assistant's answer) is dropped.
pub fn focus_tab(m: &mut Model, fx: &mut Fx, id: u64) {
    let Some(index) = m.index_of(id) else {
        return;
    };
    let gid = m.tabs[index].group;
    let was = m.active;
    m.active = index;
    if let Some(g) = m.group_mut(gid) {
        g.focus = id;
    }
    if was != index {
        tabs::reset_view(m, fx);
        changed(m, fx);
    }
    m.focus += 1;
    fx.changed(PART_FOCUS);
}

/// `Alt` and an arrow: the pane next to this one in that direction.
pub fn move_focus(m: &mut Model, fx: &mut Fx, way: Way) {
    let Some(g) = m.active_group().filter(|g| g.panes.len() > 1) else {
        return;
    };
    let r = layout::rects(g.panes.len(), &g.sizes);
    let to = layout::neighbour(&r, g.focus_index(), way);
    if let Some(&id) = g.panes.get(to) {
        focus_tab(m, fx, id);
    }
}

/// A click, or `focus_pane`: the pane at this place in the active tab. A person's moves the
/// keyboard. A Mind's only says where the Mind works (`Model::mind_focus`): its `run` and
/// `send_input` go there, and the person's keyboard, and what they type, stay where they are.
pub fn focus_at(m: &mut Model, fx: &mut Fx, index: usize, owner: Option<Owner>) {
    let Some(g) = m.active_group() else {
        return refuse(m, fx, NO_TAB);
    };
    let Some(&id) = g.panes.get(index) else {
        let last = g.panes.len() - 1;
        return refuse(m, fx, format!("This tab has panes 0 to {last}; there is no pane {index}."));
    };
    let gid = g.id;
    if let Some(owner) = owner {
        if !m.tab_by_id(id).is_some_and(|t| t.outside && t.owner == Some(owner)) {
            return refuse(m, fx, NOT_YOUR_PANE);
        }
        m.mind_focus.insert(owner, id);
        return answers::settle(m, fx, body(m, gid));
    }
    focus_tab(m, fx, id);
    answers::settle(m, fx, body(m, gid));
}

/// The shell a Mind's `run` or `send_input` goes to, as an index into the tabs: the pane or tab it
/// last opened or moved to (wherever the person's keyboard is), else the tab in front if the Mind
/// opened it. `None` when neither is the Mind's own.
pub fn mind_target(m: &Model, owner: Owner) -> Option<usize> {
    let ours = |t: &crate::model::Tab| t.outside && t.owner == Some(owner);
    let pane = m.mind_focus.get(&owner).and_then(|id| m.index_of(*id)).filter(|&i| ours(&m.tabs[i]));
    pane.or_else(|| m.tab().filter(|t| ours(t)).map(|_| m.active))
}

pub fn scroll_at(m: &mut Model, fx: &mut Fx, index: usize, lines: i32) {
    if let Some(tab) = m.active_group().and_then(|g| g.panes.get(index)).and_then(|id| m.tab_by_id(*id)) {
        tab.session.scroll(lines);
        m.shown.clear();
        frame::catch_up(m, fx);
    }
}

pub fn zoom(m: &mut Model, fx: &mut Fx) {
    let Some(gid) = m.active_group().map(|g| g.id) else {
        return;
    };
    if m.group(gid).is_some_and(|g| g.panes.len() < 2 && !g.zoomed) {
        return say(m, fx, ONE_PANE.into());
    }
    if let Some(g) = m.group_mut(gid) {
        g.zoomed = !g.zoomed;
    }
    changed(m, fx);
}

pub fn equalize(m: &mut Model, fx: &mut Fx) {
    if let Some(g) = m.tab().map(|t| t.group).and_then(|id| m.group_mut(id)) {
        g.sizes = Sizes::equal(g.panes.len());
    }
    changed(m, fx);
    keep(m, fx);
}

/// "Type in all panes". Only ever the person's: a Mind's wrapped command never reaches here.
pub fn broadcast(m: &mut Model, fx: &mut Fx) {
    let Some(g) = m.active_group() else {
        return;
    };
    let (gid, on, targets) = (g.id, g.broadcast, m.broadcasting_to(g));
    if !on && targets < 2 {
        return say(m, fx, ALL_NEEDS_TWO.into());
    }
    if let Some(g) = m.group_mut(gid) {
        g.broadcast = !on;
    }
    changed(m, fx);
}

/// A divider was dropped.
pub fn divider(m: &mut Model, fx: &mut Fx, index: i32, delta: f32) {
    let Some(g) = m.tab().map(|t| t.group).and_then(|id| m.group(id)).filter(|g| !g.zoomed) else {
        return;
    };
    let (gid, n) = (g.id, g.panes.len());
    let Some(d) = usize::try_from(index).ok().and_then(|i| layout::dividers(n, &g.sizes).get(i).copied()) else {
        return;
    };
    let mut sizes = g.sizes.clone();
    if layout::drag(n, &mut sizes, d.handle, delta) {
        if let Some(g) = m.group_mut(gid) {
            g.sizes = sizes;
        }
        changed(m, fx);
        keep(m, fx);
    }
}

/// The window's panes moved: what depends on them is made true again and drawn.
pub fn changed(m: &mut Model, fx: &mut Fx) {
    for g in &mut m.groups {
        if g.panes.len() < 2 {
            g.zoomed = false;
        }
    }
    let lost: Vec<u64> = m.groups.iter().filter(|g| g.broadcast && m.broadcasting_to(g) < 2).map(|g| g.id).collect();
    for id in lost {
        if let Some(g) = m.group_mut(id) {
            g.broadcast = false;
        }
    }
    panes::fit(m);
    m.shown.clear();
    fx.changed(PART_PANES);
    frame::catch_up(m, fx);
    keep(m, fx);
}

/// Where a shell that has just started goes: the window tab it was started for, or a tab of its
/// own. `None` when its tab has gone, so the shell is not wanted. Returns the group, and whether
/// the shell takes the keyboard.
pub fn admit(m: &mut Model, why: &Why, id: u64, owner: Option<Owner>) -> Option<(u64, bool)> {
    match why {
        Why::Pane { group, at, focus } => {
            let g = m.group_mut(*group)?;
            g.pending = g.pending.saturating_sub(1);
            if g.panes.len() >= MAX_PANES {
                return None;
            }
            let at = at.unwrap_or(g.panes.len()).min(g.panes.len());
            g.panes.insert(at, id);
            g.sizes = Sizes::equal(g.panes.len());
            if *focus {
                g.focus = id;
            }
            Some((*group, *focus))
        }
        // The tab the saved layout is making: never another one, and never past six panes.
        Why::Restore { group: Some(group), .. } => {
            let g = m.group_mut(*group).filter(|g| g.panes.len() < MAX_PANES)?;
            g.panes.push(id);
            g.sizes = Sizes::equal(g.panes.len());
            Some((*group, false))
        }
        _ => {
            m.next_group += 1;
            let gid = m.next_group;
            m.groups.push(Group::new(gid, id));
            // A Mind's tab never takes the keyboard from the person (unless there is no tab).
            Some((gid, owner.is_none() || m.tabs.is_empty()))
        }
    }
}

/// A pane that was being started will never land.
pub fn pane_lost(m: &mut Model, gid: u64) {
    if let Some(g) = m.group_mut(gid) {
        g.pending = g.pending.saturating_sub(1);
    }
}

/// A shell has gone: it leaves its tab, and the tab with it if it was the last one. Returns
/// whether the window tab is gone.
pub fn forget(m: &mut Model, id: u64, gid: u64) -> bool {
    let Some(gi) = m.groups.iter().position(|g| g.id == gid) else {
        return true;
    };
    let at = m.groups[gi].panes.iter().position(|p| *p == id);
    m.groups[gi].panes.retain(|p| *p != id);
    if m.groups[gi].panes.is_empty() {
        m.groups.remove(gi);
        return true;
    }
    let mine = |p: &u64| m.tab_by_id(*p).is_some_and(|t| t.owner.is_none());
    let g = &m.groups[gi];
    // The keyboard goes to the nearest pane of the person's, the one before first: a pane that
    // closes never hands what is typed (and typing to all) to a Mind's pane. Only when none of
    // the person's is left does it fall to a Mind's, and then typing to all is over.
    let focus = (g.focus == id).then(|| {
        let at = at.unwrap_or(0);
        let order = (0..g.panes.len()).map(|d| (at.saturating_sub(1 + d), at + d)).flat_map(|(a, b)| [a, b]);
        let near = order.filter_map(|i| g.panes.get(i).copied());
        let near: Vec<u64> = near.collect();
        near.iter().copied().find(&mine).unwrap_or(near[0])
    });
    let any_mine = g.panes.iter().any(mine);
    let g = &mut m.groups[gi];
    g.sizes = Sizes::equal(g.panes.len());
    if let Some(f) = focus {
        g.focus = f;
    }
    if !any_mine {
        g.broadcast = false;
    }
    false
}

/// What the saved layout asks for next, once a shell of it has landed or failed: the next shell,
/// or, when the plan is done, the sizes, the focus and the tab that was in front. `group` is the
/// window tab this saved tab has made so far, if any. Every way a shell can fail comes here, so
/// the plan always finishes.
pub fn restore_next(m: &mut Model, fx: &mut Fx, tab: usize, pane: usize, group: Option<u64>) {
    let last = m.kept.tabs.get(tab).map_or(0, |t| t.folders.len());
    if let (Some(t), Some(gid), true) = (m.kept.tabs.get(tab).cloned(), group, pane + 1 == last) {
        let mine: Vec<u64> = m.groups.iter().find(|g| g.id == gid).map_or_else(Vec::new, |g| {
            g.panes.iter().copied().filter(|p| m.tab_by_id(*p).is_some_and(|t| t.owner.is_none())).collect()
        });
        if let Some(g) = m.group_mut(gid) {
            g.sizes = t.sizes.clone().sane(g.panes.len());
            // By pane, never by place: whatever else is in the tab, the keyboard starts in a
            // pane of the person's.
            g.focus = mine.get(t.focus).or(mine.first()).copied().unwrap_or(g.focus);
        }
    }
    m.planned += 1;
    let room = m.tabs.len() + m.spawning < MAX_TABS;
    if let Some(next) = m.plan.get(m.planned).cloned().filter(|_| room) {
        // Panes of the same saved tab go to the tab made for it; a new saved tab starts its own.
        let group = if next.tab == tab { group } else { None };
        tabs::start(m, fx, Why::Restore { tab: next.tab, pane: next.pane, group }, Some(next.dir), None);
        return;
    }
    m.planned = m.plan.len();
    let want = m.kept.active.min(m.groups.len().saturating_sub(1));
    if let Some(id) = m.groups.get(want).map(|g| g.focus) {
        if let Some(i) = m.index_of(id) {
            m.active = i;
        }
    }
    tabs::reset_view(m, fx);
    changed(m, fx);
}

/// The settings file holds what the window holds, if that differs.
pub fn keep(m: &mut Model, fx: &mut Fx) {
    // While a saved layout is still being started, the window holds only part of it.
    if m.for_mind || m.window.owner().is_some() || m.planned < m.plan.len() {
        return;
    }
    let now = Saved::of(m);
    if now != m.kept {
        m.kept = now.clone();
        fx.save_settings(now);
    }
}

/// The panes the question was about go, and no others: a pane added while it was open is a pane
/// nobody checked.
pub fn shrink(m: &mut Model, fx: &mut Fx, gid: u64) {
    let ids = std::mem::take(&mut m.asked);
    let ids: Vec<u64> = ids.into_iter().filter(|id| m.tab_by_id(*id).is_some_and(|t| t.group == gid)).collect();
    for id in ids {
        tabs::remove(m, fx, id);
    }
    changed(m, fx);
}

/// What a layout call tells: the tab it is about, and how its panes stand.
pub fn body(m: &Model, gid: u64) -> serde_json::Value {
    let Some(g) = m.group(gid) else {
        return serde_json::json!({ "tab": null });
    };
    serde_json::json!({
        "tab": m.groups.iter().position(|x| x.id == gid),
        "panes": g.panes.len(),
        "starting": g.pending,
        "layout": layout::name(g.panes.len()),
        "focus": g.focus_index(),
        "zoomed": g.zoomed,
        "type_in_all_panes": g.broadcast,
        "notice": m.notice,
    })
}

/// A pane whose shell had exited is replaced where it was.
pub fn restart_pane(m: &mut Model, fx: &mut Fx, gid: u64, at: usize) {
    if let Some(sentence) = full(m, 1) {
        return refuse(m, fx, sentence);
    }
    start_pane(m, fx, gid, Some(at), true, None);
}
