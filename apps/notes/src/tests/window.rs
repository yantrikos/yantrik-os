//! The real window, its keys, callbacks and drawing, on Slint's software renderer with no display.

use std::path::PathBuf;

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle as _, Model as _, SharedString};
use yantrik_app::app::WindowId;
use yantrik_testing::TestApp;

use super::{autosave, settle, started, vault};
use crate::{Notes, NotesApp, ThemeMode};

/// Directory the UI screenshots are written to: beside the test binary, which lives in
/// `<target>/<profile>/deps/`, so the real build directory wherever cargo put it.
fn shot_dir() -> PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("ui-screenshots")))
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A window's pixels: its width, height and RGBA bytes.
fn snapshot(ui: &NotesApp) -> (u32, u32, Vec<u8>) {
    let shot = ui.window().take_snapshot().expect("a snapshot of the software window");
    (shot.width(), shot.height(), shot.as_bytes().to_vec())
}

fn write_png(name: &str, width: u32, height: u32, pixels: &[u8]) {
    let mut png = png::Encoder::new(std::fs::File::create(shot_dir().join(name)).unwrap(), width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(pixels).unwrap();
}

pub(super) fn screenshot(app: &TestApp<Notes>, name: &str) {
    let (width, height, pixels) = app.ui(snapshot);
    write_png(name, width, height, &pixels);
}

/// The first window and `second` side by side in one picture, as they stand on the desktop.
pub(super) fn screenshot_two(app: &TestApp<Notes>, second: WindowId, name: &str) {
    const GAP: u32 = 24;
    let shots = [app.ui(snapshot), app.window(second, snapshot).expect("the second window is open")];
    let width = shots.iter().map(|s| s.0).sum::<u32>() + GAP;
    let height = shots.iter().map(|s| s.1).max().unwrap();
    // A dark desktop behind them, opaque.
    let mut pixels: Vec<u8> = [0x20, 0x22, 0x26, 0xff].repeat((width * height) as usize);
    let mut left = 0;
    for (w, h, shot) in &shots {
        for row in 0..*h {
            let from = (row * w * 4) as usize..((row + 1) * w * 4) as usize;
            let to = ((row * width + left) * 4) as usize;
            pixels[to..to + (w * 4) as usize].copy_from_slice(&shot[from]);
        }
        left += w + GAP;
    }
    write_png(name, width, height, &pixels);
}

fn tap(ui: &NotesApp, text: &str) {
    let text: SharedString = text.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text });
}

/// Presses and releases `text` in the window, holding Control when `control`.
fn key(app: &TestApp<Notes>, control: bool, text: &str) {
    let text = text.to_string();
    app.ui(move |ui| {
        if control {
            held(ui, Key::Control, |ui| tap(ui, &text));
        } else {
            tap(ui, &text);
        }
    });
}

/// `inside` with `modifier` held down. Called within one step on the UI thread, so the keys of
/// another test's window, on the same thread, never land in the middle of the chord.
fn held<R>(ui: &NotesApp, modifier: Key, inside: impl FnOnce(&NotesApp) -> R) -> R {
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: modifier.into() });
    let r = inside(ui);
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: modifier.into() });
    r
}

fn ui<R: Send + 'static>(app: &TestApp<Notes>, f: impl FnOnce(&NotesApp) -> R + Send + 'static) -> R {
    app.ui(f)
}

fn current_id(app: &TestApp<Notes>) -> String {
    app.model(|m| m.current().unwrap().id().to_string())
}

