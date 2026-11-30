//! yantrik-y: Y Anywhere (#1459). Press Super+Y and ask about the window in front.
//!
//! labwc owns the gesture. It binds Super+Y to its own `YantrikLocate` action, launches this
//! program itself on a pre-connected socket, offers the window locator to it alone, and answers
//! `focused` only within two seconds of the key, once (packaging/labwc, the locator protocol).
//! Nothing on the control surface can press that key: this program offers no way to look at a
//! window except the person's own keypress, and a Mind calling the shell cannot make one.
//!
//! What it draws are three small surfaces of its own, never inside another program's window:
//! the seed (the Y at rest in the bottom-right corner), one grey line, and the bubble anchored to
//! the window it is about. It never calls a model: the question and the picture go to the shell
//! (`shell.rs`), which owns the Mind turn, and the answer comes back to be drawn.
//!
//! It loads no code or configuration from the person's folder: the environment is cut to what
//! it needs before anything else runs, the interface face is bundled in the theme, the renderer
//! is Slint's software one on `wl_shm`, and there is no GPU backend. Private mode is read from
//! the one file the shell publishes it in, and a file that cannot be read is private mode.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, ModelRc, VecModel};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            channel,
            timer::{TimeoutAction, Timer},
            EventLoop, LoopHandle, RegistrationToken,
        },
        calloop_wayland_source::WaylandSource,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{
            KeyEvent, KeyboardHandler, Keymap, Keysym, Modifiers, RawModifiers, RepeatInfo,
        },
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{Shm, ShmHandler},
};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_buffer, wl_keyboard, wl_output, wl_pointer, wl_region, wl_seat, wl_surface},
    Connection, Dispatch, QueueHandle, WEnum,
};

slint::include_modules!();

mod app;
mod ask;
mod flow;
mod handlers;
mod locator;
mod output;
mod panel;
mod shell;

use flow::{CaptureFailure, Flow, Located, Picture, Step};
use locator::zyantrik_window_locator_v1::{self as zl, ZyantrikWindowLocatorV1};
use panel::{Panel, Placement};

/// The environment this program keeps. Everything else is removed before anything is loaded.
const KEEP: &[&str] = &[
    "WAYLAND_SOCKET",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "YANTRIK_Y_DEBUG",
];
/// The seed's tile, and the bubble's and the line's size, as drawn.
const SEED: u32 = 64;
const BUBBLE: (u32, u32) = (360, 340);
const LINE: (u32, u32) = (300, 44);
/// The grey line stays this long.
const LINE_FOR: Duration = Duration::from_secs(3);
/// A bubble nobody has typed in, clicked or pressed a key for is put away, picture and all.
const IDLE_FOR: Duration = Duration::from_secs(180);
/// A press that is not answered by the compositor in this long is dropped.
const ANSWER_WITHIN: Duration = Duration::from_millis(2_500);
/// The most a picture's side may be: the protocol's own upper bound.
const PICTURE_MOST: u32 = 2_048;

/// Whether `name` stays in the environment.
fn keeps(name: &str) -> bool {
    KEEP.contains(&name)
}

/// Cut the environment to [`KEEP`]. Called first thing, while there is only one thread.
///
/// This runs after the dynamic loader has already read `LD_*`, so it is not what keeps those out:
/// that is safe only because labwc launches the locator with a short environment of its own
/// (#1460), which carries none of them. The cut is the second line, for everything the program
/// reads later (fontconfig, themes, plugins).
fn scrub_environment() {
    let names: Vec<_> = std::env::vars_os().map(|(k, _)| k).collect();
    for name in names {
        if !name.to_str().is_some_and(keeps) {
            // Safety: single-threaded at this point; nothing else reads the environment yet.
            unsafe { std::env::remove_var(&name) };
        }
    }
}

