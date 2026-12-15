//! Tabs: starting a shell, switching, and taking one away.
//!
//! A shell is started on a worker (a PTY, a fork and an exec, and the folder it opens in read
//! first), and the tab appears when it lands. The cap counts the tabs being started as well as
//! those open, so a burst of requests cannot go past it.

use std::path::PathBuf;
use std::sync::Arc;

use yantrik_app::effects::Effects;

use super::{frame, life, panes, refuse};
use crate::answers;
use crate::command::{Command, Reply, Spawned, Why};
use crate::model::{
    tabs_full, Facts, Model, Tab, PART_DIALOG, PART_EXPLAIN, PART_FIND, PART_FOCUS, PART_NOTICE,
    PART_RAISE, PART_SCREEN,
};
use crate::probe;
use crate::session::Session;
use crate::Terminal;

type Fx = Effects<Terminal>;

/// The sentence for a shell that never answered.
pub const NOT_STARTED: &str = "Terminal could not start the shell. Try again.";

/// Start a shell beside the active one, in the folder it is sitting in.
pub fn new_tab(m: &mut Model, fx: &mut Fx, why: Why, owner: Option<crate::owner::Owner>) {
    if let Some(full) = tabs_full(m.tabs.len() + m.spawning + m.reserved()) {
        return refuse(m, fx, full);
    }
    start(m, fx, why, None, owner);
}

/// Start a shell, in `dir` if one is given, else where the active shell is.
pub fn start(m: &mut Model, fx: &mut Fx, why: Why, dir: Option<PathBuf>, owner: Option<crate::owner::Owner>) {
    m.spawning += 1;
    // Every shell started in a Mind's window is that Mind's, in the outside view: whoever asked
    // (a button, a restart, a restored layout), the window never holds a person's shell (#1742).
    let owner = owner.or_else(|| m.window.owner());
    let (rows, cols, notify) = (m.rows, m.cols, m.hub.notifier());
    let active = m.session().cloned();
    let lost = match &why {
        Why::Restore { tab, pane, group } => Command::RestoreLost { tab: *tab, pane: *pane, group: *group },
        _ => Command::SpawnLost,
    };
    fx.spawn_or(lost, move |_| {
        // A saved folder that is gone is not a reason to lose the layout; looked at here, on the
        // worker, because a dead mount would hold the window.
        let dir = match why {
            Why::Restore { .. } => dir.filter(|d| d.is_dir()),
            _ => dir,
        };
        Command::Spawned(Box::new(Spawned { why, owner, result: spawn(dir, active, rows, cols, notify, owner.is_some()) }))
    });
}

/// The first tab, at start: the model counted it already, so only the worker is asked for.
pub fn first(m: &Model, fx: &mut Fx) {
    let (rows, cols, notify): (u16, u16, Arc<dyn Fn() + Send + Sync>) = (m.rows, m.cols, m.hub.notifier());
    // A saved layout starts with its first shell; the rest follow as each lands (`panes::restore_next`).
    let (why, dir) = match m.plan.first() {
        Some(p) => (Why::Restore { tab: p.tab, pane: p.pane, group: None }, Some(p.dir.clone())),
        None => (Why::First, None),
    };
    let lost = match &why {
        Why::Restore { tab, pane, group } => Command::RestoreLost { tab: *tab, pane: *pane, group: *group },
        _ => Command::SpawnLost,
    };
    // A window opened for a Mind starts with the Mind's own shell: in the outside view, with every
    // limit of a Mind's tab (#1742).
    let owner = m.window.owner();
    fx.spawn_or(lost, move |_| {
        // A folder that is gone is not a reason to lose the layout: the shell opens where it would.
        let dir = dir.filter(|d| d.is_dir());
        Command::Spawned(Box::new(Spawned { why, owner, result: spawn(dir, None, rows, cols, notify, owner.is_some()) }))
    });
}