#[test]
fn real_notes_autosave_navigation_conflict_trash_preview_and_idle() {
    let app = started();
    let dir = vault(&app);
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1120, 760));
    });
    key(&app, true, "n");
    settle(&app);
    assert!(ui(&app, |ui| ui.get_opened()), "Ctrl+N works in the empty window");
    let (on, off) = app.ui(|ui| {
        held(ui, Key::Control, |ui| {
            tap(ui, "f");
            tap(ui, "e");
            let on = ui.get_focus_mode();
            tap(ui, "e");
            (on, ui.get_focus_mode())
        })
    });
    assert!(on && !off, "Ctrl+E toggles focus mode, from the search field too");

    ui(&app, |ui| ui.invoke_action("new:Field notes".into()));
    settle(&app);
    let first = current_id(&app);
    ui(&app, |ui| ui.invoke_focus_editor());
    key(&app, false, "A thoughtful morning 🦀\n");
    assert!(ui(&app, |ui| ui.get_modified()));
    let before = ui(&app, |ui| ui.get_content().to_string());
    key(&app, true, "z");
    assert_ne!(ui(&app, |ui| ui.get_content().to_string()), before, "Native undo must work");
    app.ui(|ui| held(ui, Key::Control, |ui| held(ui, Key::Shift, |ui| tap(ui, "z"))));
    assert_eq!(ui(&app, |ui| ui.get_content().to_string()), before);

    // Switching immediately must await the save rather than dropping the edit.
    ui(&app, |ui| ui.invoke_action("new:Second page".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_note_title().to_string()), "Second page");
    assert!(std::fs::read_to_string(dir.join(&first)).unwrap().contains("thoughtful"));
    let second = ui(&app, |ui| ui.get_content().to_string());
    key(&app, true, "z");
    assert_eq!(ui(&app, |ui| ui.get_content().to_string()), second, "Undo must not cross notes");

    let chosen = first.clone();
    ui(&app, move |ui| {
        ui.invoke_choose(chosen.into());
        ui.set_notebook("Journal".into());
        ui.invoke_metadata();
    });
    autosave(&app);
    assert!(!ui(&app, |ui| ui.get_modified()));
    assert!(std::fs::read_to_string(dir.join(&first).with_extension("meta")).unwrap().contains("Journal"));
    ui(&app, |ui| {
        ui.set_query("THOUGHTFUL".into());
        ui.invoke_filter();
    });
    assert_eq!(ui(&app, |ui| ui.get_notes().row_count()), 1);
    ui(&app, |ui| {
        ui.set_query("".into());
        ui.invoke_filter();
    });

    let text = "# Field notes\n\nA quiet place for ideas.\n\n## Today's intentions\n\n- [x] Make room to think\n- [ ] Follow the interesting question\n\n> Small steps, taken with care.\n\n```rust\nlet idea = \"keep going\";\n```\n";
    ui(&app, move |ui| {
        ui.set_content(text.into());
        ui.invoke_edited(text.into());
    });
    autosave(&app);
    assert!(!ui(&app, |ui| ui.get_modified()));
    let previews = app.ui(|ui| {
        held(ui, Key::Control, |ui| {
            // A note opens as a page, so the first press leaves it.
            (0..4)
                .map(|_| {
                    tap(ui, "p");
                    ui.get_preview()
                })
                .collect::<Vec<_>>()
        })
    });
    assert_eq!(previews, [false, true, false, true], "Ctrl+P toggles the preview");
    assert!(ui(&app, |ui| ui.get_page_blocks().row_count()) > 4);
    screenshot(&app, "notes-dark.png");
    ui(&app, |ui| {
        ui.global::<ThemeMode>().set_dark(false);
        ui.window().set_size(slint::PhysicalSize::new(800, 600));
    });
    screenshot(&app, "notes-light.png");

    // An outside edit under a draft: the save is refused, the draft kept, the way out a copy.
    ui(&app, |ui| ui.invoke_action("preview".into()));
    std::fs::write(dir.join(&first), "external edit").unwrap();
    ui(&app, |ui| {
        ui.set_content("# Draft kept\n".into());
        ui.invoke_edited("# Draft kept\n".into());
        ui.invoke_action("save".into());
    });
    settle(&app);
    assert!(ui(&app, |ui| ui.get_modified()));
    assert!(super::notice(&app).contains("another program changed this note"), "the refusal is the notice");
    assert_eq!(ui(&app, |ui| ui.get_outside()), 1, "the choices are offered");
    // The bar says it, so the window's notice line does not say it again.
    assert_eq!(ui(&app, |ui| ui.get_notice().to_string()), "");
    ui(&app, |ui| ui.invoke_action("new".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_note_title().to_string()), "Draft kept");
    ui(&app, |ui| ui.invoke_action("copy".into()));
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_modified()));
    assert_eq!(std::fs::read_to_string(dir.join(&first)).unwrap(), "external edit");
    let copy = current_id(&app);
    ui(&app, |ui| ui.invoke_action("trash".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_trash_count()), 1);
    ui(&app, move |ui| {
        ui.invoke_choose(format!("trash:{copy}").into());
        ui.invoke_action("restore".into());
    });
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_trash_count()), 0);

    // Idle: once the window is not the active one, nothing keeps it drawing, and the app holds
    // no timer that would wake it.
    autosave(&app);
    app.ui(|ui| ui.window().dispatch_event(WindowEvent::WindowActiveChanged(false)));
    app.ui(|_| slint::platform::update_timers_and_animations());
    assert!(!app.ui(|ui| ui.window().has_active_animations()));
    assert_eq!(app.timers_armed(), 0);
}

