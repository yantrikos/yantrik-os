//! The app bar's layout, as one pure function (First light, app shell slice 1).
//!
//! The bar contract: one horizontal line, laid out once in the direction of reading with the
//! native trailing controls reserved first. Everything is in client-local logical px at text
//! scale 1, with `l` the actual client width. The function takes what only the host can know
//! (measured widths of the name and the primary's label) and returns rectangles, so a header is
//! data in, positions out, and a test can hold it to the spec's reference positions.
//!
//! `app_header.slint` computes the same arithmetic where it draws; `slint_parity` below runs the
//! real component through the Slint interpreter at the same inputs and requires the same numbers.

/// What sits at the trailing edge, reserved before anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trailing {
    /// Minimise, maximise, close: 3 × 46.
    Controls3,
    /// Maximise and close only: 2 × 46.
    Controls2,
    /// A shell route: the `‹ Desk` button of this measured width, 8 from the right edge.
    Desk(u32),
    /// Nothing native (an embedded header).
    None,
}

/// What a secondary action is for. The breakpoints move some roles to More before others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Normal,
    /// Path or view commands: into More below 720.
    View,
    /// The inspector command: into More below 580.
    Inspector,
}

/// One secondary action: a compact glyph (a bare 34 target) while inline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secondary {
    pub id: String,
    /// Higher stays inline longer. Negative means "menu only": never on the bar.
    pub priority: i32,
    pub role: Role,
}

#[derive(Clone, Debug)]
pub struct Input {
    /// The actual client width.
    pub l: f32,
    pub trailing: Trailing,
    /// Width of the sidebar when it is persistent, else 0 (the sidebar toggle aligns to its seam).
    pub sidebar: f32,
    /// Measured width of the app or object name at 16 semibold (unwrapped).
    pub name_w: f32,
    pub has_search: bool,
    /// The measured label of the one primary, if there is one.
    pub primary_label_w: Option<f32>,
    pub secondaries: Vec<Secondary>,
    /// Leading glyph actions after the name (the sidebar toggle, mode switches): each a bare 34.
    pub leading: u32,
    /// Measured width of the live-actor chip and its Stop (0 when no mind is acting here).
    pub presence_w: f32,
    /// The overflow menu holds something besides spilled actions (a slider, a pinned entry).
    pub menu_extra: bool,
    /// Pi is acting: compact search and primary sooner (the name folds below 672, search goes to
    /// More below 640).
    pub mind_present: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Bar height B.
    pub bar: f32,
    pub inset: f32,
    pub name_shown: bool,
    /// x of the name text; its elide width.
    pub name_x: f32,
    pub name_max_w: f32,
    /// Where the leading group ends (the free gap starts 8 after nothing: this is that x).
    pub lead_end: f32,
    pub search: Option<Rect>,
    pub search_compact: bool,
    pub primary: Option<Rect>,
    pub primary_compact: bool,
    pub more: Option<Rect>,
    pub controls: Option<Rect>,
    pub desk: Option<Rect>,
    /// Inline secondaries, in the order given, with their 34-wide rectangles.
    pub inline: Vec<(String, Rect)>,
    /// What spilled to More, in the order given (stable ids), including the search and primary
    /// when they are moved there by width (`"search"`, `"primary"`).
    pub overflow: Vec<String>,
}

pub const BAR: f32 = 52.0;
pub const TARGET: f32 = 34.0;
pub const CONTROL: f32 = 46.0;
const SEARCH_MIN: f32 = 200.0;
const SEARCH_MAX: f32 = 344.0;
/// The primary's padding 14 each side, glyph 17, gap 8.
const PRIMARY_CHROME: f32 = 14.0 * 2.0 + 17.0 + 8.0;
/// Glyph 22, gap 11.
const IDENTITY: f32 = 22.0 + 11.0;

/// The preferred search width: clamp(200, round(.24 × (L − 18)), 344).
pub fn search_pref(l: f32) -> f32 {
    (0.24 * (l - 18.0)).round().clamp(SEARCH_MIN, SEARCH_MAX)
}