/// What fontconfig is told to read: no directories, no cache. The faces are bundled in the theme
/// and handed to Slint from memory, so no font is looked for anywhere, the person's folder included.
const FONT_CONFIG: &str =
    "<?xml version=\"1.0\"?>\n<fontconfig>\n<cachedir>/nonexistent</cachedir>\n</fontconfig>\n";

/// Give fontconfig that configuration as a 0600 file of ours in `XDG_RUNTIME_DIR` (a memory file
/// does not work: fontconfig resolves `/proc/self/fd/N` to `/memfd:...`, which it cannot open).
/// Nothing is read from `HOME`, `XDG_CONFIG_HOME` or the like: the environment was cut already.
/// Called once, before Slint starts; logs one line when the file cannot be made or read back.
fn own_font_config() {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else {
        info(format_args!(
            "fontconfig: no runtime directory, its default configuration may load"
        ));
        return;
    };
    let path = dir.join("yantrik-y-fonts.conf");
    let _ = std::fs::remove_file(&path);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .and_then(|mut f| f.write_all(FONT_CONFIG.as_bytes()));
    // Read back the way fontconfig will, by path: that is the check that it can be opened.
    if written.is_ok() && std::fs::read_to_string(&path).is_ok_and(|t| t == FONT_CONFIG) {
        // Safety: single-threaded at this point.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &path) };
        FONT_FILE.set(path).ok();
        info(format_args!("fontconfig: own configuration in place"));
    } else {
        info(format_args!(
            "fontconfig: could not write its configuration, the default may load"
        ));
    }
}

/// The font configuration file, to remove at exit.
static FONT_FILE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Remove the font configuration file at exit (a start that finds an old one replaces it).
fn drop_font_config() {
    if let Some(p) = FONT_FILE.get() {
        let _ = std::fs::remove_file(p);
    }
}

/// One line for the OS log (labwc keeps this program's stderr there). Never a title, a question or
/// an answer: ids, sizes and decisions only.
fn info(what: std::fmt::Arguments) {
    eprintln!("yantrik-y: {what}");
}

fn debug(what: std::fmt::Arguments) {
    if std::env::var_os("YANTRIK_Y_DEBUG").is_some() {
        eprintln!("yantrik-y: {what}");
    }
}

/// What the bubble's callbacks ask for; run after the event that raised them has been given to Slint.
enum Ui {
    Close,
    Submit,
    Chip(usize),
}