#[test]
fn escape_and_cancel_close_the_dialog_and_the_model_hears_of_it() {
    let app = started();
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1120, 760));
        ui.invoke_action("import".into());
    });
    assert_eq!(ui(&app, |ui| ui.get_dialog()), 1);
    app.ui(|ui| tap(ui, &SharedString::from(Key::Escape)));
    assert_eq!(ui(&app, |ui| ui.get_dialog()), 0);
    assert_eq!(app.model(|m| m.pane.dialog), 0, "a later redraw cannot open it again");
    ui(&app, |ui| ui.invoke_action("focus".into()));
    assert!(app.model(|m| m.pane.focus_mode));
    key(&app, true, "f");
    assert!(!ui(&app, |ui| ui.get_focus_mode()));
    assert_eq!(super::state(&app)["focus"], false, "describe says what the window shows");
}


/// The outside bar and the comparison, drawn: the choices are kit buttons the person can press,
/// and Escape closes the comparison as it closes every dialog.
#[test]
fn the_outside_bar_and_the_comparison_are_drawn_and_answer_the_keys() {
    let (app, path) = super::with_note("Shared");
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1120, 760));
    });
    ui(&app, |ui| {
        ui.set_content("# Shared\n\nmine, typed here".into());
        ui.invoke_edited("# Shared\n\nmine, typed here".into());
    });
    std::fs::write(&path, "# Shared\n\ntheirs, written elsewhere\n").unwrap();
    app.look_at_files();
    let said = ui(&app, |ui| (ui.get_outside(), ui.get_outside_said().to_string()));
    assert_eq!(said, (1, crate::update::said::outside(&super::outside(&app)).unwrap().to_string()));
    screenshot(&app, "notes-outside-bar.png");
    ui(&app, |ui| ui.invoke_action("compare".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_dialog()), 3);
    screenshot(&app, "notes-compare.png");
    app.ui(|ui| tap(ui, &SharedString::from(Key::Escape)));
    assert_eq!(app.model(|m| (m.pane.dialog, m.pane.theirs.is_none())), (0, true), "closed, and forgotten");
    assert_eq!(ui(&app, |ui| ui.get_outside()), 1, "the choice is still to be made");
}

/// The recovery bar and the close prompt, drawn: kit buttons the person can press, and Escape is
/// the prompt's Cancel.
#[test]
fn the_recovery_bar_and_the_close_prompt_are_drawn_and_answer() {
    let (app, path) = super::with_note("Kept for later");
    app.run(crate::command::Command::Edit("# Kept for later\n\ntyped before the crash".into()));
    app.run_writes();
    let app = super::killed_and_started_again(app);
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1120, 760));
    });
    assert!(ui(&app, |ui| ui.get_recovery_said().to_string()).contains("Kept for later"));
    screenshot(&app, "notes-recovery-bar.png");
    ui(&app, |ui| ui.invoke_action("restore-draft".into()));
    settle(&app);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Kept for later\n\ntyped before the crash");
    ui(&app, |ui| {
        ui.set_content("# Kept for later\n\nand more".into());
        ui.invoke_edited("# Kept for later\n\nand more".into());
    });
    app.close_requested(yantrik_app::app::WindowId::PRIMARY);
    assert_eq!(ui(&app, |ui| ui.get_dialog()), crate::update::closing::CLOSE_DIALOG);
    screenshot(&app, "notes-close-prompt.png");
    // The prompt is modal: the window's shortcuts do not reach the app behind it.
    let notes = app.model(|m| m.library.len());
    key(&app, true, "n");
    app.ui(|ui| tap(ui, &SharedString::from(Key::F5)));
    settle(&app);
    assert_eq!((app.model(|m| m.library.len()), app.jobs_waiting()), (notes, 0), "no new note, no Refresh");
    assert_eq!(ui(&app, |ui| ui.get_dialog()), crate::update::closing::CLOSE_DIALOG, "still asking");
    app.ui(|ui| tap(ui, &SharedString::from(Key::Escape)));
    assert_eq!(ui(&app, |ui| ui.get_dialog()), 0, "Escape is Cancel");
    assert!(app.model(|m| m.closing.is_none()) && app.exit_reason().is_none());
    // Return is Save.
    app.close_requested(yantrik_app::app::WindowId::PRIMARY);
    app.ui(|ui| tap(ui, &SharedString::from(Key::Return)));
    settle(&app);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Kept for later\n\nand more");
    assert_eq!(app.exit_reason(), Some(yantrik_app::app::ExitReason::LastWindowClosed));
}

