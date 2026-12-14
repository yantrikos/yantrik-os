//! The three planes' width table, as a pure function (First light, app shell slice 1).
//!
//! At scale 1: S = clamp(200, round(.20 L), 240), I = 292, minimum work M = 420. The wanted
//! inspector is tried at I + M **before** the sidebar. `app_scaffold.slint` does the same
//! arithmetic where it lays out; `slint_parity` runs the real component and requires these
//! answers.

pub const SIDEBAR_MIN: f32 = 200.0;
pub const SIDEBAR_MAX: f32 = 240.0;
pub const INSPECTOR: f32 = 292.0;
pub const WORK_MIN: f32 = 420.0;
/// Slack the three-pane fit keeps (the keylines).
pub const SLACK: f32 = 8.0;

/// The sidebar's width at client width `l`.
pub fn sidebar_width(l: f32) -> f32 {
    (0.20 * l).round().clamp(SIDEBAR_MIN, SIDEBAR_MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// A persistent sidebar (its width is `sidebar_width(l)`), else it is a drawer when wanted.
    pub sidebar: bool,
    pub inspector: bool,
    /// A wanted pane that does not fit persistently opens over the work instead.
    pub sidebar_drawer: bool,
    pub inspector_drawer: bool,
}

pub fn plan(l: f32, sidebar_wanted: bool, inspector_wanted: bool) -> Plan {
    let s = sidebar_width(l);
    let (sidebar, inspector) = match (sidebar_wanted, inspector_wanted) {
        (true, true) if l >= s + WORK_MIN + INSPECTOR + SLACK => (true, true),
        // The inspector first: it is the pane that has something to say about the selection.
        (true, true) if l >= INSPECTOR + WORK_MIN => (false, true),
        (true, true) => (false, false),
        (true, false) => (l >= s + WORK_MIN, false),
        (false, true) => (false, l >= INSPECTOR + WORK_MIN),
        (false, false) => (false, false),
    };
    Plan {
        sidebar,
        inspector,
        sidebar_drawer: sidebar_wanted && !sidebar,
        inspector_drawer: inspector_wanted && !inspector,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(l: f32) -> (bool, bool) {
        let p = plan(l, true, true);
        (p.sidebar, p.inspector)
    }

    #[test]
    fn both_wanted_need_920() {
        assert_eq!(both(920.0), (true, true));
        assert_eq!(both(919.0), (false, true));
    }

    #[test]
    fn the_inspector_is_tried_before_the_sidebar_down_to_712() {
        assert_eq!(both(712.0), (false, true));
        assert_eq!(both(711.0), (false, false));
        assert!(plan(711.0, true, true).sidebar_drawer && plan(711.0, true, true).inspector_drawer);
        assert!(plan(800.0, true, true).sidebar_drawer && !plan(800.0, true, true).inspector_drawer);
    }

    #[test]
    fn a_sidebar_alone_keeps_down_to_620() {
        assert!(plan(620.0, true, false).sidebar);
        assert!(!plan(619.0, true, false).sidebar);
        assert!(plan(619.0, true, false).sidebar_drawer);
        // Settings keeps its navigation at 800.
        assert!(plan(800.0, true, false).sidebar);
    }

    #[test]
    fn an_inspector_alone_keeps_down_to_712() {
        assert!(plan(712.0, false, true).inspector);
        assert!(!plan(711.0, false, true).inspector);
        assert!(plan(711.0, false, true).inspector_drawer);
    }

    #[test]
    fn neither_wanted_gives_the_work_everything() {
        let p = plan(500.0, false, false);
        assert!(!p.sidebar && !p.inspector && !p.sidebar_drawer && !p.inspector_drawer);
    }

    #[test]
    fn closing_the_inspector_retests_the_sidebar_alone() {
        assert_eq!(both(800.0), (false, true));
        assert!(plan(800.0, true, false).sidebar);
    }

    #[test]
    fn the_sidebar_is_a_fifth_between_200_and_240() {
        assert_eq!(sidebar_width(920.0), 200.0);
        assert_eq!(sidebar_width(1120.0), 224.0);
        assert_eq!(sidebar_width(1680.0), 240.0);
    }

    #[test]
    fn the_work_never_falls_under_420_when_both_panes_stay() {
        for l in 600..2200 {
            let p = plan(l as f32, true, true);
            let s = if p.sidebar { sidebar_width(l as f32) } else { 0.0 };
            let i = if p.inspector { INSPECTOR } else { 0.0 };
            assert!(l as f32 - s - i >= WORK_MIN || (!p.sidebar && !p.inspector), "at {l}");
        }
    }
}
