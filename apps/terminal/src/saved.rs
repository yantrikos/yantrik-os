//! What the Terminal keeps between runs (#1563): the layout of each window tab, as the folders its
//! panes were in and the shares they had. Never scrollback, never what a shell was running, and
//! never a Mind's pane: a Mind's shell is the Mind's, and ends with the window.
//!
//! The file is only written when it would differ, and the layout only when some tab is split: a
//! window of single tabs keeps no layout, as before. The see-through setting is kept either way. A file is never trusted past its shape (`sane`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use yantrik_app::settings::Settings;

use crate::layout::{Sizes, MAX_PANES};
use crate::model::{Model, MAX_TABS};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SavedTab {
    /// The folder of each pane, in pane order.
    pub folders: Vec<String>,
    pub sizes: Sizes,
    /// The pane that had the keyboard.
    pub focus: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub tabs: Vec<SavedTab>,
    /// The window tab that was in front.
    pub active: usize,
    /// How much of the panes' ground stays (#1578), 60 to 100. A file from before it has none,
    /// which is opaque. Kept even for a window of single tabs.
    #[serde(default = "opaque")]
    pub see_through: i64,
    /// "Suggestions" in the More menu (#1661): on unless the person turned it off. A file from
    /// before it has none, which is on.
    #[serde(default = "on")]
    pub suggestions: bool,
    /// How many times the foot has named the key for the grey suggestion.
    #[serde(default)]
    pub hinted: u8,
}

fn on() -> bool {
    true
}

fn opaque() -> i64 {
    crate::see_through::FULL
}

impl Default for Saved {
    fn default() -> Self {
        Saved { tabs: Vec::new(), active: 0, see_through: opaque(), suggestions: true, hinted: 0 }
    }
}

impl Settings for Saved {
    const SCHEMA: u32 = 1;
}

/// One shell a saved layout asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub tab: usize,
    pub pane: usize,
    pub dir: PathBuf,
}

impl Saved {
    /// A file that is not trusted: tabs with no folders go, panes are capped at six a tab and
    /// the sessions at [`MAX_TABS`], and sizes that do not fit are made equal.
    pub fn sane(mut self) -> Saved {
        let mut left = MAX_TABS;
        self.tabs.retain_mut(|t| {
            t.folders.truncate(MAX_PANES.min(left));
            left -= t.folders.len();
            if t.folders.is_empty() {
                return false;
            }
            t.sizes = std::mem::take(&mut t.sizes).sane(t.folders.len());
            t.focus = t.focus.min(t.folders.len() - 1);
            true
        });
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.see_through = self.see_through.clamp(crate::see_through::MIN, crate::see_through::FULL);
        self.hinted = self.hinted.min(crate::ghost::HINTS + 1);
        self
    }

    /// The shells to start, in the order they are started.
    pub fn plan(&self) -> Vec<Planned> {
        self.tabs
            .iter()
            .enumerate()
            .flat_map(|(tab, t)| {
                t.folders.iter().enumerate().map(move |(pane, f)| Planned { tab, pane, dir: PathBuf::from(f) })
            })
            .collect()
    }

    /// What the window holds now: nothing, unless some tab is split.
    pub fn of(m: &Model) -> Saved {
        let mut tabs = Vec::new();
        let mut active = 0;
        let mut split = false;
        for g in &m.groups {
            let mine: Vec<_> = g.panes.iter().filter_map(|id| m.tabs.iter().find(|t| t.id == *id)).filter(|t| t.owner.is_none()).collect();
            if mine.is_empty() {
                continue;
            }
            split |= mine.len() > 1;
            if m.tab().is_some_and(|t| t.group == g.id) {
                active = tabs.len();
            }
            let sizes = if mine.len() == g.panes.len() { g.sizes.clone() } else { Sizes::equal(mine.len()) };
            tabs.push(SavedTab {
                folders: mine.iter().map(|t| t.facts.cwd.display().to_string()).collect(),
                sizes,
                focus: mine.iter().position(|t| t.id == g.focus).unwrap_or(0),
            });
        }
        // A level that came from Settings is not this window's own choice.
        let see_through = if m.see_through_default == Some(m.see_through) { crate::see_through::FULL } else { m.see_through };
        if split {
            Saved { tabs, active, see_through, suggestions: m.suggestions, hinted: m.hinted }
        } else {
            Saved { see_through, suggestions: m.suggestions, hinted: m.hinted, ..Saved::default() }
        }
    }
}