/// One note in two windows, drawn (gate row "Two document contexts"): Ctrl+Shift+N opens the note
/// in a second window, what is typed in that window's editor is drawn in the first, an outside
/// change shows the same bar in both, and the window manager handing the first window the keys
/// back makes it the one the actions act on.
#[test]
fn one_note_in_two_windows_is_drawn_in_both_and_the_window_manager_moves_the_focus() {
    let (app, path) = super::with_note("Two windows");
    let size = slint::PhysicalSize::new(900, 640);
    ui(&app, move |ui| {
        ui.show().unwrap();
        ui.window().set_size(size);
    });
    app.ui(|ui| held(ui, Key::Control, |ui| held(ui, Key::Shift, |ui| tap(ui, "N"))));
    settle(&app);
    let windows = app.windows();
    assert_eq!(windows.len(), 2, "Ctrl+Shift+N opened the note in a second window");
    let second = windows[1];
    assert_eq!(app.window(second, |ui| ui.get_note_title().to_string()), Some("Two windows".into()));
    app.window(second, move |ui| ui.window().set_size(size));
    let typed = "# Two windows\n\nTyped in the second window, drawn in the first.";
    app.window(second, move |ui| {
        ui.set_content(typed.into());
        ui.invoke_edited(typed.into());
    });
    assert_eq!(ui(&app, |ui| ui.get_content().to_string()), typed, "the first window draws it");
    assert!(ui(&app, |ui| ui.get_modified()), "and calls it unsaved too");
    screenshot_two(&app, second, "notes-two-windows.png");
    std::fs::write(&path, "# Two windows\n\nWritten by another program.\n").unwrap();
    app.look_at_files();
    let bars = (ui(&app, |ui| ui.get_outside()), app.window(second, |ui| ui.get_outside()));
    assert_eq!(bars, (1, Some(1)), "one conflict, shown in both windows");
    screenshot_two(&app, second, "notes-two-windows-conflict.png");
    // The second window is focused (it was opened last). The window manager makes the first the
    // active one again; its keys take the focus back, and the actions go to it.
    assert_eq!(super::state(&app)["focused_window"], second.0);
    ui(&app, |ui| {
        ui.invoke_focus_shortcuts();
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(false));
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    });
    assert_eq!(super::state(&app)["focused_window"], 0, "the first window is the focused one");
}

/// A note opened by a press on a list row gives the page the keyboard, even when the search
/// field had it: Page Down moves the page, and End goes to its foot, with no second press.
#[test]
fn a_note_opened_from_the_list_takes_the_page_keys() {
    let app = started();
    let body: String = (0..120).map(|i| format!("Paragraph number {i} of a long note.\n\n")).collect();
    let answer = super::note(&app, "Page keys test", &body);
    let id = std::path::PathBuf::from(answer["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().to_string();
    let other = super::note(&app, "Another", "short");
    let other = std::path::PathBuf::from(other["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().to_string();
    // A page is already showing (another note), so the page is not made afresh by the open.
    app.run(crate::command::Command::Window(crate::command::WindowAction::Open { id: other, trash: false }));
    settle(&app);
    ui(&app, |ui| ui.window().set_size(slint::LogicalSize::new(1120.0, 760.0)));
    // The person has been typing a search: the field holds the keyboard.
    key(&app, true, "f");
    key(&app, false, "pa");
    // Opened by the list row's own callback, as its press calls it.
    ui(&app, move |ui| ui.invoke_choose(id.into()));
    settle(&app);
    assert!(ui(&app, |ui| ui.get_preview() && ui.get_page_blocks().row_count() > 50), "the note is a page");
    // The toolbar's title slot: empty while the page's own title is on screen, the compact title
    // once the page has scrolled past it (app.slint: `preview && !page-past-title` is empty).
    assert!(!ui(&app, |ui| ui.get_page_past_title()), "the page title is visible: the toolbar slot is empty");
    ui(&app, |ui| tap(ui, &SharedString::from(Key::PageDown)));
    let after_page = ui(&app, |ui| ui.get_page_offset());
    assert!(after_page > 100.0, "Page Down moved the page: {after_page}");
    ui(&app, |ui| tap(ui, &SharedString::from(Key::End)));
    let at_foot = ui(&app, |ui| ui.get_page_offset());
    assert!(at_foot > after_page, "End went to the foot: {at_foot}");
    assert!(ui(&app, |ui| ui.get_page_past_title()), "the title has scrolled past: the toolbar shows the compact title");
    assert!(!ui(&app, |ui| ui.get_note_title().is_empty()), "there is a title to show");
    ui(&app, |ui| tap(ui, &SharedString::from(Key::Home)));
    assert_eq!(ui(&app, |ui| ui.get_page_offset()), 0.0);
    assert!(!ui(&app, |ui| ui.get_page_past_title()), "back at the top the toolbar slot is empty again");
}

/// First light 8 (#1723), round 2: the source inspector. It is keyed on the note's id, Escape
/// closes it when nothing else is there to cancel, and Escape in the editor leaves the editor
/// holding the keys (the frame's own FocusScope takes no focus; no inspector exists in write mode, so that case cannot be exercised today).
#[test]
fn escape_closes_the_inspector_and_the_editor_keeps_its_focus() {
    let app = started();
    let _dir = vault(&app);
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1280, 800));
    });
    ui(&app, |ui| ui.invoke_action("new:Inspector".into()));
    settle(&app);
    let id = current_id(&app);
    assert_eq!(ui(&app, |ui| ui.get_note_id().to_string()), id, "the window holds the note's id, not its title");

    // Read mode, a note that says Y wrote it: something is selected, and 1280 wide the inspector fits.
    ui(&app, |ui| {
        if !ui.get_preview() {
            ui.invoke_action("preview".into());
        }
    });
    settle(&app);
    ui(&app, |ui| ui.set_page_by_y("Y wrote this".into()));
    assert!(ui(&app, |ui| ui.get_inspector_open()), "a selection with a source opens the inspector at 1280 wide");
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "Escape closes it when nothing else is there to cancel");

    // Write mode: the editor is focused. This does NOT test an inspector shown over a focused
    // editor, because that cannot occur today: `has-selection` needs the read-mode page, so there
    // is no inspector (and no scaffold FocusScope) in write mode. What this proves is narrower:
    // Escape in the editor, with nothing to close, adds nothing to the text, and typing after it
    // still lands in the editor.
    ui(&app, |ui| ui.invoke_action("preview".into()));
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "write mode shows no inspector");
    ui(&app, |ui| ui.invoke_focus_editor());
    let before = ui(&app, |ui| ui.get_content().to_string());
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    assert_eq!(ui(&app, |ui| ui.get_content().to_string()), before, "Escape adds nothing to the text");
    key(&app, false, "q");
    assert_eq!(
        ui(&app, |ui| ui.get_content().to_string()),
        format!("{before}q"),
        "typing after Escape still lands in the editor"
    );
}

