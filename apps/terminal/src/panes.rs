//! Panes: how the window's tabs hold shells (#1563).
//!
//! `Model::tabs` is every shell, a pane each, and what counts toward [`MAX_TABS`](crate::model).
//! A [`Group`] is one tab of the window: one to six of those shells, the layout they sit in, and
//! which one has the keyboard. `Model::active` is always the shell with the keyboard, so Find,
//! the assistant panel, `run` and every key already act on the focused pane without knowing
//! there are others. A tab nobody split is a group of one, and behaves as a tab always did.
//!
//! This file is the model's side (what is where, who a key goes to, how big a pane is); what
//! changes it is `update/panes.rs`, and what draws it is `view_panes.rs`.

use std::sync::Arc;

use crate::layout::{self, Sizes};
use crate::model::{Model, Tab};
use crate::session::Session;

/// The room the window gives the panes, as it last said so: pixels, and the size of a cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Canvas {
    pub w: f32,
    pub h: f32,
    pub cell_w: f32,
    pub cell_h: f32,
}

/// The margin inside a pane: the one the window always had when it is alone, a slimmer one when
/// it shares the window.
pub const PAD_ONE: f32 = 16.0;
pub const PAD_MANY: f32 = 8.0;
/// The header row each pane wears when its tab has two or more (#1742).
pub const HEADER: f32 = 24.0;

/// One tab of the window.
#[derive(Debug, Clone)]
pub struct Group {
    pub id: u64,
    /// The ids of its shells, in pane order.
    pub panes: Vec<u64>,
    /// The pane that has the keyboard.
    pub focus: u64,
    pub sizes: Sizes,
    /// The focused pane fills the window, the others wait behind it.
    pub zoomed: bool,
    /// "Type in all panes" is on.
    pub broadcast: bool,
    /// Panes being started for it (`set_layout`, a split), which count toward its size.
    pub pending: usize,
}

impl Group {
    pub fn new(id: u64, first: u64) -> Group {
        Group { id, panes: vec![first], focus: first, sizes: Sizes::equal(1), zoomed: false, broadcast: false, pending: 0 }
    }

    /// Where the focused pane is in the layout.
    pub fn focus_index(&self) -> usize {
        self.panes.iter().position(|p| *p == self.focus).unwrap_or(0)
    }

    /// The panes as the window draws them: a zoomed tab shows only the focused one, whole.
    pub fn rects(&self) -> Vec<layout::Rect> {
        if self.zoomed {
            let mut r = vec![layout::Rect::default(); self.panes.len()];
            if let Some(slot) = r.get_mut(self.focus_index()) {
                *slot = layout::Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
            }
            r
        } else {
            layout::rects(self.panes.len(), &self.sizes)
        }
    }
}

impl Model {
    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn group_mut(&mut self, id: u64) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    /// The window tab the keyboard is in.
    pub fn active_group(&self) -> Option<&Group> {
        self.tab().and_then(|t| self.group(t.group))
    }

    pub fn active_group_index(&self) -> Option<usize> {
        let id = self.tab()?.group;
        self.groups.iter().position(|g| g.id == id)
    }

    pub fn tab_by_id(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// The shells of a window tab, in pane order.
    pub fn panes_of<'a>(&'a self, g: &'a Group) -> impl Iterator<Item = &'a Tab> + 'a {
        g.panes.iter().filter_map(|id| self.tab_by_id(*id))
    }

    /// Whether this shell shares its window tab with another.
    pub fn pane_of(&self, id: u64) -> bool {
        self.tab_by_id(id).and_then(|t| self.group(t.group)).is_some_and(|g| g.panes.len() > 1)
    }

    /// How many panes the active window tab has.
    pub fn pane_count(&self) -> usize {
        self.active_group().map_or(0, |g| g.panes.len())
    }

    /// The shells a key or a paste goes to: the focused one, or every living pane of the
    /// person's while "Type in all panes" is on. A Mind's pane is never one of them, and a key
    /// typed into a Mind's pane goes to it alone.
    pub fn recipients(&self) -> Vec<Arc<Session>> {
        let Some(tab) = self.tab() else {
            return Vec::new();
        };
        let alone = vec![tab.session.clone()];
        match self.group(tab.group) {
            Some(g) if g.broadcast && tab.owner.is_none() => {
                let all: Vec<_> =
                    self.panes_of(g).filter(|t| t.owner.is_none() && t.session.alive()).map(|t| t.session.clone()).collect();
                if all.is_empty() {
                    alone
                } else {
                    all
                }
            }
            _ => alone,
        }
    }

    /// How many panes of this tab take what is typed while "Type in all panes" is on.
    pub fn broadcasting_to(&self, g: &Group) -> usize {
        self.panes_of(g).filter(|t| t.owner.is_none() && t.session.alive()).count()
    }
}

/// The size in rows and columns the pane at `rect` has room for.
pub fn cells(canvas: &Canvas, rect: &layout::Rect, pad: f32) -> (u16, u16) {
    let cols = ((canvas.w * rect.w - 2.0 * pad) / canvas.cell_w.max(1.0)).floor();
    let rows = ((canvas.h * rect.h - 2.0 * pad - HEADER) / canvas.cell_h.max(1.0)).floor();
    (rows.clamp(2.0, 160.0) as u16, cols.clamp(8.0, 400.0) as u16)
}

/// Every pane of the active tab is told how big it is. A tab with one pane is the size the
/// window said; a pane that is already that size is not told again.
pub fn fit(m: &Model) {
    let Some(g) = m.active_group() else {
        return;
    };
    let alone = g.panes.len() == 1 || g.zoomed;
    let rects = g.rects();
    for (i, tab) in m.panes_of(g).enumerate() {
        let size = match (&m.canvas, rects.get(i)) {
            _ if alone && (!g.zoomed || tab.id == g.focus) => Some((m.rows, m.cols)),
            (Some(canvas), Some(rect)) if rect.w > 0.0 && rect.h > 0.0 => Some(cells(canvas, rect, PAD_MANY)),
            _ => None,
        };
        if let Some((rows, cols)) = size {
            if tab.session.geometry().1 != (rows, cols) {
                let _ = tab.session.resize(rows, cols);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_has_room_for_what_fits_inside_its_margin() {
        let canvas = Canvas { w: 1000.0, h: 600.0, cell_w: 8.0, cell_h: 20.0 };
        let half = layout::Rect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 };
        assert_eq!(cells(&canvas, &half, PAD_MANY), (28, 60));
        let tiny = layout::Rect { x: 0.0, y: 0.0, w: 0.01, h: 0.01 };
        assert_eq!(cells(&canvas, &tiny, PAD_MANY), (2, 8), "never below the least a shell can draw");
    }

    #[test]
    fn a_zoomed_group_draws_only_the_focused_pane_and_whole() {
        let mut g = Group::new(1, 10);
        g.panes = vec![10, 11, 12, 13];
        g.focus = 12;
        g.sizes = Sizes::equal(4);
        g.zoomed = true;
        let r = g.rects();
        assert_eq!(r[2], layout::Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        assert!(r.iter().enumerate().all(|(i, r)| i == 2 || (r.w == 0.0 && r.h == 0.0)));
    }
}
