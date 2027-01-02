//! What the Terminal is: its tabs, the sessions behind them, and the little the window holds that
//! is not the screen. The sessions own the PTYs and the screens (`session.rs`); the model holds
//! what the last probe found about each shell, so `describe` and the window never read `/proc`.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use yantrik_app::app::WindowId;
use yantrik_app::mind::Mind;

use crate::hub::Hub;
use crate::session::Session;

/// The parts of the window `render` draws separately.
pub const PART_TABS: &str = "tabs";
pub const PART_SCREEN: &str = "screen";
pub const PART_FIND: &str = "find";
pub const PART_EXPLAIN: &str = "explain";
pub const PART_NOTICE: &str = "notice";
pub const PART_DIALOG: &str = "dialog";
pub const PART_FONT: &str = "font";
pub const PART_FOCUS: &str = "focus";
pub const PART_RAISE: &str = "raise";
/// How much of the panes' ground shows (`see_through.rs`).
pub const PART_SEE_THROUGH: &str = "see-through";
/// The pane grid: where each pane sits, its frame, and the bar over a broadcast.
pub const PART_PANES: &str = "panes";
/// Text for the window to put on the clipboard (`Model::copy`).
pub const PART_COPY: &str = "copy";

/// The most tabs open at once. Each tab is a shell process and a PTY, so the number stays
/// bounded; 32 is enough for an agent that opens tabs as it works (#683) without exhausting the
/// machine. A tab being started counts: the cap is on what is open and what is on its way.
pub const MAX_TABS: usize = 32;

/// The text size the zoom keys move between, and the size they reset to.
pub const FONT_MIN: i32 = 11;
pub const FONT_MAX: i32 = 24;
pub const FONT_DEFAULT: i32 = 14;

/// The refusal to open one more tab, or `None` when there is room.
pub fn tabs_full(open: usize) -> Option<String> {
    (open >= MAX_TABS).then(|| format!("Terminal has {MAX_TABS} tabs. Close a tab before opening another."))
}

impl Model {
    /// Whether any tab has a foreground job other than its shell. `running` (what `describe`
    /// shows) is a probe's last reading and is only fresh for a job the `run` act started; the pty
    /// itself is asked too, so a typed or pasted command counts. The idle wait never ends the app
    /// over it.
    pub fn working(&self) -> bool {
        self.tabs.iter().any(|t| t.facts.running.is_some() || t.session.job_in_front())
    }
}

/// What a probe found out about one shell by reading `/proc`: where it is, and what is running
/// in it. Read off the UI thread; the model keeps the last one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    pub cwd: PathBuf,
    /// The name of the shell's foreground job, if it has one.
    pub running: Option<String>,
    /// Whether the shell is alive and has a child: what closing the tab would end.
    pub busy: bool,
}

pub struct Tab {
    pub id: u64,
    pub session: Arc<Session>,
    pub facts: Facts,
    /// A probe of this shell is on a worker.
    pub probing: bool,
    /// Something happened in this shell since it was probed.
    pub due: bool,
    /// The session's revision when the last frame looked.
    pub revision: u64,
    /// A Mind opened this shell, so it runs in the outside view (no Mind workshop exists in it).
    pub outside: bool,
    /// Which Mind opened it (`owner.rs`): only that Mind types into it or reads it.
    pub owner: Option<crate::owner::Owner>,
    /// The window tab this shell is a pane of (`panes.rs`). A tab with no split is one pane.
    pub group: u64,
    /// What the shell is being typed at, offered as grey and a list (`learn.rs`). Filled when the
    /// typed text changes; drawn by `ghost.rs` and the view (#1661, slice 2). Never in `describe`.
    pub suggestion: Option<crate::suggest::Suggestion>,
    /// The text the suggestion is for, so an unchanged line is not worked out again.
    pub typed: Option<String>,
    /// The line Esc hid the grey suggestion on: no ghost while the line is exactly this
    /// (`ghost.rs`); any change to the line forgets it.
    pub hidden: Option<String>,
    /// Path rows a worker listed for exactly `typed` (`learn::paths_arrived`).
    pub paths: Vec<crate::suggest::Row>,
    /// The session's revision when `learn.rs` last looked.
    pub learned: u64,
    /// What the person selected with the mouse in this pane (`selection.rs`, #1652).
    pub selection: Option<crate::selection::Selection>,
}

