//! Where each app's dock button is on the screen, for the compositor (#1597, design/motion-and-light
//! rule 2).
//!
//! labwc grows a window out of its dock icon and shrinks it back into it. It cannot see the dock (the
//! dock is drawn inside the shell's one fullscreen window), so the shell tells it: for every window,
//! `zwlr_foreign_toplevel_handle_v1.set_rectangle` with the rectangle of that window's app's button,
//! again whenever the dock's layout changes. An app whose button is paged out of sight gets the
//! rectangle of the page button on the side it is on, so the window still flies to the dock.
//!
//! This file is the arithmetic only, with no Slint and no Wayland, so it is tested without a screen.
//! It MIRRORS the layout in `crates/yantrik-ui-slint/ui/components/grounded_dock.slint` (the numbers
//! come from `Theme.dock-*`); if either changes, change the other. `tests::mirrors_the_component`
//! pins the numbers it relies on, and the machine test on VM 541 is what shows they still agree
//! with the screen.

use std::collections::HashMap;

/// A rectangle in the shell window's own logical pixels, origin top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The dock's constants, as `Theme` declares them (`crates/yantrik-design-tokens/slint/theme.slint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub button: i32,
    pub pad: i32,
    pub gap: i32,
    pub pager_w: i32,
    pub bar_h: i32,
    pub max_w: i32,
    pub side_margin: i32,
}

/// `Theme.dock-button`, `dock-pad`, `dock-gap`, `dock-pager-w`, `taskbar-height`, `dock-max-w`,
/// `dock-side-margin`.
pub const THEME: Geometry = Geometry { button: 52, pad: 6, gap: 4, pager_w: 32, bar_h: 64, max_w: 880, side_margin: 32 };

/// What the dock shows: the middle's app ids in order, the page it is on, and whether a shell
/// screen put away takes a button after Apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dock {
    pub apps: Vec<String>,
    pub first: usize,
    pub minimized_screen: bool,
    /// The shell window's size.
    pub width: i32,
    pub height: i32,
}

/// One entry of the middle that is on the current page, or off it.
fn slot(g: &Geometry) -> i32 {
    g.button + g.gap
}

/// How many middle buttons fit with no paging, and with paging (both page buttons reserved).
/// Mirrors `fit-all` and `paged-cap`.
fn capacities(g: &Geometry, width: i32, extra: i32) -> (i32, i32) {
    let max_body = g.max_w.min(width - g.side_margin);
    let fixed_w = 2 * g.button + 1 + 2 * g.gap;
    let room = max_body - 2 * g.pad - fixed_w;
    let fit_all = (room.div_euclid(slot(g)) - extra).max(0);
    let paged_cap = ((room - 2 * (g.pager_w + g.gap)).div_euclid(slot(g)) - extra).max(1);
    (fit_all, paged_cap)
}

/// The rectangle of every app's button, by app id; apps off the page get the page button on their
/// side. Empty when the window has no size yet.
pub fn rects(g: &Geometry, dock: &Dock) -> HashMap<String, Rect> {
    let mut out = HashMap::new();
    if dock.width <= 0 || dock.height <= 0 {
        return out;
    }
    let n = dock.apps.len() as i32;
    let extra = i32::from(dock.minimized_screen);
    let (fit_all, paged_cap) = capacities(g, dock.width, extra);
    let paged = n > fit_all;
    let cap = if paged { paged_cap } else { n };
    let start = if paged { (dock.first as i32).min(n - cap).max(0) } else { 0 };
    let shown = (n - start).min(cap).max(0);

    // The body's children, left to right, each with its width. Spacing is `gap` between children.
    let mut widths: Vec<i32> = vec![g.button]; // Apps
    if extra == 1 {
        widths.push(g.button);
    }
    let back = if paged { widths.push(g.pager_w); Some(widths.len() - 1) } else { None };
    let middle = if n > 0 { widths.push((shown * slot(g) - g.gap).max(0)); Some(widths.len() - 1) } else { None };
    let fwd = if paged { widths.push(g.pager_w); Some(widths.len() - 1) } else { None };
    widths.push(1); // divider
    widths.push(g.button); // the mind
    let body_w: i32 = widths.iter().sum::<i32>() + g.gap * (widths.len() as i32 - 1);
    let bar_w = body_w + 2 * g.pad;
    let bar_x = (dock.width - bar_w) / 2;
    let bar_y = dock.height - g.bar_h;
    let child_x = |i: usize| -> i32 { bar_x + g.pad + widths[..i].iter().sum::<i32>() + g.gap * i as i32 };
    let top = bar_y + g.pad;
    let button_at = |x: i32, w: i32| Rect { x, y: top, w, h: g.button };

    for (i, app) in dock.apps.iter().enumerate() {
        let i = i as i32;
        let rect = if i >= start && i < start + cap {
            let x = child_x(middle.expect("apps exist")) + (i - start) * slot(g);
            button_at(x, g.button)
        } else if i < start {
            button_at(child_x(back.expect("an app before the page means paging")), g.pager_w)
        } else {
            button_at(child_x(fwd.expect("an app after the page means paging")), g.pager_w)
        };
        out.entry(app.clone()).or_insert(rect);
    }
    out
}

/// What was last sent for each window, so the compositor hears only changes.
#[derive(Default)]
pub struct Sent(HashMap<u64, Rect>);

