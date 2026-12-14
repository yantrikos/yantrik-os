//! Every change to the model is one of these, wherever it came from: a key, a button, the Mind,
//! or what a worker or a shell found.

use std::sync::Arc;

use serde_json::Value;
use yantrik_app::app::WindowId;

use crate::layout::{Way, MAX_PANES};
use crate::model::Facts;
use crate::session::Session;

/// What the header, the tab strip, the find bar and the prompt can ask for, by the id the window
/// sends. A shortcut asks for the same ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    New,
    Close,
    ConfirmClose,
    CancelClose,
    Restart,
    Live,
    Dismiss,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    NextTab,
    PreviousTab,
    NextMatch,
    PreviousMatch,
    Explain,
    // ── Panes (#1563) ──
    /// A layout from the picker: this many panes in the tab.
    Layout(usize),
    SplitRight,
    SplitDown,
    /// Close the focused pane (the tab, if it is the last one).
    ClosePane,
    Focus(Way),
    /// The focused pane fills the window, and back.
    ZoomPane,
    /// Every pane the same size.
    Equalize,
    /// Turn "Type in all panes" on or off. Only a person's.
    Broadcast,
    // ── Selecting and copying (#1652) ──
    /// Copy the selection, or the visible screen if nothing is selected.
    Copy,
    /// Select the history and the screen of the focused pane.
    SelectAll,
    /// "Suggestions" in the More menu: the grey suggestion on, or off (#1661). Only a person's.
    Suggestions,
}

impl Do {
    pub fn of(id: &str) -> Option<Do> {
        Some(match id {
            "new" => Do::New,
            "close" => Do::Close,
            "confirm-close" => Do::ConfirmClose,
            "cancel-close" => Do::CancelClose,
            "restart" => Do::Restart,
            "live" => Do::Live,
            "dismiss" => Do::Dismiss,
            "zoom-in" => Do::ZoomIn,
            "zoom-out" => Do::ZoomOut,
            "zoom-reset" => Do::ZoomReset,
            "next-tab" => Do::NextTab,
            "previous-tab" => Do::PreviousTab,
            "next-match" => Do::NextMatch,
            "previous-match" => Do::PreviousMatch,
            "explain" => Do::Explain,
            "split-right" => Do::SplitRight,
            "split-down" => Do::SplitDown,
            "close-pane" => Do::ClosePane,
            "focus-left" => Do::Focus(Way::Left),
            "focus-right" => Do::Focus(Way::Right),
            "focus-up" => Do::Focus(Way::Up),
            "focus-down" => Do::Focus(Way::Down),
            "zoom-pane" => Do::ZoomPane,
            "equalize" => Do::Equalize,
            "broadcast" => Do::Broadcast,
            "copy" => Do::Copy,
            "select-all" => Do::SelectAll,
            "suggestions" => Do::Suggestions,
            _ if id.starts_with("layout-") => {
                return id["layout-".len()..].parse().ok().filter(|n| (1..=MAX_PANES).contains(n)).map(Do::Layout)
            }
            _ => return None,
        })
    }
}

/// Why a tab is being started, which says what the person or the caller is told of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// The first tab, at start.
    First,
    /// The New tab button or its shortcut.
    Person,
    /// Restart on an exited shell: its tab has gone and this one takes its place.
    Restart,
    /// The `new_tab` action.
    NewTab,
    /// The `open_directory` action, with the path as it was asked for.
    Directory(String),
    /// A pane for a window tab that has gone to more panes: `at` is where it sits in the order
    /// (the end if none), and `focus` whether it takes the keyboard.
    Pane { group: u64, at: Option<usize>, focus: bool },
    /// A shell a saved layout asked for: the `pane`th of the `tab`th window tab.
    /// `group` is the window tab its earlier panes made, once there is one.
    Restore { tab: usize, pane: usize, group: Option<u64> },
}

/// Which way a split is made. The layouts are the six of `layout.rs`, so this says where the new
/// shell goes in the order: after the focused pane (right), or after the focused pane's row or
/// column (down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Right,
    Down,
}

/// A shell that was started on a worker, or why it could not be.
#[derive(Clone)]
pub struct Spawned {
    pub why: Why,
    /// The Mind that opened the shell, which runs in the outside view; `None` for the person's own.
    pub owner: Option<crate::owner::Owner>,
    pub result: Result<(Arc<Session>, Facts), String>,
}