/// App shell slice 1, round 2: below the width table the library and the inspector open over the
/// page as drawers, one at a time. "Show details" opens the inspector; Escape closes either; a
/// click on the scrim closes it; closing sends the keys back to the page.
#[test]
fn the_library_and_the_inspector_open_over_the_page_one_at_a_time() {
    let app = started();
    let _dir = vault(&app);
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(680, 700));
    });
    ui(&app, |ui| ui.invoke_action("new:Drawers".into()));
    settle(&app);
    ui(&app, |ui| {
        if !ui.get_preview() {
            ui.invoke_action("preview".into());
        }
    });
    settle(&app);
    ui(&app, |ui| ui.set_page_by_y("Y wrote this".into()));
    // 680 wide with a source to show: neither pane fits beside the page, so the bar offers details.
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "no inspector beside a 680 page");
    assert!(ui(&app, |ui| ui.get_details_offered()), "the bar offers Show details");
    assert!(!ui(&app, |ui| ui.get_library_open()));

    ui(&app, |ui| ui.invoke_press_bar("focus".into()));
    assert!(ui(&app, |ui| ui.get_library_open()), "the library toggle opens the library over the page");
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    assert!(!ui(&app, |ui| ui.get_library_open()), "Escape closes the library");

    ui(&app, |ui| ui.invoke_press_bar("details".into()));
    assert!(ui(&app, |ui| ui.get_inspector_open()), "Show details opens the inspector over the page");
    ui(&app, |ui| ui.invoke_press_bar("focus".into()));
    assert!(ui(&app, |ui| ui.get_library_open()), "the library opened");
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "and the inspector closed: one drawer at a time");
    ui(&app, |ui| ui.invoke_press_bar("details".into()));
    assert!(ui(&app, |ui| ui.get_inspector_open()));
    assert!(!ui(&app, |ui| ui.get_library_open()), "and the other way round");
    // A click on the scrim (the page's left part, outside the 292px inspector) closes it.
    ui(&app, |ui| {
        let at = slint::LogicalPosition::new(60.0, 400.0);
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: at });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: slint::platform::PointerEventButton::Left });
    });
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "a click on the scrim closes the inspector");
    assert!(ui(&app, |ui| ui.get_details_offered()), "and it is on offer again");
}

/// A real pointer press and release at `(x, y)`, through the window and not the callback.
fn click(app: &TestApp<Notes>, x: f32, y: f32) {
    ui(app, move |ui| {
        let at = slint::LogicalPosition::new(x, y);
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: at });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: slint::platform::PointerEventButton::Left });
    });
}

