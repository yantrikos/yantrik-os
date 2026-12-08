//! The six layouts a window can hold, and where each pane sits in them (#1563).
//!
//! A layout is a count from 1 to 6. The count fixes the shape: the window is cut into *bands*
//! along one axis, and each band is cut into panes along the other. Sizes are shares that sum to
//! one, so dragging a divider moves one share into its neighbour and nothing else. Pure
//! arithmetic: nothing here knows about shells, the window or the clock.
//!
//! | Panes | Shape                                      | Bands (axis, panes in each) |
//! |-------|--------------------------------------------|-----------------------------|
//! | 1     | full window                                | columns: 1                  |
//! | 2     | side by side                               | columns: 1, 1               |
//! | 3     | one tall on the left, two stacked on right | columns: 1, 2               |
//! | 4     | 2 x 2                                      | rows: 2, 2                  |
//! | 5     | three on top, two below                    | rows: 3, 2                  |
//! | 6     | 3 x 2                                      | rows: 3, 3                  |
//!
//! Panes are numbered band by band, so the order is the order a person reads them in.

use serde::{Deserialize, Serialize};

/// The most panes one tab holds.
pub const MAX_PANES: usize = 6;
/// The least share of the window a band or a pane may be dragged down to.
pub const MIN_SHARE: f32 = 0.12;

/// Which way the bands lie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Bands are columns side by side; panes in a band are stacked.
    Columns,
    /// Bands are rows one above another; panes in a band sit side by side.
    Rows,
}

/// The shape of a layout: the bands' axis and how many panes each band holds.
pub fn shape(panes: usize) -> (Axis, &'static [usize]) {
    match panes.clamp(1, MAX_PANES) {
        1 => (Axis::Columns, &[1]),
        2 => (Axis::Columns, &[1, 1]),
        3 => (Axis::Columns, &[1, 2]),
        4 => (Axis::Rows, &[2, 2]),
        5 => (Axis::Rows, &[3, 2]),
        _ => (Axis::Rows, &[3, 3]),
    }
}

/// The name of a layout in the words `describe` uses.
pub fn name(panes: usize) -> &'static str {
    match panes.clamp(1, MAX_PANES) {
        1 => "single",
        2 => "side-by-side",
        3 => "tall-left",
        4 => "grid-2x2",
        5 => "three-over-two",
        _ => "grid-3x2",
    }
}

/// Shares of the window: one per band, and one per pane inside each band. Each list sums to one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Sizes {
    pub outer: Vec<f32>,
    pub inner: Vec<Vec<f32>>,
}

fn even(n: usize) -> Vec<f32> {
    vec![1.0 / n.max(1) as f32; n.max(1)]
}

impl Sizes {
    /// Every pane the same size.
    pub fn equal(panes: usize) -> Sizes {
        let (_, bands) = shape(panes);
        Sizes { outer: even(bands.len()), inner: bands.iter().map(|&n| even(n)).collect() }
    }

    /// Whether these shares belong to a layout of `panes`.
    pub fn fits(&self, panes: usize) -> bool {
        let (_, bands) = shape(panes);
        self.outer.len() == bands.len()
            && self.inner.len() == bands.len()
            && self.inner.iter().zip(bands).all(|(s, &n)| s.len() == n)
    }

    /// These shares if they are usable for `panes` (right counts, finite, each at least
    /// [`MIN_SHARE`], summing to one), else every pane equal. A saved file is never trusted.
    pub fn sane(self, panes: usize) -> Sizes {
        let good = |v: &[f32]| {
            v.iter().all(|s| s.is_finite() && *s >= MIN_SHARE - 1e-4) && (v.iter().sum::<f32>() - 1.0).abs() < 1e-3
        };
        if self.fits(panes) && good(&self.outer) && self.inner.iter().all(|v| good(v)) {
            self
        } else {
            Sizes::equal(panes)
        }
    }
}

/// A rectangle as shares of the whole window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where each pane sits, in pane order.
pub fn rects(panes: usize, sizes: &Sizes) -> Vec<Rect> {
    let (axis, bands) = shape(panes);
    let sizes = if sizes.fits(panes) { sizes.clone() } else { Sizes::equal(panes) };
    let mut out = Vec::with_capacity(panes);
    let mut at = 0.0;
    for (b, &count) in bands.iter().enumerate() {
        let band = sizes.outer[b];
        let mut inside = 0.0;
        for p in 0..count {
            let share = sizes.inner[b][p];
            out.push(match axis {
                Axis::Columns => Rect { x: at, y: inside, w: band, h: share },
                Axis::Rows => Rect { x: inside, y: at, w: share, h: band },
            });
            inside += share;
        }
        at += band;
    }
    out
}

