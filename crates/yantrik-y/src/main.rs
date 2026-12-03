//! yantrik-y: Y Anywhere (#1459). Press Super+Y and ask about the window in front.
//!
//! labwc owns the gesture. It binds Super+Y to its own `YantrikLocate` action, launches this
//! program itself on a pre-connected socket, offers the window locator to it alone, and answers
//! `focused` only within two seconds of the key, once (packaging/labwc, the locator protocol).
//! Nothing on the control surface can press that key: this program offers no way to look at a
//! window except the person's own keypress, and a Mind calling the shell cannot make one.
//!
//! The Y can also be dragged onto a window (phase 3, `drag.rs`, `gesture.rs`): the seed is pressed,
//! a transparent overlay of ours is up for as long as the button is held, and the drop takes the
//! same path as the key.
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
        wlr_layer::{LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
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

mod answer;
mod app;
mod ask;
#[cfg(test)]
mod bubble_tests;
mod drag;
mod flow;
mod fonts;
mod gesture;
mod handlers;
mod keys;
mod links;
mod locator;
mod motion;
mod names;
mod output;
mod panel;
mod picture;
mod refusal;
mod scope;
mod shell;

use flow::{CaptureFailure, Flow, Located, Picture, Step};
use locator::zyantrik_window_locator_v1::{self as zl, ZyantrikWindowLocatorV1};
use panel::Panel;
use picture::read_picture;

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
    /// Enter, with the words the input held.
    Submit(String),
    Chip(usize),
}

/// The bubble: its surface, the window it is about, and what is answered.
struct Bubble {
    panel: Panel,
    located: Located,
    /// In memory for this bubble only: written to a file when a question goes, never kept on disk.
    picture: Option<Picture>,
    /// How the person asked.
    gesture: flow::Gesture,
    /// What the window is called in the scope line (`names.rs`), looked up once.
    name: String,
    answer: String,
    /// Where the surface is and how tall it is wanted (it grows with the answer).
    fit: answer::Fit,
    note: String,
    busy: bool,
    /// What the shell read of the window for the ask in flight: until it says, only the title.
    sees: flow::Sees,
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
    /// The client pid the compositor reported for a window id (`client` comes before `window`).
    client_pid: (u32, i32),
    conn: Connection,
    flow: Flow,
    /// The serial of the press in progress, for its timeout.
    press: u32,
    loop_handle: LoopHandle<'static, App>,
    seed: Option<Panel>,
    line: Option<Panel>,
    line_gen: u64,
    /// A refusal that came during a drag or landing: its line is shown after the landing.
    pending_line: Option<&'static str>,
    bubble: Option<Bubble>,
    /// When the bubble last had input; the one idle timer reads it.
    last_input: Instant,
    /// The bubble's one idle timer, while a bubble is open.
    idle_timer: Option<RegistrationToken>,
    /// The drag: its overlay while the button is held, and what it has asked.
    drag: drag::Held<Panel>,
    drag_gen: u64,
    drag_cursor: (i32, i32),
    /// When the seed lost the pointer during a held drag.
    drag_left: Option<Instant>,
    geo: gesture::DragGeo,
    /// The output the seed is on, once the compositor has said.
    seed_output: Option<wl_output::WlOutput>,
    landing: Option<gesture::Landing>,
    land_gen: u64,
    /// The seed, the line, the bubble, the drag's overlay and the landing.
    windows: [Rc<MinimalSoftwareWindow>; 5],
    drag_view: DragView,
    land_view: LandView,
    /// Kept alive: its window is the seed's.
    _seed_view: SeedView,
    line_view: NoticeView,
    bubble_view: BubbleView,
    /// The modifiers the compositor last said are held.
    mods: keys::Mods,
    events: Rc<RefCell<VecDeque<Ui>>>,
    /// The generation of the ask wanted now; a worker with another is stale and stops.
    wanted: Arc<AtomicU64>,
    tx: channel::Sender<ask::Msg>,
    runtime: Option<std::path::PathBuf>,
}

fn main() {
    // No core file: a crash must not leave screen pictures on disk. Deliberately not
    // prctl(PR_SET_DUMPABLE, 0): a non-dumpable process's /proc/<pid>/exe is not readable by the
    // shell, so `owner::is_the_installed_helper` could not identify this helper and every ask
    // would be refused.
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit reads one initialized struct and touches no memory of ours.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &no_core) } != 0 {
        info(format_args!("could not turn core files off"));
    }
    scrub_environment();
    fonts::prepare();
    let windows: [Rc<MinimalSoftwareWindow>; 5] =
        std::array::from_fn(|_| MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer));
    slint::platform::set_platform(Box::new(panel::Windows(RefCell::new(
        windows.iter().cloned().collect(),
    ))))
    .expect("one platform");
    // Made in the order the windows were queued.
    let seed_view = SeedView::new().expect("the seed");
    let line_view = NoticeView::new().expect("the line");
    let bubble_view = BubbleView::new().expect("the bubble");
    let drag_view = DragView::new().expect("the drag's overlay");
    let land_view = LandView::new().expect("the landing");
    for shown in [
        seed_view.show(),
        line_view.show(),
        bubble_view.show(),
        drag_view.show(),
        land_view.show(),
    ] {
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
    let Ok(locator) = globals.bind::<ZyantrikWindowLocatorV1, _, _>(&qh, 1..=3, ()) else {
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
        links::wire(&bubble_view, links::open_by_the_shell);
        let q = events.clone();
        bubble_view.on_close(move || q.borrow_mut().push_back(Ui::Close));
        let q = events.clone();
        bubble_view.on_submit(move |words| q.borrow_mut().push_back(Ui::Submit(words.to_string())));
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
        client_pid: (0, 0),
        conn: conn.clone(),
        flow: Flow::default(),
        press: 0,
        loop_handle: event_loop.handle(),
        seed: None,
        line: None,
        line_gen: 0,
        pending_line: None,
        bubble: None,
        drag: drag::Held::default(),
        drag_gen: 0,
        drag_cursor: (0, 0),
        drag_left: None,
        geo: Default::default(),
        seed_output: None,
        landing: None,
        land_gen: 0,
        windows: windows.clone(),
        drag_view,
        land_view,
        _seed_view: seed_view,
        line_view,
        bubble_view,
        mods: keys::Mods::default(),
        events,
        last_input: Instant::now(),
        idle_timer: None,
        wanted: Arc::new(AtomicU64::new(0)),
        tx,
        runtime,
    };
    // The seed rests in the bottom-right corner from the start. On the overlay layer: the shell's
    // desktop is kept always on top, which labwc draws above the top layer.
    app.seed = Some(Panel::new(
        &app.compositor,
        &app.layer_shell,
        &qh,
        windows[0].clone(),
        None,
        &panel::seed_placement(SEED),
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
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_helper_is_not_made_non_dumpable() {
        // Non-dumpable hides /proc/<pid>/exe from the shell's caller check.
        let src = include_str!("main.rs");
        let call = ["PR_SET", "DUMPABLE"].join("_");
        let setting = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .any(|l| l.contains(&call));
        assert!(!setting, "main.rs must not call prctl with {call}");
    }
}
