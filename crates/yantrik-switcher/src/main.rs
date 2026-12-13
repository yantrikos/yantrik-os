//! yantrik-switcher — Alt+Tab, drawn (#867).
//!
//! labwc owns the window switcher session: the Alt+Tab chord, the order, the selection and the
//! commit when Alt comes up (packaging/labwc, `zlabwc_window_switcher_renderer_v1`). labwc
//! launches this program itself on a pre-connected socket and offers the protocol to it alone.
//! This only draws the session and, for a typed letter, asks labwc to move the selection.
//! It never takes the keyboard or the pointer, and it can neither focus nor raise a window.
//!
//! A session goes: `session_start`, the windows, `windows_done`, then `selected` as Tab moves,
//! then `ended`. The stack is drawn only if the session is still open `SHOW_AFTER` later, so a
//! quick Alt+Tab switches back with nothing drawn at all. The session is acked when the stack
//! goes up, and one too old to ack inside labwc's wait is left to labwc's own OSD, so a slow
//! first frame no longer puts both on the screen. handover.rs says what that gives up and the
//! one case still open (#1193).
//!
//! Pictures (protocol version 2): each card shows its window as labwc last drew it. They are
//! asked for when the list arrives, and the front card's again every `LIVE_EVERY` while the
//! stack is up and still, so it is a live picture. A card is its picture, in the window's own
//! shape; one with no picture yet (labwc too old, nothing drawn, or still on its way) shows the
//! app's icon and name.

use std::collections::HashMap;
use std::io::Read;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            EventLoop, LoopHandle,
        },
        calloop_wayland_source::WaylandSource,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{raw::RawPool, Shm, ShmHandler},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_buffer, wl_output, wl_region, wl_shm, wl_surface},
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
};

slint::include_modules!();

mod handover;
mod model;

/// Bindings for labwc's protocol, generated from the one copy of its XML in packaging/labwc.
#[allow(dead_code, unused_imports, non_upper_case_globals, non_camel_case_types, clippy::all)]
mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../packaging/labwc/labwc-window-switcher-renderer-unstable-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("../../packaging/labwc/labwc-window-switcher-renderer-unstable-v1.xml");
}

use handover::{Handover, SHOW_AFTER};
use protocol::zlabwc_window_switcher_renderer_v1::{self as zr, ZlabwcWindowSwitcherRendererV1};

/// Most a person types into the jump box.
const MOST_TYPED: usize = 24;
/// The frame the design was drawn in; the output is scaled from it.
const DESIGN: (f32, f32) = (1280.0, 800.0);
/// The rail's marker moves to a new window's time in the time the caption takes to change, so the
/// two arrive together.
const MARKER_GLIDE: f32 = CAPTION_OUT + CAPTION_IN;
/// The caption fades out in this long, changes, and fades in again in CAPTION_IN.
const CAPTION_OUT: f32 = 0.07;
const CAPTION_IN: f32 = 0.11;

/// How quickly a card follows its place (the spring's natural frequency, radians a second).
/// Critically damped: it arrives without overshoot in about 4 / STIFFNESS seconds, and a new
/// target mid-way only bends its path, so held Tab streams the cards one after another.
const STIFFNESS: f32 = 15.0;
/// How long a card that re-enters at the back of the stack takes to fade in.
const APPEAR: f32 = 0.24;
/// A frame while cards glide (about 60 a second).
const FRAME: Duration = Duration::from_millis(16);
/// While cards glide, frames are drawn at this fraction of the output's size and the compositor
/// scales them up (wp_viewporter): motion hides the softness, and a quarter of the pixels is
/// what lets the software renderer keep FRAME. The frame they land on is drawn at full size.
const GLIDE_SCALE: u32 = 2;
/// How often the front card's picture is asked for again while the stack is up and still
/// (never while cards move: the compositor's time goes to the motion then).
const LIVE_EVERY: Duration = Duration::from_millis(500);
/// The picture size asked for until the overlay's size is known: the front card's slot at the
/// design size. After that it is the front slot in output pixels. labwc keeps the window's aspect
/// ratio inside it, and the front card is drawn at the size it sends, so it is drawn 1:1.
const PICTURE: (u32, u32) = (640, 400);
/// The largest overlay drawn, each side (8K): a bigger configure is taken as the design size.
const OUTPUT_MOST: u32 = 7680;
/// The largest picture labwc sends (its THUMB_MAX), so a bad size is refused before it is read.
const PICTURE_MOST: u32 = 1024;

const FLAG_CURRENT: u32 = 1;
const FLAG_MINIMIZED: u32 = 2;
const FLAG_FOCUSED: u32 = 4;

/// `YANTRIK_SWITCHER_DEBUG=1`: say each step of a session on stderr (labwc's log).
fn debug(what: std::fmt::Arguments) {
    if std::env::var_os("YANTRIK_SWITCHER_DEBUG").is_some() {
        eprintln!("yantrik-switcher: {what}");
    }
}

/// One pixel as the compositor takes it: wl_shm ARGB8888, little-endian (B, G, R, A),
/// premultiplied. Slint paints straight into the shared buffer in this order, so a frame needs no
/// second pass to reorder its bytes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Bgra {
    b: u8,
    g: u8,
    r: u8,
    a: u8,
}

impl TargetPixel for Bgra {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let k = (u8::MAX - c.alpha) as u16;
        self.r = (self.r as u16 * k / 255) as u8 + c.red;
        self.g = (self.g as u16 * k / 255) as u8 + c.green;
        self.b = (self.b as u16 * k / 255) as u8 + c.blue;
        self.a = (self.a as u16 + c.alpha as u16 - (self.a as u16 * c.alpha as u16) / 255) as u8;
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Bgra { b, g, r, a: 255 }
    }
    fn background() -> Self {
        Bgra::default()
    }
}

/// One of the two shared buffers frames alternate between. Slint repaints only what changed
/// since the buffer was last drawn (SwappedBuffers), and a buffer is drawn into again only once
/// the compositor has let go of it.
struct Frame {
    pool: RawPool,
    buffer: wl_buffer::WlBuffer,
    busy: bool,
}

/// The two buffers of one size; frames at full size and while gliding each have their own.
#[derive(Default)]
struct Frames {
    size: (u32, u32),
    frames: Vec<Frame>,
    next: usize,
}

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