/// The bubble: its surface, the window it is about, and what is typed and answered.
struct Bubble {
    panel: Panel,
    located: Located,
    /// In memory for this bubble only: written to a file when a question goes, never kept on disk.
    picture: Option<Picture>,
    typed: String,
    answer: String,
    note: String,
    busy: bool,
    chips: [&'static str; 3],
}

struct App {
    qh: QueueHandle<App>,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    outputs: OutputState,
    registry: RegistryState,
    seats: SeatState,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    locator: ZyantrikWindowLocatorV1,
    conn: Connection,
    flow: Flow,
    /// The serial of the press in progress, for its timeout.
    press: u32,
    loop_handle: LoopHandle<'static, App>,
    seed: Option<Panel>,
    line: Option<Panel>,
    line_gen: u64,
    bubble: Option<Bubble>,
    /// When the bubble last had input; the one idle timer reads it.
    last_input: Instant,
    /// The bubble's one idle timer, while a bubble is open.
    idle_timer: Option<RegistrationToken>,
    windows: [Rc<MinimalSoftwareWindow>; 3],
    /// Kept alive: its window is the seed's.
    _seed_view: SeedView,
    line_view: NoticeView,
    bubble_view: BubbleView,
    events: Rc<RefCell<VecDeque<Ui>>>,
    /// The generation of the ask wanted now; a worker with another is stale and stops.
    wanted: Arc<AtomicU64>,
    tx: channel::Sender<ask::Msg>,
    runtime: Option<std::path::PathBuf>,
}

fn main() {
    scrub_environment();
    own_font_config();
    let windows: [Rc<MinimalSoftwareWindow>; 3] =
        std::array::from_fn(|_| MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer));
    slint::platform::set_platform(Box::new(panel::Windows(RefCell::new(
        windows.iter().cloned().collect(),
    ))))
    .expect("one platform");
    // Made in the order the windows were queued.
    let seed_view = SeedView::new().expect("the seed");
    let line_view = NoticeView::new().expect("the line");
    let bubble_view = BubbleView::new().expect("the bubble");
    for shown in [seed_view.show(), line_view.show(), bubble_view.show()] {
        shown.ok();
    }

    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("yantrik-y: no Wayland display");
        std::process::exit(1);
    };
    let Ok((globals, queue)) = registry_queue_init::<App>(&conn) else {
        std::process::exit(1)
    };
    let qh = queue.handle();
    let Ok(locator) = globals.bind::<ZyantrikWindowLocatorV1, _, _>(&qh, 1..=1, ()) else {
        // Not launched by labwc as its locator (or an unpatched labwc): nothing to do.
        eprintln!("yantrik-y: labwc does not offer the window locator to this client");
        std::process::exit(0);
    };
    let runtime = shell::runtime_dir().ok();
    if let Some(dir) = &runtime {
        // A file an earlier run left, before the shell could remove it.
        shell::sweep(dir);
    }
    let mut event_loop: EventLoop<App> = EventLoop::try_new().expect("an event loop");
    let (tx, rx) = channel::channel::<ask::Msg>();
    event_loop
        .handle()
        .insert_source(rx, |event, _, app| {
            if let channel::Event::Msg(msg) = event {
                app.on_msg(msg);
            }
        })
        .expect("the ask channel");
    let events = Rc::new(RefCell::new(VecDeque::new()));
    {
        let q = events.clone();
        bubble_view.on_close(move || q.borrow_mut().push_back(Ui::Close));
        let q = events.clone();
        bubble_view.on_submit(move || q.borrow_mut().push_back(Ui::Submit));
        let q = events.clone();
        bubble_view.on_suggestion(move |i| q.borrow_mut().push_back(Ui::Chip(i.max(0) as usize)));
    }
    let mut app = App {
        qh: qh.clone(),
        compositor: CompositorState::bind(&globals, &qh).expect("wl_compositor"),
        layer_shell: LayerShell::bind(&globals, &qh).expect("zwlr_layer_shell_v1"),
        shm: Shm::bind(&globals, &qh).expect("wl_shm"),
        outputs: OutputState::new(&globals, &qh),
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        keyboard: None,
        pointer: None,
        locator,
        conn: conn.clone(),
        flow: Flow::default(),
        press: 0,
        loop_handle: event_loop.handle(),
        seed: None,
        line: None,
        line_gen: 0,
        bubble: None,
        windows: windows.clone(),
        _seed_view: seed_view,
        line_view,
        bubble_view,
        events,
        last_input: Instant::now(),
        idle_timer: None,
        wanted: Arc::new(AtomicU64::new(0)),
        tx,
        runtime,
    };
    // The seed rests in the bottom-right corner from the start. On the top layer: the shell's
    // desktop is an ordinary full-screen window, which covers the bottom layer.
    app.seed = Some(Panel::new(
        &app.compositor,
        &app.layer_shell,
        &qh,
        windows[0].clone(),
        None,
        &Placement {
            namespace: "yantrik-y-seed",
            layer: Layer::Top,
            anchor: Anchor::BOTTOM | Anchor::RIGHT,
            margin: (0, 0, 0, 0),
            size: (SEED, SEED),
            keyboard: KeyboardInteractivity::None,
            takes_pointer: true,
        },
    ));
    WaylandSource::new(conn, queue)
        .insert(event_loop.handle())
        .expect("the Wayland source");
    loop {
        if event_loop
            .dispatch(Duration::from_secs(1), &mut app)
            .is_err()
        {
            // labwc went away: so do we. It launches a new one when it needs one.
            drop_font_config();
            std::process::exit(0);
        }
    }
}