/// What `run` or `send_input` found out, read by the worker that waited for the shell.
#[derive(Clone)]
pub struct Reply {
    /// The tab the input went to.
    pub tab: u64,
    pub body: Value,
}

#[derive(Clone)]
pub enum Command {
    // ── The window ──
    Do(Do),
    SelectTab(i32),
    CloseTab(i32),
    Resized(i32, i32),
    Scroll(i32),
    Search(String),
    Paste(String),
    /// Bytes for the active shell, from a key.
    Input(Vec<u8>),
    /// A key took some of the grey suggestion (#1661): it is typed into the line as the person's
    /// own text, and nothing is run. Checked again when it lands, against the screen as it is.
    TakeGhost(crate::ghost::Take),
    /// Private mode was turned on or off: what is held for the line is let go of now (`learn.rs`),
    /// at a quiet prompt too.
    Privacy,
    /// Esc on a line with a grey suggestion: hidden until the line changes.
    HideGhost,
    /// The room the panes have, and the size of a cell, as the window measured them.
    Canvas { width: f32, height: f32, cell_width: f32, cell_height: f32 },
    /// A click in the pane at this place in the active tab.
    FocusAt(i32),
    /// The × in the header of the pane at this place in the active tab (#1742).
    ClosePaneAt(i32),
    /// The wheel over the pane at this place in the active tab.
    ScrollPane(i32, i32),
    /// A divider was dropped: its place in the active tab's dividers, and how far, as a share of
    /// the window along the way it moves.
    Divider(i32, f32),
    /// A press in the pane at this place in the active tab: its row and column on the screen,
    /// and how many presses in a row (1, 2 or 3).
    SelectPress { pane: i32, row: i32, col: i32, clicks: u8 },
    /// The pointer moved with the button down (the row may be past the screen's top or bottom).
    SelectDrag { pane: i32, row: i32, col: i32 },
    /// The button came up.
    SelectRelease(i32),
    /// Two seconds after a copy.
    CopiedFades,

    // ── The surface ──
    Run(String),
    SendInput(String),
    NewTab,
    OpenDirectory(String),
    /// `set_layout`: this many panes in a tab (the active one if none is named, 0 is the first).
    SetLayout { tab: Option<usize>, panes: usize },
    /// `set_opacity`, or the See-through slider: the percent of the ground that stays. The
    /// slider can only send a value in range; the action may not, and is refused.
    SetSeeThrough(Option<i64>),
    /// `split_pane`.
    SplitPane(Split),
    /// `focus_pane`: the pane at this place in the active tab.
    FocusPane(usize),
    /// A surface action a Mind raised. Its shell is only ever one started in the outside view
    /// (`update/mind.rs`); the person's own typing is never wrapped.
    FromMind(crate::owner::Owner, Box<Command>),

    // ── What the workers and the shells found ──
    Spawned(Box<Spawned>),
    /// A shell was started and never answered: a panic, or the pool at its bound.
    SpawnLost,
    /// A pane was being started for this window tab and the worker never answered.
    PaneLost(u64),
    /// A shell of a saved layout was being started and the worker never answered.
    RestoreLost { tab: usize, pane: usize, group: Option<u64> },
    Answered(Box<Reply>),
    AnswerLost,
    Probed { tab: u64, facts: Facts },
    /// Path rows a worker listed for what was typed in a shell (`learn.rs`).
    PathRows { tab: u64, typed: String, dir: std::path::PathBuf, rows: Vec<crate::suggest::Row> },
    ProbeLost { tab: u64 },
    /// What a close or a quit was waiting to know: how many shells have something running.
    Checked { ticket: u64, busy: usize },
    CheckLost { ticket: u64 },
    Explained { generation: u64, answer: Result<String, String> },

    // ── The clock ──
    /// A shell has something new. At most one is queued a frame.
    Output,
    /// The frame after output: the window and the probes catch up.
    Frame,
    /// The probes that are due are run.
    Probe,
    /// The backstop of a logout or a close.
    EndNow,

    // ── The app's life ──
    CloseRequested(WindowId),
    QuitRequested,
    /// A second launch opened the window again while a close waited.
    Reopened,
    /// The process is asked to end: a logout, a signal, the display going.
    Ending,
    Activated,
}