/// One switcher session, as labwc tells it.
struct Session {
    id: u32,
    windows: Vec<model::Window>,
    incoming: Vec<model::Window>,
    collecting: bool,
    selected: Option<u32>,
    scheduled: bool,
    shown: bool,
    typed: String,
    started: std::time::Instant,
    /// Pictures by window id, as labwc last sent them this session, with their size.
    pictures: HashMap<u32, (Image, (u32, u32))>,
    live: bool,
    /// Each card as drawn: where it is, how fast it is going and where it is going (depths).
    springs: HashMap<u32, model::Spring>,
    /// The frame loop is running: cards are moving.
    animating: bool,
    /// The rail's selected marker, its x in design pixels.
    marker: model::Tween,
    /// The local minute of the day (0..1440) the list was sampled at: every window's time of day
    /// is this less how long ago labwc says it was focused.
    now: f32,
    /// Pictures scaled to a card's size at rest, by window id and size: a card behind is then
    /// blitted 1:1 instead of being resampled by every frame. Dropped with the picture.
    scaled: HashMap<(u32, u32, u32), Image>,
    /// A coalesced draw is queued (`App::coalesce`).
    draw_queued: bool,
    /// The window whose caption is fading out, and how long since the selection changed.
    caption_was: Option<u32>,
    caption_t: f32,
}

impl Session {
    fn new(id: u32, now: f32) -> Session {
        Session { now, scaled: HashMap::new(), draw_queued: false, id, windows: Vec::new(), incoming: Vec::new(), collecting: false, selected: None, scheduled: false, shown: false, typed: String::new(), started: std::time::Instant::now(), pictures: HashMap::new(), live: false, springs: HashMap::new(), animating: false, marker: model::Tween::at(model::rail_x(now), MARKER_GLIDE), caption_was: None, caption_t: f32::MAX }
    }

    fn selected_index(&self) -> usize {
        self.selected.and_then(|id| self.windows.iter().position(|w| w.id == id)).unwrap_or(0)
    }

    /// Each window's depth as it is drawn now, and how visible it is (1, or less while it
    /// fades in at the back).
    fn drawn(&self) -> Vec<(f32, f32)> {
        let (n, sel) = (self.windows.len(), self.selected_index());
        self.windows
            .iter()
            .enumerate()
            .map(|(i, w)| match self.springs.get(&w.id) {
                Some(sp) => (sp.pos, sp.appear),
                None => (model::depth(i, sel, n) as f32, 1.0),
            })
            .collect()
    }

    /// The list (again): every card starts where it belongs, a card already on screen stays
    /// where it is drawn and moves on from there.
    fn place_springs(&mut self) {
        let (n, sel) = (self.windows.len(), self.selected_index());
        let mut springs = HashMap::new();
        for (i, w) in self.windows.iter().enumerate() {
            let target = model::depth(i, sel, n) as f32;
            let mut sp = self.springs.get(&w.id).copied().unwrap_or(model::Spring::at(target));
            sp.target = target;
            springs.insert(w.id, sp);
        }
        self.springs = springs;
        if let Some(x) = self.rail_x(sel) {
            self.marker = model::Tween::at(x, MARKER_GLIDE);
        }
    }

    /// Where window `i` is on the rail (design x): None when its time is not known.
    fn rail_x(&self, i: usize) -> Option<f32> {
        self.windows.get(i).and_then(|w| model::rail_point(model::last_active(w.idle_ms, self.now)))
    }

    /// Nothing left to move: every card at its place, the marker at its time, the caption in.
    fn still(&self) -> bool {
        self.springs.values().all(|sp| sp.settled()) && self.marker.done() && self.caption_t >= CAPTION_OUT + CAPTION_IN
    }

    /// Move the selection. Every card's target moves; the card that goes from the front to the
    /// back of the list leaves forward, past the viewer, and comes back in at the back; the one
    /// coming from the back to the front arrives from in front.
    fn select(&mut self, id: u32) {
        let old = self.selected_index();
        let was = self.selected;
        self.selected = Some(id);
        let (n, sel) = (self.windows.len(), self.selected_index());
        if n == 0 {
            return;
        }
        let animate = self.shown;
        // A window with no known time leaves the marker where it is (it is not drawn for it).
        let to = self.rail_x(sel).unwrap_or(self.marker.value());
        if animate {
            self.marker.retarget(to);
            if was != Some(id) {
                // Fading out already: the one going keeps fading; otherwise the old one starts to.
                if self.caption_t >= CAPTION_OUT {
                    self.caption_was = was;
                    self.caption_t = 0.0;
                }
            }
        } else {
            self.marker = model::Tween::at(to, MARKER_GLIDE);
        }
        // One step either way (Tab, Shift+Tab) goes round the end of the list: the front card
        // leaves past the viewer, or the back one arrives from in front. A jump (a typed name) is
        // one direct move, every card gliding straight to its new place, none of them see-through.
        let step = (sel + n - old) % n;
        let round = step == 1 || step + 1 == n;
        for (i, w) in self.windows.iter().enumerate() {
            let target = model::depth(i, sel, n) as f32;
            let was = model::depth(i, old, n) as f32;
            let sp = self.springs.entry(w.id).or_insert(model::Spring::at(was));
            if !animate {
                *sp = model::Spring::at(target);
                continue;
            }
            if round {
                sp.retarget(target, n);
            } else {
                sp.glide_to(target);
            }
        }
    }
}

struct App {
    qh: QueueHandle<App>,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    outputs: OutputState,
    registry: RegistryState,
    renderer: ZlabwcWindowSwitcherRendererV1,
    /// To send an ack at once (`show`).
    conn: Connection,
    session: Option<Session>,
    layer: Option<(LayerSurface, (u32, u32))>,
    loop_handle: LoopHandle<'static, App>,
    window: Rc<MinimalSoftwareWindow>,
    view: SwitcherView,
    /// [full size, gliding]
    frames: [Frames; 2],
    /// The size frames were last drawn at; a change repaints the next two frames whole, since
    /// each buffer of the new size still holds whatever it held before.
    drawn_size: (u32, u32),
    whole_frames: u8,
    /// A draw was asked for while both buffers were with the compositor: drawn on the release.
    pending: bool,
    viewporter: Option<WpViewporter>,
    viewport: Option<WpViewport>,
    /// The front card's picture area at full size, in output pixels: what pictures are asked at.
    picture_size: (u32, u32),
    /// The baked rail strips, one per frame size, and what the dots were last set for.
    rails: Rails,
}

