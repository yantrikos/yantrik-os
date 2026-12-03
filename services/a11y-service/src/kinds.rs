//! The words the screen model speaks in: what the watcher tells it (`Fact`) and what a reader is
//! told in return (`Kind`), with the small types they share. Kept apart from `screen` so that
//! the model's rules stay in one file and its vocabulary in another; `screen` re-exports all of it.

use std::collections::HashSet;

use serde::Serialize;

use crate::completeness::Why;

/// An accessibility object: which connection, and where on it. Plain strings, so the model needs
/// no bus types.
pub type Key = (String, String);

/// One window a person is looking at, as `a11y.windows`, `a11y.now` and every event describe it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowInfo {
    /// The application's own name for itself: `zenity`, `firefox`, `soffice`.
    pub app: String,
    pub title: String,
    pub role: String,
    pub pid: u32,
    /// Opaque handle for `a11y.describe` and `a11y.act`, the same for as long as the window is
    /// open. Deliberately not a path a caller could construct: the only ones that work are ones
    /// we handed out.
    pub id: String,
}

/// What kind of change happened inside a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Text,
    Children,
    Name,
}

/// One thing the watcher learned, already resolved to windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// Every window there is, from a walk of the registry. The model is reconciled to it, except
    /// for the windows of `unanswered` connections: an application that did not answer in time
    /// has not closed its windows.
    Listing { windows: Vec<(Key, WindowInfo)>, unanswered: HashSet<String> },
    Opened(Key, WindowInfo),
    Closed(Key),
    Activated(Key),
    Deactivated(Key),
    Renamed(Key, String),
    /// The keyboard focus moved to the element `source` (its role and name), in a window if one
    /// was found.
    Focus { source: Key, window: Option<Key>, role: String, name: String },
    /// Something changed in the element `source`. `window` is `None` when only its application
    /// is known.
    Touched { source: Key, window: Option<Key>, app: String, what: What },
    /// Signals were lost, so the model may be wrong until the next `Listing`.
    Gap,
    /// The watcher refused, skipped or was cut short on something: the model is not complete
    /// (`completeness`).
    Missed(Why),
    /// The listing just applied asked every application, heard all, and left nothing waiting.
    Whole,
}

/// One change, as a reader is told it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    WindowOpened { window: WindowInfo },
    WindowClosed { window: WindowInfo },
    /// The window has a new title; `window.title` is the new one.
    WindowRenamed { window: WindowInfo },
    /// Another window is in front. `None`: the front window is one that publishes no tree.
    FrontChanged { window: Option<WindowInfo> },
    /// The keyboard focus is on another element. `window` is the id of the window it is in.
    FocusMoved { window: Option<String>, role: String, name: String },
    /// Something inside the window changed. One event stands for any number of changes.
    ContentChanged { window: Option<String>, app: String, what: Vec<&'static str> },
    /// The stream has a hole here: signals were lost, the bus went away, or the person was
    /// private. What follows is true again, but a reader should read `a11y.now`.
    Gap,
    /// `a11y.now`'s `complete` changed, in either direction. A reader that follows the stream
    /// is woken by it. Recorded only at a point of the text grid (`completeness`), except after a
    /// gap, which is told at once with the gap.
    CompletenessChanged { complete: bool },
}

/// Where the keyboard focus is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Focus {
    pub window: Option<String>,
    pub role: String,
    pub name: String,
}

/// Counted, never described. Nothing here moves once per keystroke, and nor does what
/// `a11y.now` says in `incomplete`: that is shown on the text grid, and counts steps (`completeness`).
#[derive(Debug, Default, Clone, Serialize)]
pub struct Counts {
    /// Events told.
    pub told: u64,
    /// Times the model was reconciled to a full listing.
    pub listings: u64,
    /// Times the stream had a hole.
    pub gaps: u64,
    /// Windows announced and not kept, because their connection or the model was full, and
    /// windows closed again to make room for a connection with fewer.
    pub refused_windows: u64,
}