fn read_note_with_source(app: &TestApp<Notes>, title: &str, width: u32) {
    ui(app, move |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(width, 700));
        // A window the person is using has the keyboard: focus rings are only drawn then.
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    });
    let t = format!("new:{title}");
    ui(app, move |ui| ui.invoke_action(t.into()));
    settle(app);
    ui(app, |ui| {
        if !ui.get_preview() {
            ui.invoke_action("preview".into());
        }
    });
    settle(app);
    ui(app, |ui| ui.set_page_by_y("Y wrote this".into()));
}

/// The drawn pixel of the window at logical `(x, y)`, with the pointer parked away so no hover fill is in it.
fn pixel(app: &TestApp<Notes>, x: f32, y: f32) -> [u8; 4] {
    ui(app, |ui| ui.window().dispatch_event(WindowEvent::PointerExited));
    let (w, _h, px) = app.ui(snapshot);
    let scale = ui(app, |ui| ui.window().scale_factor());
    let at = ((y * scale) as u32 * w + (x * scale) as u32) as usize * 4;
    [px[at], px[at + 1], px[at + 2], px[at + 3]]
}

/// Where the bar's glyphs are: the library toggle (first leading glyph) and the first inline one (ⓘ), centres.
fn lead_glyph(app: &TestApp<Notes>) -> (f32, f32) {
    ui(app, |ui| (ui.get_glyph_lead_x() + 17.0, ui.get_glyph_y() + 17.0))
}
fn details_glyph(app: &TestApp<Notes>) -> (f32, f32) {
    ui(app, |ui| (ui.invoke_glyph_inline_x(0) + 17.0, ui.get_glyph_y() + 17.0))
}
/// A glyph's own drawn state, read off its pixels: the background in its left margin (lit fills it).
fn glyph_bg(app: &TestApp<Notes>, c: (f32, f32)) -> [u8; 4] { pixel(app, c.0 - 14.0, c.1) }
/// How much ink the glyph draws: the sum of its icon box's difference from its own background.
fn glyph_ink(app: &TestApp<Notes>, c: (f32, f32)) -> u32 {
    let bg = glyph_bg(app, c);
    let mut sum = 0u32;
    for dy in -8..=8 {
        for dx in -8..=8 {
            let p = pixel(app, c.0 + dx as f32, c.1 + dy as f32);
            sum += (0..3).map(|k| (p[k] as i32 - bg[k] as i32).unsigned_abs()).sum::<u32>();
        }
    }
    sum
}

/// Round 4: a real pointer press on the toggle and on ⓘ, at their known geometry, opens exactly the
/// drawer each names, the glyph itself is drawn lit while its drawer is open, and the same press closes it.
#[test]
fn a_pointer_click_on_the_library_toggle_and_on_details_opens_and_closes_the_drawer() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "Clicks", 640);
    let (lib, det) = (lead_glyph(&app), details_glyph(&app));
    let (lib_rest, det_rest) = (glyph_bg(&app, lib), glyph_bg(&app, det));
    let body = pixel(&app, 630.0, 400.0);
    // ☰: the library, and only the library, opens over the body under a scrim; the toggle itself is lit.
    click(&app, lib.0, lib.1);
    assert!(ui(&app, |ui| ui.get_library_open()) && !ui(&app, |ui| ui.get_inspector_open()), "☰ opens the library drawer");
    assert_eq!(ui(&app, |ui| ui.get_sidebar_reserved()), 0.0, "a drawer, not a column");
    assert_ne!(pixel(&app, 630.0, 400.0), body, "with a scrim over the body");
    assert_ne!(glyph_bg(&app, lib), lib_rest, "the ☰ glyph is drawn lit");
    assert_eq!(glyph_bg(&app, det), det_rest, "and ⓘ is not");
    click(&app, lib.0, lib.1);
    assert!(!ui(&app, |ui| ui.get_library_open()), "a second press closes it");
    assert_eq!(glyph_bg(&app, lib), lib_rest, "and the glyph is unlit");
    assert_eq!(pixel(&app, 630.0, 400.0), body, "and the scrim is gone");
    // ⓘ: the inspector, and only it.
    click(&app, det.0, det.1);
    assert!(ui(&app, |ui| ui.get_inspector_open()) && !ui(&app, |ui| ui.get_library_open()), "ⓘ opens the source drawer");
    assert_ne!(glyph_bg(&app, det), det_rest, "the ⓘ glyph is drawn lit");
    assert_eq!(glyph_bg(&app, lib), lib_rest, "and ☰ is not");
    click(&app, det.0, det.1);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "a second press closes it");
    assert_eq!(glyph_bg(&app, det), det_rest, "and the glyph is unlit");
}