fn main() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::SwappedBuffers);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("one platform");
    let view = SwitcherView::new().expect("the switcher view");
    view.global::<AppInitial>().on_of(|id| yantrik_ui_kit::app_tile::initial(&id).into());
    view.show().ok();
    warm_up(&window, &view);
    // `YANTRIK_SWITCHER_PREVIEW=dir` (debug builds, or the `preview` feature only, so a stray
    // variable cannot stop a real session's switcher): render a session of four windows off-screen, time it, and
    // exit; no compositor needed (see `preview`).
    #[cfg(any(debug_assertions, feature = "preview"))]
    if let Some(dir) = std::env::var_os("YANTRIK_SWITCHER_PREVIEW") {
        preview(&window, &view, std::path::Path::new(&dir));
        return;
    }

    // WAYLAND_SOCKET when labwc launched us, which is the only way the protocol is offered.
    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("yantrik-switcher: no Wayland display");
        std::process::exit(1);
    };
    let Ok((globals, queue)) = registry_queue_init::<App>(&conn) else {
        std::process::exit(1);
    };
    let qh = queue.handle();
    let Ok(renderer) = globals.bind::<ZlabwcWindowSwitcherRendererV1, _, _>(&qh, 1..=2, ()) else {
        // Not launched by labwc as its renderer (or an unpatched labwc): nothing to draw.
        eprintln!("yantrik-switcher: labwc does not offer the window switcher renderer to this client");
        std::process::exit(0);
    };
    let mut event_loop: EventLoop<App> = EventLoop::try_new().expect("an event loop");
    let mut app = App {
        qh: qh.clone(),
        compositor: CompositorState::bind(&globals, &qh).expect("wl_compositor"),
        layer_shell: LayerShell::bind(&globals, &qh).expect("zwlr_layer_shell_v1"),
        shm: Shm::bind(&globals, &qh).expect("wl_shm"),
        outputs: OutputState::new(&globals, &qh),
        registry: RegistryState::new(&globals),
        renderer,
        conn: conn.clone(),
        session: None,
        layer: None,
        loop_handle: event_loop.handle(),
        window,
        view,
        frames: Default::default(),
        drawn_size: (0, 0),
        whole_frames: 0,
        pending: false,
        viewporter: globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok(),
        viewport: None,
        picture_size: PICTURE,
        rails: Rails::default(),
    };
    WaylandSource::new(conn, queue).insert(event_loop.handle()).expect("the Wayland source");
    loop {
        if event_loop.dispatch(Duration::from_secs(1), &mut app).is_err() {
            // labwc went away: so do we. It launches a new one when it needs one.
            std::process::exit(0);
        }
    }
}

/// Draw one full frame off-screen at start, so the fonts are loaded and the glyphs cached before
/// the first Alt+Tab: the first real frame then costs a frame, not a font load.
fn warm_up(window: &Rc<MinimalSoftwareWindow>, view: &SwitcherView) {
    let started = std::time::Instant::now();
    let (w, h) = (DESIGN.0 as u32, DESIGN.1 as u32);
    let card = |icon: &str| Card {
        x: 80.0,
        y: 224.0,
        w: 640.0,
        h: 400.0,
        dim: 0.3,
        fade: 0.5,
        front: true,
        edge_width: 2.0,
        chosen: 1.0,
        icon_id: icon.into(),
        name: "Warming up ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789".into(),
        note: "minimized".into(),
        picture: Image::default(),
        has_picture: true,
        panes: ModelRc::new(VecModel::from(vec![Pane { x: 0.0, y: 0.0, w: 640.0, h: 60.0 }, Pane { x: 500.0, y: 60.0, w: 140.0, h: 340.0 }])),
    };
    view.set_cards(ModelRc::new(VecModel::from(vec![card("notes"), card("unknown")])));
    view.set_dots(ModelRc::new(VecModel::from(vec![Dot { x: 200.0, y: 720.0, on: true }])));
    view.set_ticks(ModelRc::new(VecModel::from(vec![Tick { x: 640.0, y: 730.0, label: "12:00".into() }])));
    view.set_marker_on(true);
    view.set_marker_x(640.0);
    view.set_marker_y(716.0);
    view.set_marker_label("12:00".into());
    view.set_open_label("Open Notes".into());
    view.set_caption_icon("terminal".into());
    view.set_caption_alpha(0.5);
    view.set_caption_title("Warming up".into());
    view.set_caption_where("this desktop · used 4 min ago".into());
    view.set_typed("abc".into());
    window.set_size(slint::PhysicalSize::new(w, h));
    let mut pixels = vec![Bgra::default(); (w * h) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, w as usize);
    });
    view.set_typed("".into());
    view.set_caption_alpha(1.0);
    debug(format_args!("warmed up in {} ms", started.elapsed().as_millis()));
}

#[cfg(any(debug_assertions, feature = "preview"))]
/// A window's picture for the preview: a title bar, a sidebar and a few lines, in one hue, at
/// `w` x `h` (premultiplied, opaque).
fn sample_picture(w: u32, h: u32, hue: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let px = buf.make_mut_slice();
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = [(hue[0] as f32 * (0.35 + 0.3 * v)) as u8, (hue[1] as f32 * (0.35 + 0.3 * v)) as u8, (hue[2] as f32 * (0.35 + 0.3 * v)) as u8];
            if y < h / 14 {
                c = [24, 32, 46];
            } else if u < 0.2 {
                c = [20, 28, 40];
            } else if (y * 20 / h) % 3 == 1 && u > 0.26 && u < 0.26 + 0.5 * (1.0 - ((y * 20 / h) % 7) as f32 / 9.0) && y > h / 6 {
                c = [235, 240, 248];
            }
            px[(y * w + x) as usize] = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 };
        }
    }
    Image::from_rgba8_premultiplied(buf)
}