/// What a prompt is about to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// One shell, by its id: a tab with no split, or one pane of a split.
    Tab(u64),
    /// The panes of this window tab that were checked (`Model::asked`), and no others.
    Panes(u64),
    Window(WindowId),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Reading what is running, on a worker; no dialog yet.
    Checking,
    /// The dialog is up and waits for the person.
    Asking,
}

/// The one question Terminal may have open: close this tab, this window, or quit.
#[derive(Debug, Clone, Copy)]
pub struct Ask {
    pub subject: Subject,
    pub stage: Stage,
    /// The check this question is waiting on; an answer from an older one is not this one's.
    pub ticket: u64,
    /// How many shells have something running.
    pub busy: usize,
}

/// The assistant panel: one explanation at a time, and the generation that tells a late answer
/// from a stale one.
#[derive(Debug, Clone, Default)]
pub struct Explaining {
    pub generation: u64,
    pub working: bool,
    pub text: String,
}

pub struct Model {
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// The id the next tab gets.
    pub serial: u64,
    /// Tabs being started on a worker.
    pub spawning: usize,
    /// Shells being ended after a close or a logout, so the end waits for them.
    pub dying: Vec<Arc<Session>>,
    pub rows: u16,
    pub cols: u16,
    pub font_size: i32,
    /// How much of the panes' ground stays, 60 to 100 (`see_through.rs`).
    pub see_through: i64,
    /// The level nobody chose for this window: the one for all windows. Not written down as its own.
    pub see_through_default: Option<i64>,
    /// "Suggestions" in the More menu: the grey suggestion is drawn and its keys work.
    pub suggestions: bool,
    /// How many times the foot has named the key, and stops at `ghost::HINTS`.
    pub hinted: u8,
    /// What the window was last told about the grey suggestion, so a change is drawn and a quiet
    /// shell is not (`ghost::refresh`).
    pub ghosted: Vec<(u64, Option<crate::ghost::Ghost>)>,
    /// This window's renderer gives the compositor alpha (`see_through::backend_has_alpha`).
    pub alpha_now: bool,
    pub notice: String,
    /// The text the window is to put on the clipboard, and how many times it has been asked to:
    /// a copy is a count that moved, so the same words copied twice are copied twice.
    pub copy: (u64, String),
    /// The sentence a copy put on the notice line, so only that one is taken off again.
    pub copied_said: String,
    /// The window's tabs, each holding one to six of the shells in `tabs` (`panes.rs`).
    pub groups: Vec<crate::panes::Group>,
    /// The id the next window tab gets.
    pub next_group: u64,
    /// What the window last said about the room the panes have (`Command::Canvas`).
    pub canvas: Option<crate::panes::Canvas>,
    /// The shells a saved layout asks for, started one after another, and how far along that is.
    pub plan: Vec<crate::saved::Planned>,
    pub planned: usize,
    /// The panes a question about closing several is about: the ones that were checked, so a pane
    /// added while the question is open is never closed unasked.
    pub asked: Vec<u64>,
    /// The pane each Mind last moved to (`focus_pane`) or opened. A Mind's own view of where it
    /// works: it never moves the person's keyboard.
    pub mind_focus: std::collections::HashMap<crate::owner::Owner, u64>,
    /// What the settings file holds, so a save is only made when something moved.
    pub kept: crate::saved::Saved,

    // ── Find ──
    pub query: String,
    pub matches: Vec<usize>,
    pub match_index: usize,
    pub match_row: i32,

    pub explain: Explaining,
    pub ask: Option<Ask>,
    pub next_ticket: u64,

    // ── What the window last showed, so a frame draws only what moved ──
    pub shown: Vec<(u64, u64)>,
    pub signature: Vec<(String, bool, bool)>,
    pub frame_armed: bool,
    pub probe_armed: bool,
    /// A command asked the window to come forward, and how many times.
    pub raises: u64,
    /// The terminal should take the keyboard.
    pub focus: u64,

    // ── The app's life ──
    pub closing: bool,
    pub ending: bool,
    /// The answer the intent being settled is owed, written in the command that settles it.
    pub answer: Value,

    pub hub: Hub,
    /// What was run before, kept on this machine (`history.rs`). Empty in a Mind's copy.
    pub history: crate::history::History,
    /// The tools the suggester knows (`suggest/spec.rs`).
    pub specs: crate::suggest::Specs,
    /// This copy is drawn for a Mind: terminal contents are hidden and nothing is typed.
    pub for_mind: bool,
    /// Whose window this is (#1742): the person's, or one opened for a Mind.
    pub window: crate::window::Window,
    pub mind: Arc<dyn Mind>,
}

