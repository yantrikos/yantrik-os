//! What Images is: the model every command changes and every render reads, and the commands.

use std::path::PathBuf;
use std::sync::Arc;

use yantrik_app::mind::{AskError, Mind};
use yantrik_app::rail::{Rail, RailCommand};
use yantrik_image_core::{Gallery, ImageInfo};

use crate::library::{Library, Places};
use crate::orient::Orientation;
use crate::open::Loaded;
use crate::picture::{Picture, Pixels};

/// The parts of the model `render` redraws by name.
///
/// Every command names what it changed, and none redraws everything: two of these parts act
/// rather than draw (`PART_FIT` takes the window out of a zoom, `PART_RAISE` brings it
/// forward), so a redraw of every part would be a press nobody made. `PART_NOTHING` is what a
/// command that changed nothing on screen says.
pub const PART_NOTHING: &str = "nothing";
/// The picture's pixels.
pub const PART_PICTURE: &str = "picture";
/// The name, the counter, the notice and what the file says.
pub const PART_SHOWN: &str = "shown";
/// How the picture lies: the toolbar's lit buttons and the corner badge.
pub const PART_ORIENTATION: &str = "orientation";
/// The info panel, as the app was asked to set it.
pub const PART_VIEW: &str = "view";
/// Fit or fill, and out of a zoom of the person's own.
pub const PART_FIT: &str = "fit";
/// The Describe panel.
pub const PART_AI: &str = "ai";
/// The window brought forward.
pub const PART_RAISE: &str = "raise";
/// Which of the wall and the viewer the window shows.
pub const PART_MODE: &str = "mode";
/// The wall's count, status and what the library is doing.
pub const PART_LIBRARY: &str = "library";
/// The wall's rows, and what an answer says about them.
pub const PART_ROWS: &str = "rows";
/// The back of the chosen picture.
pub const PART_BACK: &str = "back";
/// Where the wall should scroll to.
pub const PART_SCROLL: &str = "scroll";
/// The month in view, on the river.
pub const PART_HERE: &str = "here";

/// Why a view control is off: nothing is on screen to zoom, turn, describe or read the facts of.
/// The window's buttons say it on hover (`no-picture` in image_viewer.slint) and the control
/// surface refuses with it, so a person and a mind are told the same thing.
pub const NO_PICTURE: &str = "Open a picture first";

/// What the window says when it was given no picture.
pub const NOTHING_OPEN: &str = "Open a picture from Files to see it here.";

/// The picture on screen, as its last load finished: the screen changes all at once when a
/// load lands, never half-way through one.
#[derive(Debug, Clone)]
pub struct Shown {
    /// The file, if one was chosen.
    pub path: Option<PathBuf>,
    /// Its name, as the header and `describe` say it.
    pub name: String,
    /// "3 / 12", from the folder as it was when the picture landed.
    pub counter: String,
    /// Why there is no picture, when there is none.
    pub notice: String,
    pub info: ImageInfo,
    /// As loaded; `None` when nothing is open or the file would not load.
    pub picture: Option<Picture>,
    /// How the view has turned it. The file is never touched.
    pub orientation: Orientation,
    /// The last turned pixels that came back, and the orientation they were turned to. Drawn
    /// while the view is turned; a newer turn replaces them when it lands.
    pub turned: Option<(Orientation, Pixels)>,
}

impl Default for Shown {
    fn default() -> Shown {
        Shown {
            path: None,
            name: String::new(),
            counter: String::new(),
            notice: NOTHING_OPEN.into(),
            info: ImageInfo::default(),
            picture: None,
            orientation: Orientation::default(),
            turned: None,
        }
    }
}

impl Shown {
    /// A picture is on screen: nothing opened and a file that would not load both leave none.
    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }
}