#[cfg(any(debug_assertions, feature = "preview"))]
/// Render a four-window session at 1280x800 off-screen, write `four-windows.ppm` into `dir`, and
/// print what each kind of frame costs: the first (cold) one, a snapped selection with its
/// pictures cached, and a half-size glide frame. The times are of this machine and this build.
fn preview(window: &Rc<MinimalSoftwareWindow>, view: &SwitcherView, dir: &std::path::Path) {
    let (w, h) = (DESIGN.0 as u32, DESIGN.1 as u32);
    // 14:30 on the session's clock; Notes was in use 4 minutes ago, the terminal an hour and a
    // half ago, the browser has no known time, and the editor was last used the day before.
    let mut s = Session::new(1, 14.0 * 60.0 + 30.0);
    let win = |id: u32, app: &str, title: &str, idle: u32| model::Window {
        id,
        app_id: app.into(),
        title: title.into(),
        workspace: "Workspace 1".into(),
        current_workspace: true,
        minimized: false,
        focused_at_start: id == 1,
        idle_ms: idle,
    };
    s.windows = vec![
        win(1, "yantrik-notes", "Garden irrigation plan", 4 * 60_000),
        win(2, "yantrik-terminal", "Terminal", 90 * 60_000),
        win(3, "chromium", "Aster Valley weather - Chromium", 0),
        win(4, "yantrik-editor", "handover.md - Editor", 17 * 3_600_000),
    ];
    s.pictures.insert(1, (sample_picture(640, 400, [70, 120, 190]), (640, 400)));
    s.pictures.insert(2, (sample_picture(640, 360, [60, 150, 110]), (640, 360)));
    s.pictures.insert(3, (sample_picture(640, 400, [190, 120, 70]), (640, 400)));
    s.pictures.insert(4, (sample_picture(500, 400, [150, 100, 180]), (500, 400)));
    s.selected = Some(1);
    s.shown = true;
    s.place_springs();
    window.set_size(slint::PhysicalSize::new(w, h));
    let mut rails = Rails::default();
    let mut pixels = vec![Bgra::default(); (w * h) as usize];
    let mut render = |s: &mut Session, w: u32, h: u32, gliding: bool, pixels: &mut Vec<Bgra>| -> f64 {
        let t = std::time::Instant::now();
        fill(view, s, w, h, gliding, &mut rails);
        window.set_size(slint::PhysicalSize::new(w, h));
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            r.render(pixels, w as usize);
        });
        t.elapsed().as_secs_f64() * 1000.0
    };
    let cold = render(&mut s, w, h, false, &mut pixels);
    // Selection moves to window 2 (a snap: the list is laid out and painted once).
    let mut snaps = Vec::new();
    for k in 0..24 {
        let id = (k % 4 + 1) as u32;
        s.shown = false;
        s.select(id);
        s.caption_t = f32::MAX;
        snaps.push(render(&mut s, w, h, false, &mut pixels));
    }
    // The front card the picture of, then the still we keep: window 1 selected again.
    s.select(1);
    render(&mut s, w, h, false, &mut pixels);
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in &pixels {
        ppm.extend_from_slice(&[p.r, p.g, p.b]);
    }
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join("four-windows.ppm");
    match std::fs::write(&path, ppm) {
        Ok(()) => println!("wrote {}", path.display()),
        Err(e) => eprintln!("could not write {}: {e}", path.display()),
    }
    // A glide frame: half size, cards between places.
    s.shown = true;
    s.select(2);
    s.animating = true;
    let mut glides = Vec::new();
    for _ in 0..24 {
        for sp in s.springs.values_mut() {
            sp.step(0.016, STIFFNESS, APPEAR, 4);
        }
        s.marker.step(0.016);
        s.caption_t = (s.caption_t + 0.016).min(1.0);
        let mut half = vec![Bgra::default(); ((w / 2) * (h / 2)) as usize];
        glides.push(render(&mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut half));
    }
    let stats = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        (v[0], v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1])
    };
    let (a, b, c, d) = stats(&mut snaps);
    println!("cold full frame (first, fonts warm): {cold:.2} ms");
    println!("snapped selection, full {w}x{h}, whole repaint, n=24: min {a:.2} median {b:.2} p95 {c:.2} max {d:.2} ms");
    let (a, b, c, d) = stats(&mut glides);
    println!("glide frame, {}x{} (half), n=24: min {a:.2} median {b:.2} p95 {c:.2} max {d:.2} ms", w / 2, h / 2);
}

impl App {
    fn on_event(&mut self, event: zr::Event) {
        match event {
            zr::Event::SessionStart { session } => {
                debug(format_args!("session {session} started"));
                self.hide();
                self.session = Some(Session::new(session, local_minute()));
            }
            zr::Event::Window { session, id, app_id, title, workspace, flags, idle_ms } => {
                let Some(s) = self.session.as_mut().filter(|s| s.id == session) else { return };
                if !s.collecting {
                    s.incoming.clear();
                    s.collecting = true;
                }
                let flags = match flags {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(u) => u,
                };
                s.incoming.push(model::Window {
                    id,
                    app_id,
                    title,
                    workspace,
                    current_workspace: flags & FLAG_CURRENT != 0,
                    minimized: flags & FLAG_MINIMIZED != 0,
                    focused_at_start: flags & FLAG_FOCUSED != 0,
                    idle_ms,
                });
            }
            zr::Event::WindowsDone { session } => {
                let Some(s) = self.session.as_mut().filter(|s| s.id == session) else { return };
                s.windows = std::mem::take(&mut s.incoming);
                s.collecting = false;
                s.place_springs();
                self.rails.forget_dots();
                debug(format_args!("session {session}: {} windows", s.windows.len()));
                if !s.scheduled {
                    s.scheduled = true;
                    let _ = self.loop_handle.insert_source(Timer::from_duration(SHOW_AFTER), move |_, _, app| {
                        if app.session.as_ref().is_some_and(|s| s.id == session && !s.shown) {
                            app.show();
                        }
                        TimeoutAction::Drop
                    });
                }
                let ids = self.session.as_ref().map(visible_ids).unwrap_or_default();
                self.capture(session, &ids);
                self.draw();
            }
            zr::Event::Selected { session, id } => {
                let Some(s) = self.session.as_mut().filter(|s| s.id == session) else { return };
                s.select(id);
                let missing = !s.pictures.contains_key(&id);
                if missing {
                    self.capture(session, &[id]);
                }
                // One snap per batch of selections: a held Tab can bring several in one go, and the
                // stack is laid out and painted once for the last of them.
                self.coalesce();
            }
            zr::Event::Key { session, keysym: _, utf8 } => {
                let Some(s) = self.session.as_mut().filter(|s| s.id == session) else { return };
                if s.typed.chars().count() + utf8.chars().count() > MOST_TYPED {
                    return;
                }
                s.typed.push_str(&model::clean(&utf8, 4));
                if let Some(i) = model::jump(&s.windows, s.selected_index(), &s.typed) {
                    let id = s.windows[i].id;
                    self.renderer.select(session, id);
                }
                self.draw();
            }
            zr::Event::Thumbnail { session, id, fd, width, height, stride } => {
                let Some(s) = self.session.as_mut().filter(|s| s.id == session) else { return };
                // Only a window of this session's list (labwc sends no other, but it is not taken on
                // trust). The fd is closed either way: `picture` owns it.
                let listed = s.windows.iter().any(|w| w.id == id);
                match picture(fd, width, height, stride).filter(|_| listed) {
                    Some(image) => {
                        s.pictures.insert(id, (image, (width, height)));
                        s.scaled.retain(|k, _| k.0 != id);
                        self.draw();
                    }
                    None => debug(format_args!("session {session}: a picture of {id} could not be read")),
                }
            }
            zr::Event::Ended { session, reason } => {
                debug(format_args!("session {session} ended: {reason:?}"));
                if self.session.as_ref().is_some_and(|s| s.id == session) {
                    self.session = None;
                    self.hide();
                }
            }
        }
    }