/// On a worker: the folder is read and the shell started.
pub(super) fn spawn(
    dir: Option<PathBuf>,
    active: Option<Arc<Session>>,
    rows: u16,
    cols: u16,
    notify: Arc<dyn Fn() + Send + Sync>,
    outside: bool,
) -> Result<(Arc<Session>, Facts), String> {
    let dir = dir.unwrap_or_else(|| probe::start_dir(active.as_deref()));
    let dir = std::fs::canonicalize(dir).map_err(|e| format!("Could not open folder: {e}"))?;
    if !dir.is_dir() {
        return Err("The requested path is not a folder.".into());
    }
    let session = match outside {
        true => crate::outside::spawn(&dir, rows, cols, notify),
        false => Session::spawn(&dir, rows, cols, notify),
    }
    .map_err(|e| format!("Could not start the shell: {e}"))?;
    let facts = probe::read(&session);
    Ok((Arc::new(session), facts))
}

/// A shell has started, or could not. A tab started for a person is the one in front; for a
/// caller, the answer is that shell's own.
pub fn spawned(m: &mut Model, fx: &mut Fx, spawned: Spawned) {
    m.spawning = m.spawning.saturating_sub(1);
    let Spawned { why, owner, result } = spawned;
    let (session, facts) = match result {
        Ok(started) => started,
        Err(sentence) => {
            if let Why::Pane { group, .. } = why {
                panes::pane_lost(m, group);
            }
            // A saved layout goes on with the shells it still can start.
            if let Why::Restore { tab, pane, group } = why {
                refuse(m, fx, sentence);
                return panes::restore_next(m, fx, tab, pane, group);
            }
            return refuse(m, fx, sentence);
        }
    };
    // Started, and then the app was told to end: it is ended with the rest, and not shown.
    if m.leaving() {
        session.hang_up();
        m.dying.push(session);
        answers::fail(fx, super::CLOSING.to_string());
        return life::settle(m, fx);
    }
    if let Some(full) = tabs_full(m.tabs.len()) {
        session.hang_up();
        m.dying.push(session);
        if let Why::Restore { tab, pane, group } = why {
            refuse(m, fx, full);
            return panes::restore_next(m, fx, tab, pane, group);
        }
        return refuse(m, fx, full);
    }
    m.serial += 1;
    let id = m.serial;
    let Some((group, focus)) = panes::admit(m, &why, id, owner) else {
        // The tab it was started for has gone meanwhile, or is full.
        session.hang_up();
        m.dying.push(session);
        if let Why::Restore { tab, pane, group } = why {
            panes::restore_next(m, fx, tab, pane, group);
        }
        return life::settle(m, fx);
    };
    let revision = session.revision();
    m.tabs.push(Tab { id, session: session.clone(), facts: facts.clone(), probing: false, due: false, revision, outside: owner.is_some(), owner, group, selection: None, suggestion: None, typed: None, hidden: None, paths: Vec::new(), learned: revision });
    if focus {
        m.active = m.tabs.len() - 1;
        reset_view(m, fx);
    } else {
        panes::changed(m, fx);
    }
    m.notice.clear();
    fx.changed(PART_NOTICE);
    if focus {
        m.focus += 1;
        fx.changed(PART_FOCUS);
    }
    frame::catch_up(m, fx);
    if let Why::Directory(_) = &why {
        m.raises += 1;
        fx.changed(PART_RAISE);
    }
    if let Some(owner) = owner {
        // The Mind's own view of where it works; the person's keyboard stays where it was.
        m.mind_focus.insert(owner, id);
    }
    if let Why::Restore { tab, pane, .. } = why {
        panes::restore_next(m, fx, tab, pane, Some(group));
    }
    panes::keep(m, fx);
    if answers::owed(fx) {
        let reply = Reply { tab: id, body: answers::shell_body(&session, &facts) };
        let mut body = answers::landed(m, reply);
        if let Why::Pane { group, .. } = &why {
            if let serde_json::Value::Object(extra) = panes::body(m, *group) {
                body.as_object_mut().into_iter().for_each(|b| b.extend(extra.clone()));
            }
        }
        if let Why::Directory(given) = &why {
            body["asked_for"] = serde_json::json!(given);
        }
        answers::settle(m, fx, body);
    }
}