/// How the person is looking at the picture: kept by the screen itself, told to the app
/// whenever it changes (`view-changed` in ui/app.slint).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewState {
    /// The whole picture in the window (contain), or the window filled (cover).
    pub fit_contain: bool,
    /// Zoomed or panned to a size of the person's own.
    pub zoomed: bool,
    pub info_open: bool,
    pub slideshow_active: bool,
    pub slideshow_paused: bool,
}

impl Default for ViewState {
    fn default() -> ViewState {
        ViewState {
            fit_contain: true,
            zoomed: false,
            info_open: false,
            slideshow_active: false,
            slideshow_paused: false,
        }
    }
}

/// The Describe panel: the one ask of the companion this window makes.
#[derive(Debug, Clone, Default)]
pub struct Ai {
    pub working: bool,
    pub response: String,
}

/// Whether an agent may be shown a picture: the verdict of `home_paths::may_read_file`, read
/// off the UI thread when the picture was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub path: PathBuf,
    pub shown_to_agents: Result<(), String>,
}

/// What `show`, `next` and `previous` answered, kept for the reply: the command that ran under
/// the call knows whether an agent asked, and the reply is read from the model right after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub showing: String,
    pub position: Option<usize>,
    /// The picture is one this caller is not shown.
    pub hidden: bool,
}

pub struct Model {
    /// The pictures in the folder of the one opened, and which of them is current. Moves at
    /// once; the screen follows when the current one has loaded.
    pub gallery: Gallery,
    pub shown: Shown,
    /// Every load is numbered; only the newest one's result is shown, so a slow large picture
    /// cannot land over a newer one.
    pub load: u64,
    /// Every picture put on screen is numbered; a turn made for an earlier one is not drawn.
    pub screen: u64,
    /// Whether an agent may be shown the gallery's current picture; `None` while it loads.
    pub verdict: Option<Verdict>,
    pub view: ViewState,
    pub ai: Ai,
    pub answer: Answer,
    /// How many times the window has been asked forward.
    pub raises: u64,
    /// The first launch has been applied; a later one was handed over by a second copy.
    pub launched: bool,
    pub rail: Rail,
    pub mind: Arc<dyn Mind>,
    /// The library: the wall of every picture (library.rs).
    pub library: Library,
    /// When the river's month in view was last set, so it is set at most ten times a second.
    pub here_set: Option<std::time::Instant>,
}

impl Model {
    pub fn new(mind: Arc<dyn Mind>) -> Model {
        Model {
            gallery: Gallery::empty(),
            shown: Shown::default(),
            load: 0,
            screen: 0,
            verdict: None,
            view: ViewState::default(),
            ai: Ai::default(),
            answer: Answer::default(),
            raises: 0,
            launched: false,
            rail: Rail::new(mind.clone()),
            mind,
            library: Library::default(),
            here_set: None,
        }
    }

    /// With the library's files and folders (the app's own, at its start).
    pub fn with_library(mut self, places: Option<Places>) -> Model {
        self.library.places = places;
        self
    }
}

/// One of the toolbar's four turn buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
}

impl Turn {
    pub fn change(self) -> fn(Orientation) -> Orientation {
        match self {
            Turn::RotateLeft => Orientation::rotate_left,
            Turn::RotateRight => Orientation::rotate_right,
            Turn::FlipHorizontal => Orientation::flip_horizontal,
            Turn::FlipVertical => Orientation::flip_vertical,
        }
    }
}

/// What the `rotate` and `flip` actions name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnVerb {
    Rotate,
    Flip,
}

/// How a picture came to be opened, which decides what a missing file means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAs {
    /// The command line the app was started with: a missing file is still named on screen.
    FirstLaunch,
    /// The `open` action, or a launch handed over by a second copy: a missing file is refused
    /// by name and the window is left as it was.
    Asked,
}