/// Which share a divider moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Between band `i` and band `i + 1`.
    Band(usize),
    /// Between pane `p` and pane `p + 1` of band `b`.
    Pane(usize, usize),
}

/// A line between two neighbours, as the window draws and drags it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Divider {
    pub handle: Handle,
    /// The line is vertical: it parts left from right, and moves sideways.
    pub vertical: bool,
    /// The line itself, as shares of the window: zero thick, so a thickness is the window's.
    pub at: Rect,
}

/// Every divider of a layout, in a fixed order (bands first, then each band's panes).
pub fn dividers(panes: usize, sizes: &Sizes) -> Vec<Divider> {
    let (axis, bands) = shape(panes);
    let sizes = if sizes.fits(panes) { sizes.clone() } else { Sizes::equal(panes) };
    let mut out = Vec::new();
    let mut at = 0.0;
    for b in 0..bands.len().saturating_sub(1) {
        at += sizes.outer[b];
        out.push(match axis {
            Axis::Columns => Divider { handle: Handle::Band(b), vertical: true, at: Rect { x: at, y: 0.0, w: 0.0, h: 1.0 } },
            Axis::Rows => Divider { handle: Handle::Band(b), vertical: false, at: Rect { x: 0.0, y: at, w: 1.0, h: 0.0 } },
        });
    }
    let mut start = 0.0;
    for (b, &count) in bands.iter().enumerate() {
        let mut inside = 0.0;
        for p in 0..count.saturating_sub(1) {
            inside += sizes.inner[b][p];
            let (band, w) = (start, sizes.outer[b]);
            out.push(match axis {
                Axis::Columns => Divider { handle: Handle::Pane(b, p), vertical: false, at: Rect { x: band, y: inside, w, h: 0.0 } },
                Axis::Rows => Divider { handle: Handle::Pane(b, p), vertical: true, at: Rect { x: inside, y: band, w: 0.0, h: w } },
            });
        }
        start += sizes.outer[b];
    }
    out
}

/// Move `handle` by `delta` of the window along the way it moves, never taking either neighbour
/// under [`MIN_SHARE`]. Returns whether anything moved.
pub fn drag(panes: usize, sizes: &mut Sizes, handle: Handle, delta: f32) -> bool {
    if !sizes.fits(panes) || !delta.is_finite() {
        return false;
    }
    let pair = match handle {
        Handle::Band(i) if i + 1 < sizes.outer.len() => &mut sizes.outer[i..=i + 1],
        Handle::Pane(b, p) if sizes.inner.get(b).is_some_and(|v| p + 1 < v.len()) => &mut sizes.inner[b][p..=p + 1],
        _ => return false,
    };
    let delta = delta.clamp(-(pair[0] - MIN_SHARE).max(0.0), (pair[1] - MIN_SHARE).max(0.0));
    pair[0] += delta;
    pair[1] -= delta;
    delta.abs() > 1e-6
}

/// The neighbour of pane `from` in a direction, or `from` itself when there is none: the pane
/// whose rectangle is next along that way and overlaps this one's span the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

