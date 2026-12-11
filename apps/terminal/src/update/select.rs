//! Selecting text with the mouse and copying it (#1652).
//!
//! The window reports pointer cells (`pane-pressed`, `pane-dragged`, `pane-released`); this turns
//! them into one selection (`selection.rs`), kept with the pane it was made in. Starting one
//! clears every other. The selection is dropped when the lines under it change (`refresh`, on
//! every frame that drew new output) and when the pane is resized.
//!
//! In a Mind's copy of the window none of this exists: its commands are refused before they get
//! here (`update::reads_or_feeds_a_shell`), so nothing is selected and nothing is copied, and no
//! action reads the person's screen or scrollback through it.

use std::time::Duration;

use yantrik_app::effects::Effects;
use yantrik_app::timers::TimerId;

use super::{panes, say};
use crate::command::Command;
use crate::model::{Model, PART_COPY, PART_NOTICE, PART_PANES};
use crate::selection::{self, Pos, Selection};
use crate::Terminal;

type Fx = Effects<Terminal>;

/// How long "Copied 3 lines" stays on the notice line. Armed by a copy and by nothing else.
pub const COPIED: TimerId = TimerId("terminal.copied");
pub const COPIED_FOR: Duration = Duration::from_secs(2);

/// The most lines a drag past the edge scrolls at once.
const EDGE_STEP: i32 = 5;

/// The tab (an index into `m.tabs`) of pane `index` of the active window tab.
fn tab_at(m: &Model, index: i32) -> Option<usize> {
    let id = *m.active_group()?.panes.get(usize::try_from(index).ok()?)?;
    m.index_of(id)
}

/// The cell under (`row`, `col`) of the pane's screen as it is scrolled now, with the row clamped
/// into the screen; the second value is how far past the top (negative) or bottom (positive)
/// the pointer was, in rows.
fn cell_at(screen: &mut vt100::Screen, row: i32, col: i32) -> (Pos, i32) {
    let (rows, cols) = screen.size();
    let top = selection::history_len(screen).saturating_sub(screen.scrollback());
    let r = row.clamp(0, i32::from(rows) - 1);
    let outside = if row < 0 { row } else if row >= i32::from(rows) { row - i32::from(rows) + 1 } else { 0 };
    let c = col.clamp(0, i32::from(cols) - 1);
    (Pos { line: top + r as usize, col: c as u16 }, outside)
}

/// Every selection is dropped.
pub fn clear(m: &mut Model, fx: &mut Fx) {
    let mut any = false;
    for tab in &mut m.tabs {
        any |= tab.selection.take().is_some();
    }
    if any {
        fx.changed(PART_PANES);
    }
}

/// A press in pane `index`: it takes the keyboard, any selection is dropped, and a new one
/// starts under the pointer (the word for two presses, the line for three).
pub fn press(m: &mut Model, fx: &mut Fx, index: i32, row: i32, col: i32, clicks: u8) {
    let Some(at) = tab_at(m, index) else {
        return;
    };
    panes::focus_at(m, fx, index as usize, None);
    clear(m, fx);
    let session = m.tabs[at].session.clone();
    let selection = session.with_screen(|screen| {
        let (p, _) = cell_at(screen, row, col);
        Selection::press(screen, p, clicks)
    });
    m.tabs[at].selection = Some(selection);
    fx.changed(PART_PANES);
}

/// The pointer moved with the button down, or is held past the edge: the selection reaches
/// the cell under it, and the history scrolls a few lines when the pointer is past the top or
/// the bottom.
pub fn drag(m: &mut Model, fx: &mut Fx, index: i32, row: i32, col: i32) {
    let Some(at) = tab_at(m, index) else {
        return;
    };
    if !m.tabs[at].selection.as_ref().is_some_and(|s| s.dragging) {
        return;
    }
    let mut selection = m.tabs[at].selection.take().expect("checked above");
    let session = m.tabs[at].session.clone();
    let mut scrolled = false;
    let kept = session.with_screen(|screen| {
        if !selection.holds(screen) {
            return false;
        }
        let (_, outside) = cell_at(screen, row, col);
        if outside != 0 {
            // Past the top the history goes back (older lines), past the bottom it comes forward.
            let lines = (-outside).clamp(-EDGE_STEP, EDGE_STEP);
            let offset = screen.scrollback().saturating_add_signed(lines as isize);
            screen.set_scrollback(offset);
            scrolled = true;
        }
        let (p, _) = cell_at(screen, row, col);
        selection.drag(screen, p);
        true
    });
    if scrolled {
        session.nudge();
    }
    if kept {
        m.tabs[at].selection = Some(selection);
    }
    fx.changed(PART_PANES);
}

/// The button came up: a press that never moved selected nothing.
pub fn release(m: &mut Model, fx: &mut Fx, index: i32) {
    let Some(at) = tab_at(m, index) else {
        return;
    };
    if let Some(selection) = m.tabs[at].selection.as_mut() {
        if !selection.release() {
            m.tabs[at].selection = None;
        }
        fx.changed(PART_PANES);
    }
}

/// Select all: the history and the screen of the pane with the keyboard.
pub fn select_all(m: &mut Model, fx: &mut Fx) {
    let Some(at) = m.tab().map(|_| m.active) else {
        return;
    };
    clear(m, fx);
    let session = m.tabs[at].session.clone();
    m.tabs[at].selection = session.with_screen(Selection::all);
    fx.changed(PART_PANES);
}

/// The selection, if there is one in the tab in front and its lines are still what they were.
fn selected(m: &mut Model) -> Option<String> {
    let g = m.active_group()?;
    let ids: Vec<u64> = g.panes.clone();
    for id in ids {
        let at = m.index_of(id)?;
        let session = m.tabs[at].session.clone();
        let Some(selection) = m.tabs[at].selection.as_ref() else {
            continue;
        };
        let (holds, text) = session.with_screen(|screen| (selection.holds(screen), selection.text(screen)));
        if holds {
            if let Some(text) = text {
                return Some(text);
            }
        }
    }
    None
}

/// Copy: the selection, or with nothing selected the visible screen. The window puts the text on
/// the clipboard (`Model::copy`), and the notice line says which it was for two seconds.
pub fn copy(m: &mut Model, fx: &mut Fx) {
    let (text, said) = match selected(m) {
        Some(text) => {
            let n = text.lines().count().max(1);
            let said = if n == 1 { "Copied 1 line".to_string() } else { format!("Copied {n} lines") };
            (text, said)
        }
        None => {
            let Some(session) = m.session() else {
                return;
            };
            (session.snapshot().text, "Copied the screen".to_string())
        }
    };
    m.copy = (m.copy.0 + 1, text);
    fx.changed(PART_COPY);
    m.copied_said = said.clone();
    say(m, fx, said);
    fx.after(COPIED, COPIED_FOR, Command::CopiedFades);
}

/// Two seconds after a copy: its sentence goes if nothing else has taken the notice line.
pub fn fades(m: &mut Model, fx: &mut Fx) {
    if !m.copied_said.is_empty() && m.notice == m.copied_said {
        m.notice.clear();
        fx.changed(PART_NOTICE);
    }
    m.copied_said.clear();
}

/// Output reached the window: any selection whose lines changed, or whose pane was resized, goes.
pub fn refresh(m: &mut Model, fx: &mut Fx) {
    let mut dropped = false;
    for tab in &mut m.tabs {
        let Some(selection) = tab.selection.as_ref() else {
            continue;
        };
        if !tab.session.with_screen(|screen| selection.holds(screen)) {
            tab.selection = None;
            dropped = true;
        }
    }
    if dropped {
        fx.changed(PART_PANES);
    }
}