#[derive(Debug, Clone)]
pub enum Command {
    /// The next picture in the folder, wrapping at the end.
    Next,
    /// The previous picture, wrapping at the start.
    Previous,
    /// Open this file, and the folder it is in.
    Open { path: PathBuf, how: OpenAs },
    /// What a launch asked to open (`Event::Launch`): the first one's, or one handed over.
    Launch(Vec<PathBuf>),
    /// An open finished: the folder and the picture, or why there are none.
    Opened {
        load: u64,
        outcome: Result<(Gallery, Loaded), String>,
    },
    /// A picture of the folder finished loading.
    Loaded { load: u64, loaded: Loaded },
    /// A toolbar button turned or mirrored the picture.
    Turn(Turn),
    /// The `rotate` or `flip` action, with the direction as it was given.
    TurnNamed { verb: TurnVerb, direction: String },
    /// Turned pixels came back.
    Turned {
        screen: u64,
        orientation: Orientation,
        /// `None`: the picture's pixels could not be read.
        pixels: Option<Pixels>,
    },
    /// The `fit` action: the fit button's own step.
    Fit,
    /// The `toggle_info` action.
    ToggleInfo,
    /// The window's view state, as it shows it now.
    ViewSeen(ViewState),
    /// The Describe button.
    AskDescribe,
    /// The companion answered, about the picture of this name.
    Described {
        name: String,
        outcome: Result<String, AskError>,
    },
    /// The Describe panel closed.
    DismissAi,
    /// The `show` action: the window forward.
    Show,
    Rail(RailCommand),
    // ── The library ──
    /// The wall: the `library` action and the viewer's "Library" button.
    LibraryOn,
    /// The index as it was left, or the folders as just listed.
    Listed {
        run: u64,
        /// `Ok((pictures, listing was cut at the cap, this is the folders' listing))`.
        outcome: Result<(Vec<yantrik_photos::Picture>, bool), String>,
        fresh: bool,
    },
    /// The wall's width or the density changed (the last value asked is the one laid out).
    Layout { width: f32, density: i32 },
    /// The layout, once the last width and density asked have settled (see `Layout`).
    Relayout,
    /// `select`: that picture is the chosen one. The inspector is not touched.
    Select(u64),
    /// A tile was pressed: that picture is chosen at once; its details open after the double-click
    /// interval (`Inspect`), so a second press of a double-click lands on the same tile.
    Choose(u64),
    /// A tile was pressed where opening the details cannot move anything (they are open, or lie
    /// clear of the tile): chosen, and the details open at once.
    ChooseNow(u64),
    /// The double-click interval passed after `Choose`: the details open if that picture is still
    /// the chosen one.
    Inspect(u64),
    /// The inspector's Close, or Escape: the details close; the chosen picture and the wall's
    /// place stay.
    CloseInspector,
    /// How tall the wall's window onto the pictures is (the layout keeps its place by it).
    Viewport(f32),
    /// `select` by path.
    SelectPath(PathBuf),
    /// The chosen picture's preview and whether an agent may be shown it.
    Previewed {
        id: u64,
        pixels: Option<Pixels>,
        verdict: Result<(), String>,
        /// The words read in it, as the index has them (`None`: not read yet).
        words: Option<String>,
    },
    /// How many pictures wait to have their words read; the reading starts from here.
    Counted { run: u64, unread: usize },
    /// The time came to read the next picture's words.
    ReadNext { run: u64 },
    /// One step of the reading: a picture's words kept, or why none were.
    WordsRead { run: u64, step: crate::library::work::Reading },
    /// The pictures that have each word of a question in their own words (one set per word).
    WordHits { terms: Vec<String>, sets: Vec<std::collections::HashSet<u64>> },
    /// The window is closing, or the app is ending: the text reader is stopped first.
    Closing(Option<yantrik_app::app::WindowId>),
    /// A tile was opened: that picture in the viewer, with its folder as the gallery.
    OpenTile(u64),
    /// A question typed, or `search`.
    Ask(String),
    ClearAsk,
    /// A month on the river was pressed ("2026-12").
    Jump(String),
    /// The wall scrolled to this many pixels from its top.
    Scrolled(f32),
    ShowInFolder(u64),
}
