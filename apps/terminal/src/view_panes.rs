//! The pane grid as the window draws it: where each shell sits, the edge it wears, and the
//! lines between them (#1563). The only code that writes the window's pane properties.
//!
//! The edge says whose a pane is and what it is doing, and never dims the others: a Mind's pane
//! has the gold edge and the Mind's name, every pane that takes the typing wears Ember, and the
//! one with the keyboard has the accent edge. In a window drawn for a Mind nothing is shown.

use std::hash::{Hash, Hasher};

use slint::{Model as _, ModelRc, VecModel};
use yantrik_app::for_mind::HIDDEN;

use crate::layout;
use crate::model::{title_of, Model};
use crate::panes::{Group, HEADER, PAD_MANY, PAD_ONE};
use crate::{DividerView, PaneView, SelectionRow, TerminalApp, TerminalRun};

/// The label a Mind's pane wears: who it is, as far as the window can tell. A Mind is known by a
/// hash of its token (`owner.rs`), so the label is a short, stable piece of that.
pub fn mind_name(owner: crate::owner::Owner) -> String {
    format!("Mind {:04x}", owner & 0xffff)
}

/// The name a window tab wears in the strip: the folder of the pane with the keyboard, and how
/// many panes there are when there are several.
pub fn tab_title(m: &Model, g: &Group) -> String {
    if m.for_mind {
        return HIDDEN.into();
    }
    let focus = m.tab_by_id(g.focus).map(|t| title_of(&t.facts.cwd)).unwrap_or_default();
    match g.panes.len() {
        0 | 1 => focus,
        n => format!("{focus} \u{b7} {n}"),
    }
}

/// Whether any shell of the tab is alive: the strip's dot.
pub fn tab_alive(m: &Model, g: &Group) -> bool {
    m.panes_of(g).any(|t| t.session.alive())
}

