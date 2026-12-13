//! The window: its callbacks bound to commands, and the model drawn for the parts that changed.
//! The only code that writes the window.

use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use yantrik_app::app::Changed;
use yantrik_app::cx::Cx;
use yantrik_app::rail;

use crate::model::{
    Command, Model, Shown, Turn, ViewState, PART_AI, PART_BACK, PART_FIT, PART_HERE, PART_LIBRARY,
    PART_MODE, PART_ORIENTATION, PART_PICTURE, PART_RAISE, PART_ROWS, PART_SCROLL, PART_SHOWN, PART_VIEW,
};
use crate::library::wall;
use crate::{AgentContextItem, ImageViewer, ImageViewerApp, PhotoBack, PhotoFact, PhotoLibrary, RiverBar};

pub fn wire(cx: &Cx<ImageViewer>) {
    let ui = cx.ui();
    // ── Navigation ──
    ui.on_nav_prev(cx.cmd(|| Command::Previous));
    ui.on_nav_next(cx.cmd(|| Command::Next));

    // ── Rotation and flip ──
    //
    // The buttons only ask; the turn is done by the app, to the pixels (orient.rs). The screen
    // used to set the properties itself and draw only the rotation, so both flip buttons lit up
    // and left the picture as it was.
    ui.on_viewer_rotate_left(cx.cmd(|| Command::Turn(Turn::RotateLeft)));
    ui.on_viewer_rotate_right(cx.cmd(|| Command::Turn(Turn::RotateRight)));
    ui.on_viewer_flip_horizontal(cx.cmd(|| Command::Turn(Turn::FlipHorizontal)));
    ui.on_viewer_flip_vertical(cx.cmd(|| Command::Turn(Turn::FlipVertical)));

    // ── Describe ──
    ui.on_ai_describe_pressed(cx.cmd(|| Command::AskDescribe));
    ui.on_ai_dismiss(cx.cmd(|| Command::DismissAi));

    // ── The view's own state ──
    //
    // The screen runs these itself: the fit button (`toggle-fit-mode`), the info panel, and the
    // slideshow, whose Timer inside the screen moves the progress bar and calls nav-next when it
    // fills. Each callback only says it happened, and the app takes what the window now shows.
    // It used to toggle the same flag a second time instead, so the header's Info button and its
    // Slideshow button undid their own press: the panel never opened from the header and the
    // slideshow started paused, every time.
    ui.on_toggle_fit(seen(cx));
    ui.on_viewer_toggle_info(seen(cx));
    ui.on_viewer_slideshow_toggle(seen(cx));
    ui.on_viewer_slideshow_stop(seen(cx));
    ui.on_view_changed(seen(cx));
    wire_library(cx);
    // The rail's rows are rows to read, not buttons, and it offers nothing to press: there are
    // no suggestion or proposal callbacks to bind (rail.rs).
}

/// A callback that tells the app how the window shows the picture now.
fn seen(cx: &Cx<ImageViewer>) -> impl Fn() + 'static {
    let cx = cx.clone();
    move || {
        let state = view_state(&cx.ui());
        cx.run(Command::ViewSeen(state));
    }
}

fn view_state(ui: &ImageViewerApp) -> ViewState {
    ViewState {
        fit_contain: ui.get_fit_contain(),
        zoomed: ui.get_zoomed(),
        info_open: ui.get_viewer_info_open(),
        slideshow_active: ui.get_viewer_slideshow_active(),
        slideshow_paused: ui.get_viewer_slideshow_paused(),
    }
}