    /// Put up the overlay: a full-screen layer surface above everything, taking no keys and no
    /// pointer (an empty input region), so labwc keeps both. Drawn on its first configure.
    ///
    /// The session is acked here, before its first frame, or left to labwc: see handover.rs.
    fn show(&mut self) {
        if self.layer.is_some() {
            return;
        }
        let Some(s) = self.session.as_mut() else { return };
        let (id, age) = (s.id, s.started.elapsed());
        if handover::decide(age) == Handover::LeaveToLabwc {
            debug(format_args!("session {id}: {} ms old, left to labwc", age.as_millis()));
            // Dropped, not kept: every event and timer of a session asks for it by id, so nothing
            // more is captured, decoded or animated for a stack that is never drawn, on a machine
            // that is already slow and while labwc draws its own list.
            self.session = None;
            return;
        }
        s.shown = true;
        self.renderer.ack(id);
        // Out now, not when the loop next sleeps: the age was read a moment ago and labwc is
        // counting.
        let _ = self.conn.flush();
        debug(format_args!("session {id}: acked at {} ms", age.as_millis()));
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("yantrik-switcher"), None);
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let region = self.compositor.wl_compositor().create_region(&self.qh, ());
        layer.wl_surface().set_input_region(Some(&region));
        region.destroy();
        // Every pixel is drawn opaque (the navy ground), and saying so lets labwc skip drawing
        // the desktop under it.
        let opaque = self.compositor.wl_compositor().create_region(&self.qh, ());
        opaque.add(0, 0, i32::MAX, i32::MAX);
        layer.wl_surface().set_opaque_region(Some(&opaque));
        opaque.destroy();
        self.viewport = self.viewporter.as_ref().map(|v| v.get_viewport(layer.wl_surface(), &self.qh, ()));
        layer.commit();
        debug(format_args!("overlay requested"));
        self.layer = Some((layer, (0, 0)));
        self.start_live();
    }

    /// Draw frames while any card is moving: each frame steps every spring by the time that
    /// really passed, so a slow frame moves cards further rather than slowing them down. One loop
    /// at a time; a new Tab while it runs only moves targets.
    fn animate(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        if s.animating || s.still() {
            return;
        }
        s.animating = true;
        let session = s.id;
        let mut last = std::time::Instant::now();
        let mut beat = last + FRAME;
        let _ = self.loop_handle.insert_source(Timer::from_deadline(beat), move |_, _, app| {
            let Some(s) = app.session.as_mut().filter(|s| s.id == session) else { return TimeoutAction::Drop };
            let now = std::time::Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            let n = s.windows.len();
            for sp in s.springs.values_mut() {
                sp.step(dt, STIFFNESS, APPEAR, n);
            }
            s.marker.step(dt);
            s.caption_t = (s.caption_t + dt).min(1.0);
            let done = s.still();
            if done {
                for sp in s.springs.values_mut() {
                    sp.snap();
                }
                s.animating = false;
            }
            app.draw();
            if done {
                return TimeoutAction::Drop;
            }
            beat += FRAME;
            if beat <= now {
                beat = now + FRAME / 4;
            }
            TimeoutAction::ToInstant(beat)
        });
    }

    /// Draw once for however many selections arrive before the loop next runs: the timer is due
    /// at once but runs after the events already read, so they are all folded in first.
    fn coalesce(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        if s.draw_queued {
            return;
        }
        s.draw_queued = true;
        let session = s.id;
        let _ = self.loop_handle.insert_source(Timer::immediate(), move |_, _, app| {
            if let Some(s) = app.session.as_mut().filter(|s| s.id == session) {
                s.draw_queued = false;
                app.animate();
                app.draw();
            }
            TimeoutAction::Drop
        });
    }

    /// Ask labwc for pictures of these windows (protocol 2; an older labwc has none to give).
    fn capture(&self, session: u32, ids: &[u32]) {
        if self.renderer.version() < 2 {
            return;
        }
        for &id in ids {
            self.renderer.capture(session, id, self.picture_size.0, self.picture_size.1);
        }
    }

    /// While the stack is up: the front card's picture again every LIVE_EVERY, unless cards are
    /// moving. Stops by itself when the session ends.
    fn start_live(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        if s.live || self.renderer.version() < 2 {
            return;
        }
        s.live = true;
        let session = s.id;
        let _ = self.loop_handle.insert_source(Timer::from_duration(LIVE_EVERY), move |_, _, app| {
            let Some(s) = app.session.as_ref().filter(|s| s.id == session) else { return TimeoutAction::Drop };
            if !s.animating {
                let ids: Vec<u32> = s.selected.into_iter().collect();
                app.capture(session, &ids);
            }
            TimeoutAction::ToDuration(LIVE_EVERY)
        });
    }

    fn hide(&mut self) {
        // Dropping the layer surface destroys it; the stack is gone at once.
        if let Some(v) = self.viewport.take() {
            v.destroy();
        }
        self.layer = None;
    }

    fn draw(&mut self) {
        let frame_started = std::time::Instant::now();
        let Some(s) = self.session.as_mut() else { return };
        let Some((layer, (w, h))) = self.layer.as_ref() else { return };
        let (out_w, out_h) = (*w, *h);
        // Gliding: a smaller frame, scaled up by the compositor. Everything below is laid out
        // from (w, h), so it is the same picture at a lower resolution.
        // Half size only while cards move fast, where the eye cannot follow detail anyway; as
        // they slow toward their places the frames are full size, so a picture is sharp while
        // it is still settling, not after.
        let gliding = s.animating && self.viewport.is_some() && s.springs.values().any(|sp| sp.target < 1.5 && sp.fast());
        let set = gliding as usize;
        let (w, h) = if gliding { (out_w / GLIDE_SCALE, out_h / GLIDE_SCALE) } else { (out_w, out_h) };
        if w == 0 || h == 0 || s.windows.is_empty() {
            return;
        }
        let (n, sel) = (s.windows.len(), s.selected_index());
        let started = s.started;
        // Pictures are asked at the front card's slot, at full size.
        let picture_size = fill(&self.view, s, w, h, gliding, &mut self.rails);
        if !gliding {
            self.picture_size = picture_size;
        }
        self.window.set_size(slint::PhysicalSize::new(w, h));
        slint::platform::update_timers_and_animations();
        let surface = layer.wl_surface().clone();
        let set_frames = &mut self.frames[set];
        // The buffer's size in bytes, in usize and checked: a configure is the compositor's word, and
        // `pixels` below is a slice of exactly this memory.
        let Some(len) = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)) else { return };
        if set_frames.size != (w, h) {
            for f in set_frames.frames.drain(..) {
                f.buffer.destroy();
            }
            for i in 0..2 {
                let Ok(mut pool) = RawPool::new(len, &self.shm) else { return };
                let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, set * 2 + i, &self.qh);
                set_frames.frames.push(Frame { pool, buffer, busy: false });
            }
            set_frames.size = (w, h);
            set_frames.next = 0;
        }
        let i = set_frames.next;
        if set_frames.frames[i].busy {
            // Both buffers are still the compositor's: draw when one comes back.
            self.pending = true;
            return;
        }
        if self.drawn_size != (w, h) {
            self.drawn_size = (w, h);
            self.whole_frames = 2;
        }
        let whole = self.whole_frames > 0;
        self.whole_frames = self.whole_frames.saturating_sub(1);
        let frame = &mut self.frames[set].frames[i];
        let bytes = frame.pool.mmap();
        if bytes.len() < len {
            return;
        }
        // Safety: Bgra is four u8s with alignment 1, and the mapping holds at least `len` bytes, which
        // is w * h of them (checked above, in usize).
        let pixels: &mut [Bgra] = unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<Bgra>(), len / 4) };
        self.window.request_redraw();
        let mut dirty = None;
        self.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(if whole { RepaintBufferType::NewBuffer } else { RepaintBufferType::SwappedBuffers });
            dirty = Some(renderer.render(pixels, w as usize));
        });
        if let Some(v) = self.viewport.as_ref() {
            v.set_destination(out_w as i32, out_h as i32);
        }
        surface.attach(Some(&frame.buffer), 0, 0);
        match dirty.map(|r| (r.bounding_box_origin(), r.bounding_box_size())) {
            Some((o, s)) if s.width > 0 && s.height > 0 => surface.damage_buffer(o.x, o.y, s.width as i32, s.height as i32),
            _ => surface.damage_buffer(0, 0, w as i32, h as i32),
        }
        surface.commit();
        frame.busy = true;
        self.frames[set].next = 1 - i;
        debug(format_args!("drew {w}x{h}, {n} windows, selected {sel}, {} ms into the session, frame {} ms", started.elapsed().as_millis(), frame_started.elapsed().as_millis()));
    }
}