/// What the window knows of its panes: the grid, the dividers, and the facts the picker and the
/// bar over a broadcast read.
pub fn draw(ui: &TerminalApp, m: &Model) {
    let Some(g) = m.active_group() else {
        ui.set_panes(ModelRc::default());
        ui.set_dividers(ModelRc::default());
        ui.set_layout_count(1);
        ui.set_zoomed(false);
        ui.set_broadcast_on(false);
        ui.set_broadcast_count(0);
        ui.set_has_selection(false);
        return;
    };
    let n = g.panes.len();
    let rects = g.rects();
    let pad = if n == 1 || g.zoomed { PAD_ONE } else { PAD_MANY };
    let header = if n >= 2 && !g.zoomed && !m.for_mind { HEADER } else { 0.0 };
    let rgb = |(r, g, b)| slint::Color::from_rgb_u8(r, g, b);
    // Text never sits straight on the wallpaper (#1660): a run with text keeps a backing of the ground colour.
    let backing = crate::see_through::backing_alpha_u8(yantrik_app::see_through::ground_alpha(m.see_through, crate::see_through::MIN));
    // One model for the window's life: a pane is redrawn only when what it is drawn from moved,
    // so one busy pane does not rebuild the others every frame.
    let current = ui.get_panes();
    let kept = current.as_any().downcast_ref::<VecModel<PaneView>>().filter(|v| v.row_count() == n);
    let fresh = VecModel::<PaneView>::default();
    for (i, (tab, rect)) in m.panes_of(g).zip(rects).enumerate() {
        let focused = tab.id == g.focus;
        let mind = tab.owner.is_some();
        let shown = rect.w > 0.0 && rect.h > 0.0;
        let match_row = if focused { m.match_row } else { -1 };
        let edge = if n < 2 {
            0
        } else if mind {
            3
        } else if g.broadcast {
            2
        } else {
            i32::from(focused)
        };
        // The grey is read as the screen is now, so a line that just changed has none.
        let ghost = if shown { crate::ghost::shown(m, tab) } else { None };
        let mut seen = std::collections::hash_map::DefaultHasher::new();
        ghost.hash(&mut seen);
        (tab.id, tab.session.revision(), tab.session.geometry(), tab.session.alive(), m.for_mind).hash(&mut seen);
        (rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits(), pad.to_bits()).hash(&mut seen);
        (focused, edge, match_row, tab.owner, backing).hash(&mut seen);
        (header.to_bits(), header_alpha(backing).to_bits(), &tab.facts.cwd, &tab.facts.running).hash(&mut seen);
        tab.selection.as_ref().and_then(|s| s.span()).hash(&mut seen);
        let rev = (seen.finish() & 0x7fff_ffff) as i32;
        if let Some(v) = kept {
            if v.row_data(i).is_some_and(|row| row.rev == rev) {
                continue;
            }
        }
        let snap = (shown && !m.for_mind).then(|| tab.session.snapshot());
        let view = PaneView {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            pad,
            runs: ModelRc::new(VecModel::from(
                snap.as_ref()
                    .map(|s| {
                        s.runs
                            .iter()
                            .map(|r| TerminalRun {
                                text: r.text.as_str().into(),
                                row: r.row.into(),
                                col: r.col.into(),
                                columns: r.width.into(),
                                fg: rgb(r.fg),
                                // The ground's own colour is the ground: drawn as nothing, so that a
                                // see-through ground shows through the cells that have no colour.
                                bg: if r.bg != crate::see_through::GROUND { rgb(r.bg) } else if r.text.trim().is_empty() || backing == 0 { slint::Color::from_argb_u8(0, 0, 0, 0) } else { slint::Color::from_argb_u8(backing, r.bg.0, r.bg.1, r.bg.2) },
                                bold: r.bold,
                                underline: r.underline,
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            )),
            highlights: ModelRc::new(VecModel::from(highlights(tab, shown && !m.for_mind))),
            ghost: ghost.as_ref().map(|g| g.text.as_str()).unwrap_or_default().into(),
            ghost_row: ghost.as_ref().map_or(0, |g| g.row.into()),
            ghost_col: ghost.as_ref().map_or(0, |g| g.col.into()),
            ghost_columns: ghost.as_ref().map_or(0, |g| crate::ghost::cells(&g.text).into()),
            cursor_row: snap.as_ref().map_or(0, |s| s.cursor.0.into()),
            cursor_col: snap.as_ref().map_or(0, |s| s.cursor.1.into()),
            cursor_visible: snap.as_ref().is_some_and(|s| s.cursor_visible),
            alive: snap.as_ref().is_some_and(|s| s.alive),
            focused,
            edge,
            header: header,
            header_alpha: header_alpha(backing),
            dir: if header > 0.0 && !m.for_mind { header_dir(&tab.facts.cwd).into() } else { Default::default() },
            running: if header > 0.0 && !m.for_mind { tab.facts.running.clone().unwrap_or_default().into() } else { Default::default() },
            who: if header > 0.0 && !m.for_mind { tab.owner.map_or_else(|| "you".to_string(), mind_name).into() } else { Default::default() },
            label: tab.owner.map(mind_name).unwrap_or_default().into(),
            match_row,
            rev,
        };
        match kept {
            Some(v) => v.set_row_data(i, view),
            None => fresh.push(view),
        }
    }
    if kept.is_none() {
        ui.set_panes(ModelRc::new(fresh));
    }
    let dividers: Vec<DividerView> = if g.zoomed {
        Vec::new()
    } else {
        layout::dividers(n, &g.sizes)
            .into_iter()
            .map(|d| DividerView { x: d.at.x, y: d.at.y, w: d.at.w, h: d.at.h, vertical: d.vertical })
            .collect()
    };
    ui.set_dividers(ModelRc::new(VecModel::from(dividers)));
    ui.set_layout_count(n as i32);
    ui.set_zoomed(g.zoomed);
    ui.set_broadcast_on(g.broadcast);
    ui.set_broadcast_count(m.broadcasting_to(g) as i32);
    ui.set_has_selection(m.panes_of(g).any(|t| t.selection.as_ref().is_some_and(|s| s.span().is_some())));
}

/// The rows of the selection that are in view in this pane: nothing in a Mind's window, and
/// nothing where there is no selection.
fn highlights(tab: &crate::model::Tab, shown: bool) -> Vec<SelectionRow> {
    let Some(selection) = tab.selection.as_ref().filter(|_| shown) else {
        return Vec::new();
    };
    let (top, rows, cols) = tab.session.with_screen(|screen| {
        let (rows, cols) = screen.size();
        (crate::selection::history_len(screen).saturating_sub(screen.scrollback()), rows, cols)
    });
    selection
        .rows(top, rows, cols)
        .into_iter()
        .map(|(row, col, columns)| SelectionRow { row: row.into(), col: col.into(), columns: columns.into() })
        .collect()
}

/// A pane's folder for its header, shortened from the left so the end (the part that says where
/// it is) stays.
pub fn header_dir(cwd: &std::path::Path) -> String {
    let full = cwd.display().to_string();
    let n = full.chars().count();
    if n <= 40 {
        return full;
    }
    let tail: String = full.chars().skip(n - 39).collect();
    format!("\u{2026}{tail}")
}

/// How much of its surface colour a pane header wears: all of it on a solid ground, and the
/// backing the text runs wear (`backing`, 0 to 255) on a see-through one, so the header's words
/// are as readable as the shell's.
pub fn header_alpha(backing: u8) -> f32 {
    if backing == 0 { 1.0 } else { f32::from(backing) / 255.0 }
}