pub fn neighbour(rects: &[Rect], from: usize, way: Way) -> usize {
    let Some(me) = rects.get(from) else {
        return from;
    };
    let eps = 1e-3;
    let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.0);
    let mut best: Option<(usize, f32, f32)> = None;
    for (i, r) in rects.iter().enumerate().filter(|(i, _)| *i != from) {
        let (gap, shared) = match way {
            Way::Right => (r.x - (me.x + me.w), overlap(me.y, me.y + me.h, r.y, r.y + r.h)),
            Way::Left => (me.x - (r.x + r.w), overlap(me.y, me.y + me.h, r.y, r.y + r.h)),
            Way::Down => (r.y - (me.y + me.h), overlap(me.x, me.x + me.w, r.x, r.x + r.w)),
            Way::Up => (me.y - (r.y + r.h), overlap(me.x, me.x + me.w, r.x, r.x + r.w)),
        };
        if gap < -eps || shared <= eps {
            continue;
        }
        let better = best.map_or(true, |(_, g, s)| gap < g - eps || (gap < g + eps && shared > s + eps));
        if better {
            best = Some((i, gap, shared));
        }
    }
    best.map_or(from, |(i, _, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(r: &[Rect]) -> f32 {
        r.iter().map(|r| r.w * r.h).sum()
    }

    #[test]
    fn every_layout_fills_the_window_exactly_once() {
        for n in 1..=MAX_PANES {
            let r = rects(n, &Sizes::equal(n));
            assert_eq!(r.len(), n, "{n} panes");
            assert!((area(&r) - 1.0).abs() < 1e-4, "{n} panes cover {}", area(&r));
            assert!(r.iter().all(|r| r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 1.0001 && r.y + r.h <= 1.0001));
        }
    }

    #[test]
    fn the_layouts_are_the_ones_the_issue_draws() {
        let two = rects(2, &Sizes::equal(2));
        assert_eq!((two[0].x, two[1].x), (0.0, 0.5), "side by side");
        assert_eq!((two[0].h, two[1].h), (1.0, 1.0));
        let three = rects(3, &Sizes::equal(3));
        assert_eq!((three[0].w, three[0].h), (0.5, 1.0), "one tall pane on the left");
        assert_eq!((three[1].x, three[1].y, three[1].h), (0.5, 0.0, 0.5), "two stacked on the right");
        assert_eq!((three[2].x, three[2].y), (0.5, 0.5));
        let four = rects(4, &Sizes::equal(4));
        assert_eq!((four[0].w, four[0].h), (0.5, 0.5), "2 x 2");
        assert_eq!((four[3].x, four[3].y), (0.5, 0.5));
        let five = rects(5, &Sizes::equal(5));
        assert!((five[0].w - 1.0 / 3.0).abs() < 1e-4 && five[0].h == 0.5, "three on top");
        assert_eq!((five[3].w, five[3].y), (0.5, 0.5), "two below");
        let six = rects(6, &Sizes::equal(6));
        assert!((six[2].x - 2.0 / 3.0).abs() < 1e-4 && six[5].y == 0.5, "3 x 2");
    }

    #[test]
    fn a_divider_moves_one_share_into_its_neighbour_and_stops_at_the_minimum() {
        let mut s = Sizes::equal(2);
        assert!(drag(2, &mut s, Handle::Band(0), 0.2));
        assert!((s.outer[0] - 0.7).abs() < 1e-5 && (s.outer[1] - 0.3).abs() < 1e-5);
        assert!(drag(2, &mut s, Handle::Band(0), 5.0));
        assert!((s.outer[1] - MIN_SHARE).abs() < 1e-5, "stops at the least share");
        assert!(!drag(2, &mut s, Handle::Band(0), 1.0), "already at the stop");
        assert!((s.outer.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(!drag(2, &mut s, Handle::Pane(0, 0), 0.1), "a one-pane band has no divider");
        assert!(!drag(2, &mut s, Handle::Band(0), f32::NAN));
    }

    #[test]
    fn divider_counts_follow_the_layout() {
        let counts: Vec<_> = (1..=6).map(|n| dividers(n, &Sizes::equal(n)).len()).collect();
        assert_eq!(counts, vec![0, 1, 2, 3, 4, 5]);
        let d = dividers(3, &Sizes::equal(3));
        assert!(d[0].vertical && !d[1].vertical, "the tall pane's edge is vertical, the right stack's is horizontal");
        assert_eq!(d[1].at.x, 0.5);
    }

    #[test]
    fn saved_sizes_that_do_not_fit_are_replaced_by_equal_ones() {
        let mut s = Sizes::equal(4);
        s.outer = vec![0.9, 0.9];
        assert_eq!(s.sane(4), Sizes::equal(4));
        assert_eq!(Sizes::equal(2).sane(4), Sizes::equal(4), "wrong count");
        let mut nan = Sizes::equal(2);
        nan.outer[0] = f32::NAN;
        assert_eq!(nan.sane(2), Sizes::equal(2));
        let mut ok = Sizes::equal(2);
        drag(2, &mut ok, Handle::Band(0), 0.1);
        assert_eq!(ok.clone().sane(2), ok, "a good one is kept");
    }

    #[test]
    fn focus_moves_to_the_neighbour_in_that_direction_and_stays_at_the_edge() {
        let r = rects(3, &Sizes::equal(3));
        assert_eq!(neighbour(&r, 0, Way::Right), 1, "from the tall pane, the upper of the two");
        assert_eq!(neighbour(&r, 1, Way::Down), 2);
        assert_eq!(neighbour(&r, 2, Way::Up), 1);
        assert_eq!(neighbour(&r, 2, Way::Left), 0);
        assert_eq!(neighbour(&r, 0, Way::Left), 0, "nothing further left");
        assert_eq!(neighbour(&r, 1, Way::Up), 1);
        let r = rects(6, &Sizes::equal(6));
        assert_eq!(neighbour(&r, 0, Way::Right), 1);
        assert_eq!(neighbour(&r, 1, Way::Down), 4);
        assert_eq!(neighbour(&r, 5, Way::Left), 4);
        assert_eq!(neighbour(&r, 5, Way::Right), 5);
        let r = rects(5, &Sizes::equal(5));
        assert_eq!(neighbour(&r, 1, Way::Down), 3, "the middle of three over two goes to the nearer below");
    }
}