/// One baked rail strip with its hour labels, for one frame size.
struct RailStrip {
    size: (u32, u32),
    image: Image,
    strip_h: u32,
    ticks: Vec<Tick>,
}

/// What the rail shows: a strip per frame size (full and glide), which of them is on the view, and
/// what the dots were last set for.
#[derive(Default)]
struct Rails {
    strips: Vec<RailStrip>,
    shown: Option<(u32, u32)>,
    dots_for: Option<(u32, u32, u32, usize)>,
    /// How many strips have been baked (a test reads it).
    bakes: u32,
}

impl Rails {
    /// The list changed: the dots are laid out again on the next draw.
    fn forget_dots(&mut self) {
        self.dots_for = None;
    }
}

/// Lay the session out on the view at `w` x `h` (a design frame scaled to it): the cards, the rail
/// and its dots, the marker and the caption. Returns the size to ask pictures at (the front slot).
fn fill(view: &SwitcherView, s: &mut Session, w: u32, h: u32, gliding: bool, rails: &mut Rails) -> (u32, u32) {
    let (sx, sy) = (w as f32 / DESIGN.0, h as f32 / DESIGN.1);
    let scale = sx.min(sy);
    // Slint's `length` is logical pixels as f32; the output is drawn at scale 1.
    let px = |v: f32| v;
    let sel = s.selected_index();
    let at_rest = !gliding && !s.animating;

    // Cards, deepest first so the front one is painted last; a card leaving past the front
    // (depth below 0) is painted over everything.
    let drawn = s.drawn();
    let mut cards: Vec<(f32, (f32, f32, f32, f32), Card)> = Vec::new();
    for (i, win) in s.windows.iter().enumerate() {
        let (d, appear) = drawn[i];
        if !(d > -1.0 && d < model::VISIBLE as f32) {
            continue;
        }
        let p = model::place_at(d);
        let slot = (p.x * sx, p.y * sy, p.w * scale, p.h * scale);
        let pic = s.pictures.get(&win.id);
        let aspect = pic.map(|(_, (pw, ph))| *pw as f32 / *ph as f32).unwrap_or(DESIGN.0 / DESIGN.1);
        let (mut x, mut y, mut cw, mut ch) = model::fit(slot, aspect, d);
        // At rest in front, the card is the picture's own size, so it is drawn 1:1.
        if let Some((_, (pw, ph))) = pic.filter(|_| !gliding && d.abs() < 1e-3) {
            let (pw, ph) = (*pw as f32, *ph as f32);
            if (pw - cw).abs() <= 2.0 && (ph - ch).abs() <= 2.0 {
                (cw, ch) = (pw, ph);
                y = slot.1 + slot.3 - ph;
            }
        }
        (x, y, cw, ch) = (x.round(), y.round(), cw.round(), ch.round());
        // A card at rest is drawn from a copy scaled to its size (made once per picture and size),
        // so painting it is a blit and not a resample.
        let mut picture = pic.map(|(image, _)| image.clone()).unwrap_or_default();
        if let Some((image, (pw, ph))) = pic.filter(|_| at_rest && (d - d.round()).abs() < 1e-3) {
            let (tw, th) = (cw as u32, ch as u32);
            if tw > 0 && th > 0 && (tw < *pw || th < *ph) {
                if s.scaled.len() > 32 {
                    s.scaled.clear();
                }
                if !s.scaled.contains_key(&(win.id, tw, th)) {
                    let scaled = image.to_rgba8_premultiplied().and_then(|b| {
                        let bytes = b.as_bytes();
                        model::scale_down(bytes, *pw, *ph, tw, th)
                    });
                    if let Some(bytes) = scaled {
                        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(tw, th);
                        buf.make_mut_bytes().copy_from_slice(&bytes);
                        s.scaled.insert((win.id, tw, th), Image::from_rgba8_premultiplied(buf));
                    }
                }
                if let Some(img) = s.scaled.get(&(win.id, tw, th)) {
                    picture = img.clone();
                }
            }
        }
        let k = model::chosen(d);
        let note = match (pic.is_some(), !win.current_workspace, win.minimized) {
            (true, _, _) | (false, false, false) => "",
            (false, true, true) => "on another desktop · minimized",
            (false, true, false) => "on another desktop",
            (false, false, true) => "minimized",
        };
        cards.push((
            d,
            (x, y, cw, ch),
            Card {
                x: px(x),
                y: px(y),
                w: px(cw),
                h: px(ch),
                dim: model::dim(d),
                fade: model::fade(d) * appear,
                front: d < 0.5,
                edge_width: if k > 0.5 { 2.0 * scale } else { scale.max(1.0) },
                chosen: k,
                icon_id: model::icon_id(win).into(),
                name: model::name(win).into(),
                note: note.into(),
                picture,
                has_picture: pic.is_some(),
                panes: ModelRc::default(),
            },
        ));
    }
    cards.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Each card is drawn only where the nearest opaque card in front of it leaves it showing
    // (a card fading in or out hides nothing).
    let cover: Vec<Option<(f32, f32, f32, f32)>> =
        (0..cards.len()).map(|k| cards[k + 1..].iter().find(|(_, _, c)| c.fade >= 0.999).map(|(_, rect, _)| *rect)).collect();
    let cards: Vec<Card> = cards
        .into_iter()
        .zip(cover)
        .map(|((_, rect, mut c), cover)| {
            let panes: Vec<Pane> = model::uncovered(rect, cover, 12.0 * scale).into_iter().map(|(x, y, w, h)| Pane { x, y, w, h }).collect();
            c.panes = ModelRc::new(VecModel::from(panes));
            c
        })
        .collect();

    // The time rail: the curve, ticks and shoulders are one baked strip and the hour labels
    // belong with it; both depend on the size alone, so each size (full, glide) is baked once and
    // swapped in when the frame size changes. The dots are cheap and follow the selection.
    let size = (w, h);
    if rails.shown != Some(size) {
        rails.shown = Some(size);
        let strip_h = (model::STRIP.1 * sy).round().max(1.0) as u32;
        if !rails.strips.iter().any(|r| r.size == size) {
            rails.bakes += 1;
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, strip_h);
            buf.make_mut_bytes().copy_from_slice(&model::bake_rail(w, strip_h, sx, sy));
            let ticks: Vec<Tick> = model::rail_marks()
                .into_iter()
                .filter_map(|(x, _, label)| label.map(|label| Tick { x: px(x * sx), y: px((model::rail_y(x) + 13.0) * sy), label: label.into() }))
                .collect();
            if rails.strips.len() >= 4 {
                rails.strips.remove(0);
            }
            rails.strips.push(RailStrip { size, image: Image::from_rgba8_premultiplied(buf), strip_h, ticks });
        }
        if let Some(r) = rails.strips.iter().find(|r| r.size == size) {
            view.set_rail(r.image.clone());
            view.set_rail_y(px(model::STRIP.0 * sy));
            view.set_rail_h(px(r.strip_h as f32));
            view.set_ticks(ModelRc::new(VecModel::from(r.ticks.clone())));
        }
    }
    if rails.dots_for != Some((w, h, s.id, sel)) {
        rails.dots_for = Some((w, h, s.id, sel));
        let dots: Vec<Dot> = (0..s.windows.len())
            .filter_map(|i| s.rail_x(i).map(|x| Dot { x: px(x * sx), y: px(model::rail_y(x) * sy), on: i == sel }))
            .collect();
        view.set_dots(ModelRc::new(VecModel::from(dots)));
    }

    // The caption: the window going, fading out, then the selected one fading in. The marker's
    // time is the caption's window's, so the two change at the same moment.
    let (caption, caption_alpha) = match s.caption_was.and_then(|id| s.windows.iter().find(|w| w.id == id)) {
        Some(was) if s.caption_t < CAPTION_OUT => (was, 1.0 - s.caption_t / CAPTION_OUT),
        _ => (&s.windows[sel], ((s.caption_t - CAPTION_OUT) / CAPTION_IN).clamp(0.0, 1.0)),
    };
    let when = model::last_active(caption.idle_ms, s.now);
    let marker_x = s.marker.value();
    view.set_marker_on(model::rail_point(when).is_some());
    view.set_marker_x(px(marker_x * sx));
    view.set_marker_y(px(model::rail_y(marker_x) * sy));
    view.set_marker_label(model::marker_label(when).into());
    view.set_cards(ModelRc::new(VecModel::from(cards)));
    view.set_caption_title(model::name(caption).into());
    view.set_caption_where(model::caption_line(caption, s.now).into());
    view.set_caption_icon(model::icon_id(caption).into());
    view.set_caption_alpha(caption_alpha);
    view.set_open_label(model::open_label(caption).into());
    view.set_typed(s.typed.clone().into());
    view.set_sx(sx);
    view.set_sy(sy);
    view.set_scale(scale);
    let front = model::place_at(0.0);
    (((front.w * scale).round() as u32).max(16), ((front.h * scale).round() as u32).max(16))
}