impl Sent {
    /// The windows (id, dock app id) whose rectangle differs from what was sent, with the rectangle.
    /// A window whose app has no button (not in the dock) is skipped and forgotten, so it is sent
    /// again if a button appears.
    pub fn changes(&mut self, windows: &[(u64, String)], now: &HashMap<String, Rect>) -> Vec<(u64, Rect)> {
        let mut out = Vec::new();
        let mut keep = HashMap::new();
        for (id, app) in windows {
            let Some(r) = now.get(app) else { continue };
            keep.insert(*id, *r);
            if self.0.get(id) != Some(r) {
                out.push((*id, *r));
            }
        }
        self.0 = keep;
        out
    }

    /// Forget everything, as when the connection is lost: the next connection hears all of it.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dock(apps: &[&str], first: usize, w: i32) -> Dock {
        Dock { apps: apps.iter().map(|s| s.to_string()).collect(), first, minimized_screen: false, width: w, height: 800 }
    }

    #[test]
    fn mirrors_the_component() {
        // The slint source says these; if it changes, this fails first.
        let slint = include_str!("../../yantrik-ui-slint/ui/components/grounded_dock.slint");
        let theme = include_str!("../../yantrik-design-tokens/slint/theme.slint");
        for (name, v) in [("dock-button", THEME.button), ("dock-pad", THEME.pad), ("dock-gap", THEME.gap), ("dock-pager-w", THEME.pager_w), ("taskbar-height", THEME.bar_h), ("dock-max-w", THEME.max_w), ("dock-side-margin", THEME.side_margin)] {
            let needle = format!("{name}: {v}px;");
            assert!(theme.contains(&needle), "Theme.{name} is no longer {v}px: update dock_rects::THEME");
        }
        assert!(slint.contains("property <length> fixed-w: 2 * Theme.dock-button + 1px + 2 * Theme.dock-gap;"));
        assert!(slint.contains("(Theme.dock-pager-w + Theme.dock-gap)) / root.slot) - root.extra"));
    }

    #[test]
    fn three_apps_sit_centred_on_the_bottom_edge() {
        let r = rects(&THEME, &dock(&["notes", "terminal", "files"], 0, 1280));
        // Apps(52) 4 middle(3*56-4=164) 4 divider(1) 4 mind(52) = 52+4+164+4+1+4+52 = 281; bar = 293.
        let bar_x = (1280 - 293) / 2;
        assert_eq!(r["notes"], Rect { x: bar_x + 6 + 52 + 4, y: 800 - 64 + 6, w: 52, h: 52 });
        assert_eq!(r["terminal"].x - r["notes"].x, 56);
        assert_eq!(r["files"].x - r["terminal"].x, 56);
        assert!(r.values().all(|v| v.y == 742 && v.h == 52));
    }

    #[test]
    fn a_new_app_moves_the_others() {
        let a = rects(&THEME, &dock(&["notes"], 0, 1280));
        let b = rects(&THEME, &dock(&["notes", "terminal"], 0, 1280));
        assert_ne!(a["notes"], b["notes"], "the bar is centred, so adding a button shifts the rest: they must be re-sent");
    }

    #[test]
    fn a_paged_out_app_flies_to_its_pager_button() {
        // 600 wide: max_body 568, room 568-12-113 = 443; fit_all = 7 - 0; 12 apps page.
        let apps: Vec<String> = (0..12).map(|i| format!("a{i}")).collect();
        let refs: Vec<&str> = apps.iter().map(|s| s.as_str()).collect();
        let d = dock(&refs, 3, 600);
        let r = rects(&THEME, &d);
        let (_, cap) = capacities(&THEME, 600, 0);
        assert!(cap >= 1 && (cap as usize) < 12);
        // a0 is before the page: the back pager (32 wide); the last is after it: the forward one.
        assert_eq!(r["a0"].w, 32);
        assert_eq!(r["a11"].w, 32);
        assert!(r["a0"].x < r["a3"].x && r["a3"].x < r["a11"].x);
        assert_eq!(r["a3"].w, 52);
        // Every app on the page is a distinct 52 px slot.
        assert_eq!(r["a4"].x - r["a3"].x, 56);
    }

    #[test]
    fn first_is_clamped_like_the_component() {
        let apps: Vec<String> = (0..12).map(|i| format!("a{i}")).collect();
        let refs: Vec<&str> = apps.iter().map(|s| s.as_str()).collect();
        let r = rects(&THEME, &dock(&refs, 99, 600));
        let (_, cap) = capacities(&THEME, 600, 0);
        // Clamped to n - cap: the last app is the last button of the page, not after it.
        assert_eq!(r["a11"].w, 52);
        assert_eq!(r[&format!("a{}", 12 - cap)].w, 52);
    }

    #[test]
    fn no_size_no_rectangles() {
        assert!(rects(&THEME, &dock(&["notes"], 0, 0)).is_empty());
    }

    #[test]
    fn only_changes_are_sent_and_a_lost_connection_resends() {
        let mut sent = Sent::default();
        let windows = vec![(1, "notes".to_string()), (2, "notes".to_string()), (3, "ghost".to_string())];
        let now = rects(&THEME, &dock(&["notes"], 0, 1280));
        assert_eq!(sent.changes(&windows, &now).len(), 2, "both Notes windows, none for an app with no button");
        assert!(sent.changes(&windows, &now).is_empty(), "nothing changed, nothing sent");
        let wider = rects(&THEME, &dock(&["notes"], 0, 1920));
        assert_eq!(sent.changes(&windows, &wider).len(), 2, "the dock moved: every window hears it");
        sent.clear();
        assert_eq!(sent.changes(&windows, &wider).len(), 2);
    }
}