impl Model {
    pub fn new(hub: Hub, mind: Arc<dyn Mind>, for_mind: bool) -> Model {
        Model {
            tabs: Vec::new(),
            active: 0,
            serial: 0,
            spawning: 0,
            dying: Vec::new(),
            rows: 24,
            cols: 100,
            font_size: FONT_DEFAULT,
            see_through: crate::see_through::FULL,
            see_through_default: None,
            suggestions: true,
            hinted: 0,
            ghosted: Vec::new(),
            alpha_now: true,
            notice: String::new(),
            copy: (0, String::new()),
            copied_said: String::new(),
            groups: Vec::new(),
            next_group: 0,
            canvas: None,
            plan: Vec::new(),
            planned: 0,
            kept: crate::saved::Saved::default(),
            asked: Vec::new(),
            mind_focus: std::collections::HashMap::new(),
            query: String::new(),
            matches: Vec::new(),
            match_index: 0,
            match_row: -1,
            explain: Explaining::default(),
            ask: None,
            next_ticket: 0,
            shown: Vec::new(),
            signature: Vec::new(),
            frame_armed: false,
            probe_armed: false,
            raises: 0,
            focus: 0,
            closing: false,
            ending: false,
            answer: Value::Null,
            hub,
            history: crate::history::History::none(),
            specs: crate::suggest::Specs::default(),
            for_mind,
            window: crate::window::Window::Person,
            mind,
        }
    }

    /// A saved layout is asked for: its shells are started one after another, the first now.
    /// Whether what this window shows is hidden from the one asking: a Mind's copy is, except
    /// to the Mind whose window it is.
    pub fn masked_from(&self, reader: Option<crate::owner::Owner>) -> bool {
        self.for_mind && !(self.window.owner().is_some() && self.window.owner() == reader)
    }

    pub fn restore(&mut self, saved: crate::saved::Saved) {
        self.see_through = saved.see_through;
        self.suggestions = saved.suggestions;
        self.hinted = saved.hinted;
        self.plan = saved.plan();
        self.kept = saved;
    }

    /// Shells a saved layout still has to start, beyond the one on its way: they count toward the
    /// limit from the first, so nothing opened meanwhile can take their places.
    pub fn reserved(&self) -> usize {
        self.plan.len().saturating_sub(self.planned + 1)
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn session(&self) -> Option<&Arc<Session>> {
        self.tab().map(|t| &t.session)
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Whether a prompt is open or being prepared.
    pub fn asking(&self) -> bool {
        self.ask.is_some_and(|a| a.stage == Stage::Asking)
    }

    /// Whether the app is on its way out, by a close or by a logout.
    pub fn leaving(&self) -> bool {
        self.closing || self.ending
    }

    /// Whether every shell this app started is gone and none is being started.
    pub fn all_ended(&self) -> bool {
        self.spawning == 0
            && self.tabs.iter().all(|t| !t.session.alive())
            && self.dying.iter().all(|s| !s.alive())
    }

    /// The sentence the window's prompt says, its heading and the confirming button's label.
    pub fn dialog(&self) -> (&'static str, String, &'static str) {
        match self.ask {
            Some(Ask { subject: Subject::Window(_), busy, .. }) => {
                ("Close Terminal?", running_in(busy, " Closing it will end them."), "Close Terminal")
            }
            Some(Ask { subject: Subject::Quit, busy, .. }) => {
                ("Quit Terminal?", running_in(busy, " Quitting will end them."), "Quit Terminal")
            }
            Some(Ask { subject: Subject::Panes(..), busy, .. }) => {
                ("Close these panes?", running_in_panes(busy), "Close panes")
            }
            Some(Ask { subject: Subject::Tab(id), busy, .. }) if self.pane_of(id) => (
                "Close this pane?",
                running_in_panes(busy),
                "Close pane",
            ),
            _ => (
                "Close this session?",
                "A process is still running in this tab. Closing it will end that session.".into(),
                "Close session",
            ),
        }
    }
}

fn running_in_panes(busy: usize) -> String {
    if busy == 1 {
        "A process is still running in one pane. Closing it will end that session.".into()
    } else {
        format!("Processes are still running in {busy} panes. Closing them will end those sessions.")
    }
}

fn running_in(busy: usize, then: &str) -> String {
    if busy == 1 {
        format!("A process is still running in one tab.{then}")
    } else {
        format!("Processes are still running in {busy} tabs.{then}")
    }
}

/// The name a tab wears: the folder its shell is in.
pub fn title_of(cwd: &std::path::Path) -> String {
    cwd.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into())
}