/// A plain note has no source inspector. Its library must still yield the whole
/// page at half width and leave both metadata fields usable.
#[test]
fn a_snapped_editor_keeps_tags_and_the_library_without_a_column() {
    let app = started();
    let _dir = vault(&app);
    ui(&app, |ui| {
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(640, 460));
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        ui.invoke_action("new:Half width".into());
    });
    settle(&app);
    ui(&app, |ui| {
        if ui.get_preview() {
            ui.invoke_action("preview".into());
        }
        assert_eq!(ui.get_sidebar_reserved(), 0.0, "editing gets the full 640 px");
    });
    let lib = lead_glyph(&app);
    click(&app, lib.0, lib.1);
    assert!(ui(&app, |ui| ui.get_library_open()));
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    assert!(!ui(&app, |ui| ui.get_library_open()));
    click(&app, 340., 68.);
    key(&app, false, "x");
    assert_eq!(ui(&app, |ui| ui.get_tags().to_string()), "x");
    ui(&app, |ui| ui.window().set_size(slint::PhysicalSize::new(1120, 720)));
    assert!(ui(&app, |ui| ui.get_sidebar_reserved()) > 0.0);
    assert_eq!(ui(&app, |ui| ui.get_tags().to_string()), "x");
}

/// Round 4: at 640 a real press on ☰ opens a drawer with a scrim, never a column, also after the source drawer.
#[test]
fn at_640_the_library_is_never_a_column() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "Narrow", 640);
    let (lib, det) = (lead_glyph(&app), details_glyph(&app));
    let body = pixel(&app, 630.0, 400.0);
    click(&app, det.0, det.1);
    assert!(ui(&app, |ui| ui.get_inspector_open()));
    click(&app, det.0, det.1);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "the opener closes its own drawer");
    assert!(!ui(&app, |ui| ui.get_library_open()), "and the library did not appear by itself");
    assert_eq!(ui(&app, |ui| ui.get_sidebar_reserved()), 0.0, "no column beside the page");
    assert_eq!(pixel(&app, 630.0, 400.0), body);
    click(&app, lib.0, lib.1);
    assert!(ui(&app, |ui| ui.get_library_open()), "a real press on ☰ opens the library");
    assert_eq!(ui(&app, |ui| ui.get_sidebar_reserved()), 0.0, "as a drawer, not a column");
    assert_ne!(pixel(&app, 630.0, 400.0), body, "under a scrim");
}

/// Round 4: Escape closes the open source drawer and the keyboard is on ⓘ afterwards; while editing ⓘ
/// stays on the bar, disabled (drawn dimmer), and neither a press nor Space or Enter on it does anything.
#[test]
fn escape_closes_the_source_drawer_and_the_opener_never_leaves_the_bar() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "Esc", 640);
    let det = details_glyph(&app);
    let bg_rest = glyph_bg(&app, det);
    ui(&app, |ui| ui.invoke_press_bar("details".into()));
    assert!(ui(&app, |ui| ui.get_inspector_open()));
    assert_eq!(ui(&app, |ui| ui.get_opener()), "details", "a drawer is open from ⓘ");
    assert_ne!(glyph_bg(&app, det), bg_rest, "ⓘ stays on the bar, lit, while its drawer is open");
    let ink = glyph_ink(&app, det);
    assert!(ink > 0, "and it is drawn");
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "Escape closes the drawer");
    assert_eq!(glyph_bg(&app, det), bg_rest, "and ⓘ is unlit");
    // The keyboard is on ⓘ: Space activates the focused control, so it opens the drawer again.
    key(&app, false, " ");
    settle(&app);
    assert!(ui(&app, |ui| ui.get_inspector_open()), "after Escape the keyboard focus is on ⓘ (Space presses it)");
    key(&app, false, &SharedString::from(Key::Escape).to_string());
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()));
    assert_eq!(ui(&app, |ui| ui.get_opener()), "", "and the opener is cleared");
    // Editing: ⓘ is still there, disabled.
    ui(&app, |ui| ui.invoke_action("preview".into()));
    settle(&app);
    assert!(ui(&app, |ui| ui.get_details_listed()), "the opener stays on the bar while editing");
    assert!(glyph_ink(&app, det) < ink, "and it is drawn disabled (dimmer)");
    click(&app, det.0, det.1);
    ui(&app, |ui| ui.invoke_press_bar("details".into()));
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "a press on the disabled ⓘ opens nothing");
    // The keyboard is put on ⓘ explicitly, in the editing state, and ⓘ holds it.
    ui(&app, |ui| ui.invoke_focus_bar("details".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "details", "ⓘ holds the keyboard");
    let text = ui(&app, |ui| ui.get_content().to_string());
    key(&app, false, " ");
    key(&app, false, "\n");
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "Space and Enter on the disabled ⓘ open nothing");
    assert_eq!(ui(&app, |ui| ui.get_content().to_string()), text, "and the note's text is unchanged");
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "details", "ⓘ still holds the keyboard");
}