pub fn render(ui: &ImageViewerApp, m: &Model, changed: &Changed) {
    render_library(ui, m, changed);
    if changed.has(PART_PICTURE) {
        ui.set_current_image(drawn(&m.shown));
    }
    if changed.has(PART_SHOWN) {
        shown(ui, &m.shown);
    }
    if changed.has(PART_ORIENTATION) {
        // The toolbar's lit buttons and the corner badge follow the view's orientation.
        let o = m.shown.orientation;
        ui.set_viewer_rotation(o.rotation);
        ui.set_viewer_flip_h(o.flip_h);
        ui.set_viewer_flip_v(o.flip_v);
    }
    if changed.has(PART_VIEW) && ui.get_viewer_info_open() != m.view.info_open {
        ui.set_viewer_info_open(m.view.info_open);
    }
    if changed.has(PART_FIT) {
        // `fit`, asked of the app: out of a zoom of the person's own through the screen's own
        // step (its zoom and pan are its own), then fit or fill as the model says.
        if ui.get_zoomed() && !m.view.zoomed {
            ui.invoke_toggle_fit_mode();
        }
        if ui.get_fit_contain() != m.view.fit_contain {
            ui.set_fit_contain(m.view.fit_contain);
        }
    }
    if changed.has(PART_AI) {
        ui.set_ai_is_working(m.ai.working);
        ui.set_ai_response(m.ai.response.as_str().into());
    }
    // Only once asked: the first render draws every part, and that is no request to come forward.
    if changed.has(PART_RAISE) && m.raises > 0 {
        ui.window().set_minimized(false);
    }
    if changed.has(rail::PART) {
        let context: Vec<AgentContextItem> = m
            .rail
            .context()
            .iter()
            .map(|c| AgentContextItem {
                id: c.id.as_str().into(),
                label: c.label.as_str().into(),
                detail: c.detail.as_str().into(),
                source: c.source.as_str().into(),
            })
            .collect();
        ui.set_agent_context(ModelRc::new(VecModel::from(context)));
        // The rail offers nothing to ask, so it has no "cannot ask" to say either.
        ui.set_agent_unavailable(SharedString::new());
    }
}

/// The picture as it is drawn: turned, once the turned pixels have landed; as stored otherwise.
fn drawn(shown: &Shown) -> slint::Image {
    let Some(picture) = &shown.picture else {
        return slint::Image::default();
    };
    match &shown.turned {
        Some((_, pixels)) if !shown.orientation.is_identity() => slint::Image::from_rgba8(pixels.0.clone()),
        _ => picture.image(),
    }
}

/// The name, the counter, the notice and what the file says.
fn shown(ui: &ImageViewerApp, s: &Shown) {
    ui.set_file_name(s.name.as_str().into());
    ui.set_counter_text(s.counter.as_str().into());
    ui.set_notice(s.notice.as_str().into());
    let info = &s.info;
    ui.set_viewer_exif_dimensions(info.dimensions.as_str().into());
    ui.set_viewer_exif_file_size(info.file_size.as_str().into());
    ui.set_viewer_exif_format(info.format.as_str().into());
    ui.set_viewer_exif_camera(info.camera.as_str().into());
    ui.set_viewer_exif_focal_length(info.focal_length.as_str().into());
    ui.set_viewer_exif_iso(info.iso.as_str().into());
    ui.set_viewer_exif_exposure(info.exposure.as_str().into());
    ui.set_viewer_exif_date_taken(info.date_taken.as_str().into());
    ui.set_viewer_exif_gps(info.gps.as_str().into());
}

/// The wall's callbacks, and its rows as a model that reads on demand.
fn wire_library(cx: &Cx<ImageViewer>) {
    let ui = cx.ui();
    ui.on_viewer_library(cx.cmd(|| Command::LibraryOn));
    let cache = cx.read(|m| m.library.places.as_ref().map(|p| p.thumbs.clone()));
    let lib = ui.global::<PhotoLibrary>();
    if let Some(cache) = cache {
        let wall = wall::install(cache, ui.as_weak());
        lib.set_rows(wall.as_model());
    }
    lib.on_layout(cx.cmd2(|width: f32, density: i32| Command::Layout { width, density }));
    // A press chooses the picture and opens its details; the details close on their own button
    // or Escape, and the choice stays.
    lib.on_select(cx.try_cmd1(|id: SharedString| picture_id(&id).map(Command::Choose)));
    lib.on_select_now(cx.try_cmd1(|id: SharedString| picture_id(&id).map(Command::ChooseNow)));
    lib.on_close_inspector(cx.cmd(|| Command::CloseInspector));
    lib.on_viewport(cx.cmd1(|height: f32| Command::Viewport(height)));
    lib.on_open(cx.try_cmd1(|id: SharedString| picture_id(&id).map(Command::OpenTile)));
    lib.on_ask(cx.cmd1(|text: SharedString| Command::Ask(text.to_string())));
    lib.on_clear_ask(cx.cmd(|| Command::ClearAsk));
    lib.on_jump(cx.cmd1(|key: SharedString| Command::Jump(key.to_string())));
    // The wall hears of a scroll at once (a request for a row that has gone is dropped); the
    // river's month is set at most ten times a second, by the command.
    let scrolled = cx.cmd1(|y: f32| Command::Scrolled(y));
    let weak = ui.as_weak();
    lib.on_scrolled(move |y| {
        if let Some(ui) = weak.upgrade() {
            wall::with(&ui, |w| w.scrolled(y));
        }
        scrolled(y);
    });
    lib.on_show_in_folder(cx.try_cmd1(|id: SharedString| picture_id(&id).map(Command::ShowInFolder)));
    // Y has nothing to say in this slice.
    lib.on_y_accept(|| {});
}