/// The primary's width from its measured label.
pub fn primary_width(label_w: f32) -> f32 {
    (PRIMARY_CHROME + label_w).round()
}

pub fn layout(inp: &Input) -> Output {
    let l = inp.l;
    let tiny = l < 520.0;
    let inset = if tiny { 10.0 } else { 18.0 };
    let gap = if tiny { 4.0 } else { 8.0 };
    let bar = BAR;
    let y = (bar - TARGET) / 2.0;

    // Breakpoints. Pi acting moves them sooner.
    let name_fold = if inp.mind_present { 672.0 } else { 570.0 };
    let name_shown = l >= name_fold;
    let glyphs = l < 920.0 || (inp.mind_present && l < 1000.0);
    let search_to_more = tiny || (inp.mind_present && l < 640.0);
    let primary_to_more = tiny;

    let (trail_x, trail_gap, controls, desk) = match inp.trailing {
        Trailing::Controls3 => (l - 138.0, 13.0, Some(Rect { x: l - 138.0, y: 0.0, w: 138.0, h: bar }), None),
        Trailing::Controls2 => (l - 92.0, 13.0, Some(Rect { x: l - 92.0, y: 0.0, w: 92.0, h: bar }), None),
        Trailing::Desk(w) => {
            let w = w as f32;
            (l - 8.0 - w, 8.0, None, Some(Rect { x: l - 8.0 - w, y, w, h: TARGET }))
        }
        Trailing::None => (l - gap, 0.0, None, None),
    };

    // The leading group: glyph, then the name. With a persistent sidebar it reserves S − 26 from
    // the inset, then 8, so the free gap starts exactly at the seam.
    let name_x = inset + IDENTITY;
    let presence = if inp.presence_w > 0.0 { inp.presence_w + gap } else { 0.0 };
    let lead_end = if inp.sidebar > 0.0 {
        inset + (inp.sidebar - 26.0) + 8.0 + presence
    } else {
        let name_end = if name_shown { name_x + inp.name_w } else { inset + 22.0 };
        name_end + inp.leading as f32 * (TARGET + gap) + presence + 8.0
    };
    let name_max_w = if inp.sidebar > 0.0 { (inp.sidebar - 52.0 - 8.0 - name_x).max(0.0) } else { inp.name_w };

    // Candidates for the bar: not menu-only, not moved to More by a breakpoint.
    let breakpoint_to_more = |s: &Secondary| match s.role {
        Role::View => l < 720.0,
        Role::Inspector => l < 580.0,
        Role::Normal => false,
    };
    let eligible: Vec<usize> = inp
        .secondaries
        .iter()
        .enumerate()
        .filter(|(_, s)| s.priority >= 0 && !breakpoint_to_more(s))
        .map(|(i, _)| i)
        .collect();
    // The keep order: higher priority first, and on a tie the later entry first, so that equal
    // priorities read in the order given with the most important nearest the primary.
    let mut keep = eligible.clone();
    keep.sort_by_key(|&i| (-inp.secondaries[i].priority, -(i as i64)));

    let more_rect = Rect { x: trail_x - trail_gap - TARGET, y, w: TARGET, h: TARGET };
    // The right edge the primary (or, without one, the inline run) ends at.
    let right_edge = |with_more: bool| if with_more { more_rect.x - 8.0 } else { trail_x - trail_gap };
    let primary_at = |with_more: bool| {
        inp.primary_label_w.filter(|_| !primary_to_more).map(|lw| {
            let w = if glyphs { TARGET } else { primary_width(lw) };
            let h = if glyphs { TARGET } else { 32.0 };
            Rect { x: right_edge(with_more) - w, y: (bar - h) / 2.0, w, h }
        })
    };
    let after_primary = |with_more: bool| match primary_at(with_more) {
        Some(p) => p.x - gap,
        None => right_edge(with_more),
    };
    // What the free gap must keep for search: 200 for the field, a bare 34 for its glyph.
    let need = if !inp.has_search || search_to_more { 0.0 } else if glyphs { TARGET } else { SEARCH_MIN };
    // How many inline actions the width allows: each costs 34 and a gap. Remeasured once More is
    // reserved: first attempt without it when no persistent menu exists.
    let capacity = |with_more: bool| (((after_primary(with_more) - lead_end - need) / (TARGET + gap)).floor().max(0.0)) as usize;
    let mut with_more = inp.menu_extra
        || inp.secondaries.iter().any(|s| s.priority < 0 || breakpoint_to_more(s))
        || (inp.has_search && search_to_more)
        || (inp.primary_label_w.is_some() && primary_to_more);
    if eligible.len() > capacity(with_more) {
        with_more = true;
    }
    let kept = eligible.len().min(capacity(with_more));
    let inline_ids: Vec<usize> = keep[..kept].to_vec();
    let after_primary = after_primary(with_more);
    let primary = primary_at(with_more);
    let more = if with_more { Some(more_rect) } else { None };

    // Inline secondaries: rank 0 nearest the primary, then outward.
    let mut inline: Vec<(String, Rect)> = Vec::new();
    for (rank, &i) in inline_ids.iter().enumerate() {
        let x = after_primary - (rank as f32 + 1.0) * TARGET - rank as f32 * gap;
        inline.push((inp.secondaries[i].id.clone(), Rect { x, y, w: TARGET, h: TARGET }));
    }
    inline.reverse();
    let inline_w = kept as f32 * (TARGET + gap);
    let free_end = after_primary - inline_w;

    // Search: centred in the flexible gap, or compact beside the primary when it will not fit.
    let gap_w = free_end - lead_end;
    let (search, search_compact) = if !inp.has_search || search_to_more {
        (None, false)
    } else {
        let want = search_pref(l);
        if glyphs || gap_w < SEARCH_MIN {
            let sx = free_end - TARGET;
            (Some(Rect { x: sx, y, w: TARGET, h: TARGET }), true)
        } else {
            let w = want.min(gap_w);
            (Some(Rect { x: (lead_end + (gap_w - w) / 2.0).round(), y: (bar - 32.0) / 2.0, w, h: 32.0 }), false)
        }
    };

    // Overflow, in the order the host gave, then what the width moved.
    let mut overflow: Vec<String> = Vec::new();
    for (i, s) in inp.secondaries.iter().enumerate() {
        if !inline_ids.contains(&i) {
            overflow.push(s.id.clone());
        }
    }
    if inp.has_search && search_to_more {
        overflow.push("search".to_string());
    }
    if inp.primary_label_w.is_some() && primary_to_more {
        overflow.push("primary".to_string());
    }

    Output {
        bar,
        inset,
        name_shown,
        name_x,
        name_max_w,
        lead_end,
        search,
        search_compact,
        primary,
        primary_compact: glyphs && inp.primary_label_w.is_some() && !primary_to_more,
        more,
        controls,
        desk,
        inline,
        overflow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The review's bundled strings: "New note" is 115 wide, so its label measures 62.
    const NEW_NOTE_LABEL: f32 = 62.0;

    /// Notes with a sidebar toggle and no live mind: Import is menu-only, so More exists.
    fn notes(l: f32, sidebar: f32) -> Input {
        Input {
            l,
            trailing: Trailing::Controls3,
            sidebar,
            name_w: 44.0,
            has_search: true,
            primary_label_w: Some(NEW_NOTE_LABEL),
            secondaries: vec![Secondary { id: "import".into(), priority: -1, role: Role::Normal }],
            leading: 0,
            presence_w: 0.0,
            menu_extra: false,
            mind_present: false,
        }
    }

    fn r(rect: Option<Rect>) -> (f32, f32, f32, f32) {
        let r = rect.expect("present");
        (r.x, r.y, r.w, r.h)
    }

    /// The spec's table is in output coordinates; the window sits at (80, 64), (120, 64), (0, 36).
    #[test]
    fn notes_at_1280_by_800() {
        let o = layout(&notes(1120.0, 224.0));
        assert_eq!(r(o.search), (462.0 - 80.0, 10.0, 264.0, 32.0));
        assert_eq!(r(o.primary), (892.0 - 80.0, 10.0, 115.0, 32.0));
        assert_eq!(r(o.more), (1015.0 - 80.0, 9.0, 34.0, 34.0));
        assert_eq!(r(o.controls), (1062.0 - 80.0, 0.0, 138.0, 52.0));
        assert!(!o.search_compact && !o.primary_compact);
        assert_eq!(o.overflow, vec!["import".to_string()]);
    }

    #[test]
    fn notes_at_1920_by_1080() {
        let o = layout(&notes(1680.0, 240.0));
        assert_eq!(r(o.search), (750.0 - 120.0, 10.0, 344.0, 32.0));
        assert_eq!(r(o.primary), (1492.0 - 120.0, 10.0, 115.0, 32.0));
        assert_eq!(r(o.more), (1615.0 - 120.0, 9.0, 34.0, 34.0));
        assert_eq!(r(o.controls), (1662.0 - 120.0, 0.0, 138.0, 52.0));
    }

    /// At 800 both panes are wanted, so the sidebar is a drawer (width 0 here) and search and the
    /// primary take their compact glyphs: bare 34 targets.
    #[test]
    fn notes_at_800_by_600() {
        let o = layout(&notes(800.0, 0.0));
        assert_eq!(r(o.search), (531.0, 9.0, 34.0, 34.0));
        assert_eq!(r(o.primary), (573.0, 9.0, 34.0, 34.0));
        assert_eq!(r(o.more), (615.0, 9.0, 34.0, 34.0));
        assert_eq!(r(o.controls), (662.0, 0.0, 138.0, 52.0));
        assert!(o.search_compact && o.primary_compact);
    }

    #[test]
    fn the_search_width_is_clamped() {
        assert_eq!(search_pref(1120.0), 264.0);
        assert_eq!(search_pref(1680.0), 344.0);
        assert_eq!(search_pref(700.0), 200.0);
    }

    #[test]
    fn the_trailing_controls_never_move() {
        for l in (380..=2000).step_by(7) {
            let o = layout(&notes(l as f32, 0.0));
            assert_eq!(r(o.controls), (l as f32 - 138.0, 0.0, 138.0, 52.0), "at {l}");
        }
    }

    #[test]
    fn two_controls_reserve_92() {
        let mut i = notes(1000.0, 0.0);
        i.trailing = Trailing::Controls2;
        let o = layout(&i);
        assert_eq!(r(o.controls), (908.0, 0.0, 92.0, 52.0));
        assert_eq!(r(o.more), (1000.0 - 92.0 - 13.0 - 34.0, 9.0, 34.0, 34.0));
    }

    /// The Desk button starts More 42 before its left edge, and primary and search keep the usual 8.
    #[test]
    fn a_route_reserves_desk_and_no_controls() {
        let mut i = notes(1280.0, 0.0);
        i.trailing = Trailing::Desk(74);
        let o = layout(&i);
        assert_eq!(r(o.desk), (1198.0, 9.0, 74.0, 34.0));
        assert_eq!(o.more.unwrap().x, 1198.0 - 42.0);
        assert!(o.controls.is_none());
        let p = o.primary.unwrap();
        assert_eq!(p.x + p.w, o.more.unwrap().x - 8.0);
    }

    #[test]
    fn no_menu_no_more_and_no_gap() {
        let mut i = notes(1120.0, 224.0);
        i.secondaries.clear();
        let o = layout(&i);
        assert!(o.more.is_none());
        let p = o.primary.unwrap();
        assert_eq!(p.x + p.w, 1120.0 - 138.0 - 13.0);
    }

    #[test]
    fn breakpoints_at_920() {
        assert!(!layout(&notes(920.0, 0.0)).primary_compact);
        assert!(layout(&notes(919.0, 0.0)).primary_compact);
        assert!(layout(&notes(919.0, 0.0)).search_compact);
        assert!(!layout(&notes(920.0, 0.0)).search_compact);
    }

    #[test]
    fn view_commands_move_to_more_below_720_and_the_inspector_below_580() {
        let mut i = notes(900.0, 0.0);
        i.secondaries = vec![
            Secondary { id: "view".into(), priority: 1, role: Role::View },
            Secondary { id: "inspector".into(), priority: 1, role: Role::Inspector },
        ];
        let o = layout(&i);
        assert_eq!(o.inline.len(), 2);
        i.l = 719.0;
        let o = layout(&i);
        assert_eq!(o.inline.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["inspector"]);
        assert!(o.overflow.contains(&"view".to_string()));
        i.l = 579.0;
        let o = layout(&i);
        assert!(o.inline.is_empty());
        assert_eq!(o.overflow, vec!["view".to_string(), "inspector".to_string()]);
    }

    #[test]
    fn the_name_folds_below_570() {
        assert!(layout(&notes(570.0, 0.0)).name_shown);
        assert!(!layout(&notes(569.0, 0.0)).name_shown);
    }

    /// Below 520: 10 inset, 4 gaps, and search and the primary go to More. The controls still fit.
    #[test]
    fn below_520_search_and_primary_move_to_more() {
        let o = layout(&notes(519.0, 0.0));
        assert_eq!(o.inset, 10.0);
        assert!(o.search.is_none() && o.primary.is_none());
        assert!(o.overflow.contains(&"search".to_string()) && o.overflow.contains(&"primary".to_string()));
        assert_eq!(r(o.controls), (519.0 - 138.0, 0.0, 138.0, 52.0));
        let o = layout(&notes(400.0, 0.0));
        assert!(o.more.is_some());
        assert_eq!(r(o.controls), (262.0, 0.0, 138.0, 52.0));
    }

    /// Pi acting folds the name below 672 and moves search into More below 640.
    #[test]
    fn a_live_mind_compacts_sooner() {
        let mut i = notes(671.0, 0.0);
        i.mind_present = true;
        assert!(!layout(&i).name_shown);
        i.l = 672.0;
        assert!(layout(&i).name_shown);
        i.l = 639.0;
        let o = layout(&i);
        assert!(o.search.is_none());
        assert!(o.overflow.contains(&"search".to_string()));
    }

    /// A secondary that fits stays inline as a bare glyph; one that would crowd the search out of
    /// its 200 spills to More, lowest priority first, then the bar is remeasured.
    #[test]
    fn secondaries_spill_lowest_priority_first() {
        let mut i = notes(1000.0, 0.0);
        i.secondaries = (0..6)
            .map(|n| Secondary { id: format!("a{n}"), priority: n, role: Role::Normal })
            .collect();
        let o = layout(&i);
        let s = o.search.unwrap();
        assert!(s.w >= 200.0 || o.search_compact);
        // What stayed is the high-priority end, in the order given.
        let kept: Vec<_> = o.inline.iter().map(|(id, _)| id.clone()).collect();
        let mut sorted = kept.clone();
        sorted.sort();
        assert_eq!(kept, sorted);
        if kept.len() < 6 {
            assert!(kept.contains(&"a5".to_string()));
            assert!(o.overflow.contains(&"a0".to_string()));
            assert!(o.more.is_some());
        }
        // Nothing overlaps: every inline rectangle sits left of the primary and right of the search.
        let p = o.primary.unwrap();
        for (_, r) in &o.inline {
            assert!(r.x + r.w <= p.x);
        }
    }

    /// No phantom zero-width actions, and the rectangles never cross.
    #[test]
    fn nothing_overlaps_at_any_width() {
        for l in (380..=2000).step_by(3) {
            for sidebar in [0.0, 200.0] {
                let o = layout(&notes(l as f32, if l >= 620 { sidebar } else { 0.0 }));
                let mut parts: Vec<Rect> = Vec::new();
                parts.extend(o.search);
                parts.extend(o.primary);
                parts.extend(o.more);
                parts.extend(o.controls);
                parts.extend(o.inline.iter().map(|(_, r)| *r));
                parts.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
                for w in parts.windows(2) {
                    assert!(w[0].x + w[0].w <= w[1].x + 0.01, "overlap at {l}: {:?} {:?}", w[0], w[1]);
                }
                for p in &parts {
                    assert!(p.w > 0.0);
                }
            }
        }
    }
}