/// Round 5: a remembered focus never outlives its glyph. ⓘ holds the keyboard and leaves the bar (the note
/// is trashed); the keyboard moves to the page; another note with a source brings ⓘ back, and ⓘ does not
/// take the keyboard from the page.
#[test]
fn a_glyph_that_left_the_bar_does_not_take_the_keyboard_when_it_returns() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "First", 640);
    settle(&app);
    let _ = pixel(&app, 1.0, 1.0); // a frame is drawn, so the bar has built ⓘ
    ui(&app, |ui| ui.invoke_focus_bar("details".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "details", "ⓘ holds the keyboard");
    ui(&app, |ui| ui.invoke_action("trash".into()));
    settle(&app);
    let _ = pixel(&app, 1.0, 1.0);
    assert!(!ui(&app, |ui| ui.get_details_listed()), "ⓘ left the bar with the note");
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "", "and the bar forgot it");
    ui(&app, |ui| ui.invoke_focus_content());
    settle(&app);
    let _ = pixel(&app, 1.0, 1.0);
    read_note_with_source(&app, "Second", 640);
    settle(&app);
    let _ = pixel(&app, 1.0, 1.0);
    assert!(ui(&app, |ui| ui.get_details_listed()), "ⓘ is back");
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "", "but it did not take the keyboard");
    key(&app, false, " ");
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "Space does not press ⓘ: the keyboard is still on the page");
}

/// The same, with no frame drawn at all: the bar forgets the keyboard in the update that drops ⓘ, and a
/// returning ⓘ does not find the old focus waiting.
#[test]
fn a_glyph_that_left_the_bar_is_forgotten_with_no_frame_drawn() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "First", 640);
    settle(&app);
    ui(&app, |ui| ui.invoke_focus_bar("details".into()));
    settle(&app);
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "details", "ⓘ holds the keyboard");
    ui(&app, |ui| ui.invoke_action("trash".into()));
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_details_listed()), "ⓘ left the bar with the note");
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "", "and the bar forgot it at once");
    ui(&app, |ui| ui.invoke_focus_content());
    settle(&app);
    read_note_with_source(&app, "Second", 640);
    settle(&app);
    assert!(ui(&app, |ui| ui.get_details_listed()), "ⓘ is back");
    assert_eq!(ui(&app, |ui| ui.get_bar_focused().to_string()), "", "but it did not take the keyboard");
    key(&app, false, " ");
    settle(&app);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "Space does not press ⓘ");
}

/// Round 4: at 1120 the inspector sits beside the page and ⓘ is lit; a press hides it and unlights ⓘ,
/// and a second press restores both. ⓘ's look is always "the inspector is visible".
#[test]
fn details_at_1120_dismisses_and_restores_the_persistent_inspector() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "Wide", 1120);
    let det = details_glyph(&app);
    assert!(ui(&app, |ui| ui.get_inspector_open()), "the inspector is beside the page");
    let lit = glyph_bg(&app, det);
    click(&app, det.0, det.1);
    assert!(!ui(&app, |ui| ui.get_inspector_open()), "a press hides it");
    let unlit = glyph_bg(&app, det);
    assert_ne!(unlit, lit, "and ⓘ is unlit");
    assert_eq!(ui(&app, |ui| ui.get_opener()), "", "no drawer opened, so no opener is kept");
    // The press focused ⓘ and the bar rebuilt it as it unlit: the keyboard is still on it, Space presses it.
    key(&app, false, " ");
    settle(&app);
    assert!(ui(&app, |ui| ui.get_inspector_open()), "Space on the focused ⓘ restores it");
    click(&app, det.0, det.1);
    assert!(!ui(&app, |ui| ui.get_inspector_open()));
    click(&app, det.0, det.1);
    assert!(ui(&app, |ui| ui.get_inspector_open()), "a second press restores it");
    assert_eq!(glyph_bg(&app, det), lit, "and ⓘ is lit again");
    assert_eq!(ui(&app, |ui| ui.get_opener()), "");
}

/// Round 4: the window buttons take a real pointer click (the FocusScope is under the TouchArea).
#[test]
fn a_pointer_click_on_a_window_button_is_a_click() {
    let app = started();
    let _dir = vault(&app);
    read_note_with_source(&app, "Chrome", 1120);
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
    let h = hits.clone();
    ui(&app, move |ui| {
        ui.global::<crate::WindowChrome>().on_toggle_maximize(move || { h.fetch_add(1, std::sync::atomic::Ordering::SeqCst); });
    });
    // The middle of the three 46-wide targets at the right edge, mid-bar.
    click(&app, 1120.0 - 69.0, 26.0);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "a pointer press and release on maximise toggles it");
}