/// A tile's id, as the list hands it back.
fn picture_id(id: &str) -> Result<u64, yantrik_app::Refused> {
    id.parse().map_err(|_| yantrik_app::Refused::new("bad_picture", format!("`{id}` is not a picture of the library")))
}

fn render_library(ui: &ImageViewerApp, m: &Model, changed: &Changed) {
    let lib = ui.global::<PhotoLibrary>();
    let l = &m.library;
    if changed.has(PART_MODE) {
        ui.set_library(l.on);
    }
    if changed.has(PART_LIBRARY) || changed.has(PART_ROWS) {
        lib.set_ready(l.ready);
        lib.set_count(l.pics.len() as i32);
        lib.set_status(l.status().into());
        lib.set_working(l.working_text().into());
    }
    if changed.has(PART_ROWS) {
        let paths = l.shown.iter().map(|&i| (l.pics[i].id, l.pics[i].path.clone())).collect();
        wall::with(ui, |wall| wall.set_rows(l.rows.clone(), paths, l.whys()));
        let bars: Vec<RiverBar> = l
            .river
            .iter()
            .map(|b| RiverBar {
                key: b.key.as_str().into(),
                label: b.label.as_str().into(),
                share: b.share,
                lit: l.lit.contains(&b.key),
            })
            .collect();
        lib.set_river(ModelRc::new(VecModel::from(bars)));
        lib.set_answer(l.answer().into());
    }
    if changed.has(PART_SCROLL) {
        lib.set_scroll_to(l.scroll_to);
    }
    if changed.has(PART_HERE) || changed.has(PART_ROWS) {
        lib.set_river_here(l.river_here.as_str().into());
    }
    if changed.has(PART_BACK) || changed.has(PART_ROWS) {
        lib.set_inspector_open(l.inspector_open && l.selected.is_some());
        match l.selected.and_then(|id| l.pic(id)) {
            None => {
                lib.set_selected(SharedString::new());
                lib.set_has_back(false);
            }
            Some(p) => {
                let name = p.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                // The preview when it is here; the wall's thumbnail until then.
                let picture = match &l.preview {
                    Some((id, px)) if *id == p.id => slint::Image::from_rgba8(px.0.clone()),
                    _ => wall::with(ui, |w| w.held(p.id)).flatten().unwrap_or_default(),
                };
                let fact = |label: &str, value: String| PhotoFact { label: label.into(), value: value.into() };
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                let folder = p.path.parent().map(|f| crate::library::folder_text(f, home.as_deref())).unwrap_or_default();
                let facts = vec![fact("File", crate::library::file_text(&p.path, p.width, p.height, p.size)), fact("Folder", folder)];
                lib.set_selected(p.id.to_string().into());
                lib.set_has_back(true);
                lib.set_back(PhotoBack {
                    id: p.id.to_string().into(),
                    name: name.into(),
                    picture,
                    when: crate::library::when(p.taken).into(),
                    source: p.source.as_str().into(),
                    event: SharedString::new(),
                    // Selectable text for the person's own eyes: never in `describe`.
                    words: l.back_words.as_ref().filter(|(id, _)| *id == p.id).and_then(|(_, w)| w.clone()).unwrap_or_default().into(),
                    read: l.back_words.as_ref().is_some_and(|(id, w)| *id == p.id && w.is_some()),
                    facts: ModelRc::new(VecModel::from(facts)),
                });
            }
        }
    }
}