/// The local minute of the day (0..1440, with the seconds as a fraction): the session's one
/// sample of the clock, which every window's time of day is worked from.
fn local_minute() -> f32 {
    // Safety: `time` takes no pointer here, and `localtime_r` fills the `tm` it is given and
    // keeps no reference to it.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0.0;
        }
        tm.tm_hour as f32 * 60.0 + tm.tm_min as f32 + tm.tm_sec as f32 / 60.0
    }
}

/// The windows whose cards are drawn: the selected one and the ones stacked behind it.
fn visible_ids(s: &Session) -> Vec<u32> {
    let (n, sel) = (s.windows.len(), s.selected_index());
    s.windows.iter().enumerate().filter(|(i, _)| model::depth(*i, sel, n) < model::VISIBLE).map(|(_, w)| w.id).collect()
}

/// A picture labwc sent: a sealed memory file of `stride * height` bytes, ARGB8888 premultiplied
/// (B, G, R, A). Read and closed here; None for a size labwc would never send or a short file.
fn picture(fd: std::os::fd::OwnedFd, width: u32, height: u32, stride: u32) -> Option<Image> {
    if width == 0 || height == 0 || width > PICTURE_MOST || height > PICTURE_MOST || stride < width * 4 || stride > PICTURE_MOST * 4 {
        return None;
    }
    let size = (stride as usize) * (height as usize);
    let mut bytes = Vec::with_capacity(size);
    std::fs::File::from(fd).take(size as u64).read_to_end(&mut bytes).ok()?;
    if bytes.len() != size {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let out = buffer.make_mut_slice();
    for (y, row) in bytes.chunks_exact(stride as usize).enumerate() {
        for (x, px) in row[..(width as usize) * 4].chunks_exact(4).enumerate() {
            out[y * width as usize + x] = Rgba8Pixel { r: px[2], g: px[1], b: px[0], a: px[3] };
        }
    }
    Some(Image::from_rgba8_premultiplied(buffer))
}

impl Dispatch<ZlabwcWindowSwitcherRendererV1, ()> for App {
    fn event(app: &mut Self, _: &ZlabwcWindowSwitcherRendererV1, event: zr::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        app.on_event(event);
    }
}

impl Dispatch<wl_buffer::WlBuffer, usize> for App {
    fn event(app: &mut Self, buffer: &wl_buffer::WlBuffer, event: wl_buffer::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            if let Some(frame) = app.frames.get_mut(*i / 2).and_then(|s| s.frames.get_mut(*i % 2)).filter(|f| &f.buffer == buffer) {
                frame.busy = false;
            }
            if app.pending {
                app.pending = false;
                app.draw();
            }
        }
    }
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_region::WlRegion, ()> for App {
    fn event(_: &mut Self, _: &wl_region::WlRegion, _: wl_region::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.layer = None;
        // The compositor took the overlay away from a session this program acked: the stack cannot
        // be shown, and only this program's exit hands the session back to labwc (handover.rs).
        // labwc draws its list and launches a new switcher.
        if self.session.as_ref().is_some_and(|s| s.shown) {
            eprintln!("yantrik-switcher: the overlay was closed during a session; leaving it to labwc");
            std::process::exit(1);
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let Some((ours, size)) = self.layer.as_mut() else { return };
        if ours.wl_surface() != layer.wl_surface() {
            return;
        }
        let (w, h) = configure.new_size;
        // No real output is larger; a configure past it is refused rather than allocated.
        *size = if w == 0 || h == 0 || w > OUTPUT_MOST || h > OUTPUT_MOST { (DESIGN.0 as u32, DESIGN.1 as u32) } else { (w, h) };
        debug(format_args!("overlay configured {w}x{h}"));
        self.draw();
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_registry!(App);

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    /// Without a viewport every frame is full size. Tab then moves the accent dot to the newly
    /// selected window, and the baked rail strip is not made again.
    #[test]
    fn tab_moves_the_accent_dot_without_rebaking_the_strip() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::SwappedBuffers);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("one platform");
        let view = SwitcherView::new().expect("the switcher view");
        let mut s = Session::new(1, 14.0 * 60.0 + 30.0);
        let win = |id: u32, idle: u32| model::Window {
            id,
            app_id: "yantrik-notes".into(),
            title: format!("w{id}"),
            workspace: "Workspace 1".into(),
            current_workspace: true,
            minimized: false,
            focused_at_start: id == 1,
            idle_ms: idle,
        };
        s.windows = vec![win(1, 4 * 60_000), win(2, 90 * 60_000), win(3, 5 * 3_600_000), win(4, 9 * 3_600_000)];
        s.selected = Some(1);
        s.shown = true;
        s.place_springs();
        let mut rails = Rails::default();
        let (w, h) = (1280u32, 800u32);
        let on_dot = |view: &SwitcherView| -> f32 {
            let dots = view.get_dots();
            let on: Vec<Dot> = (0..dots.row_count()).filter_map(|i| dots.row_data(i)).filter(|d| d.on).collect();
            assert_eq!(on.len(), 1, "exactly one accent dot");
            on[0].x
        };
        fill(&view, &mut s, w, h, false, &mut rails);
        assert_eq!(on_dot(&view), s.rail_x(0).unwrap() * (w as f32 / DESIGN.0));
        for want in [1usize, 2, 3, 0] {
            s.select(s.windows[want].id);
            fill(&view, &mut s, w, h, false, &mut rails);
            assert_eq!(on_dot(&view), s.rail_x(want).unwrap() * (w as f32 / DESIGN.0), "dot follows the selection to window {want}");
        }
        assert_eq!(rails.bakes, 1, "Tab does not bake the full-size strip again");
        // A glide frame bakes its own strip once; going back to full size reuses the first.
        fill(&view, &mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut rails);
        fill(&view, &mut s, w, h, false, &mut rails);
        fill(&view, &mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut rails);
        fill(&view, &mut s, w, h, false, &mut rails);
        assert_eq!(rails.bakes, 2, "one strip per size");
    }
}