/// A shell was being started and the worker never answered.
pub fn spawn_lost(m: &mut Model, fx: &mut Fx) {
    m.spawning = m.spawning.saturating_sub(1);
    refuse(m, fx, NOT_STARTED);
    life::settle(m, fx);
}

/// Whatever the view held about the last tab is not about this one.
pub fn reset_view(m: &mut Model, fx: &mut Fx) {
    m.shown.clear();
    m.matches.clear();
    m.match_index = 0;
    m.query.clear();
    m.match_row = -1;
    m.explain.generation += 1;
    m.explain.working = false;
    m.explain.text.clear();
    crate::panes::fit(m);
    fx.changed(PART_FIND);
    fx.changed(PART_EXPLAIN);
    // With no tab left there is no key to differ from, and the screen still has to be emptied.
    fx.changed(PART_SCREEN);
}

/// The window tab at `index` (the strip's order) takes the keyboard, in the pane it last had.
pub fn select(m: &mut Model, fx: &mut Fx, index: i32) {
    let id = usize::try_from(index).ok().and_then(|i| m.groups.get(i)).map(|g| g.focus);
    if let Some(at) = id.and_then(|id| m.index_of(id)) {
        m.active = at;
        reset_view(m, fx);
        frame::catch_up(m, fx);
    }
}

/// The next or previous tab, wrapping at the ends.
pub fn step(m: &mut Model, fx: &mut Fx, forward: bool) {
    let n = m.groups.len();
    if let Some(here) = m.active_group_index() {
        select(m, fx, ((here + n + if forward { 1 } else { n - 1 }) % n) as i32);
    }
}

/// Take the tab with this id away, ending its shell.
pub fn remove(m: &mut Model, fx: &mut Fx, id: u64) {
    let Some(index) = m.index_of(id) else {
        return;
    };
    let tab = m.tabs.remove(index);
    // Ended now, whoever else still holds the session (a worker waiting on it), and remembered
    // until it is gone so that an end of the app waits for it.
    tab.session.hang_up();
    m.dying.push(tab.session);
    let was_active = index == m.active;
    let was_group = m.groups.iter().position(|g| g.id == tab.group);
    if index < m.active {
        m.active -= 1;
    }
    m.active = m.active.min(m.tabs.len().saturating_sub(1));
    let gone = panes::forget(m, id, tab.group);
    if was_active {
        // The keyboard stays in the tab if it has other panes, and else goes to the next tab.
        let next = match (gone, was_group) {
            (false, _) => m.group(tab.group).map(|g| g.focus),
            (true, Some(gi)) => m.groups.get(gi.min(m.groups.len().saturating_sub(1))).map(|g| g.focus),
            _ => None,
        };
        if let Some(at) = next.and_then(|id| m.index_of(id)) {
            m.active = at;
        }
    }
    panes::changed(m, fx);
    fx.changed(PART_DIALOG);
    reset_view(m, fx);
    frame::catch_up(m, fx);
}

/// Restart on an exited shell: its tab goes and a new one takes its place.
pub fn restart(m: &mut Model, fx: &mut Fx) {
    if m.session().is_some_and(|s| s.alive()) {
        return;
    }
    let Some((id, group)) = m.tab().map(|t| (t.id, t.group)) else {
        return;
    };
    let seat = m.group(group).filter(|g| g.panes.len() > 1).map(|g| g.focus_index());
    remove(m, fx, id);
    match seat {
        // A pane of a split is replaced in its place, in the tab it was in.
        Some(at) => panes::restart_pane(m, fx, group, at),
        None => new_tab(m, fx, Why::Restart, None),
    }
}
