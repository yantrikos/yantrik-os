//! The window: its callbacks bound to commands, and how it is drawn.

pub mod listing;
pub mod page;
pub mod render;
pub mod scroll;

use slint::{ComponentHandle as _, SharedString};
use yantrik_app::app::WindowId;
use yantrik_app::cx::Cx;

use crate::command::{Command, WindowAction};
use crate::{Notes, NotesApp};

/// Binds a window's callbacks. Every command says which window it came from, so it acts on that
/// window's note and view. Where a callback carries no value, the window's own fields are read
/// here and the command carries them: the model is told what the window shows, and never reads
/// the window itself.
pub fn wire(cx: &Cx<Notes>, ui: &NotesApp, window: WindowId) {
    let here = move |command: Command| Command::From { window, command: Box::new(command) };
    let (run, weak) = (cx.clone(), ui.as_weak());
    ui.on_action(move |id: SharedString| {
        let path = || weak.upgrade().map(|ui| ui.get_path().to_string()).unwrap_or_default();
        if let Some(action) = WindowAction::parse(&id, path) {
            run.run(here(Command::Window(action)));
        }
    });
    // A note opened from the list hands the page the keyboard, even from the search field.
    let (run, weak) = (cx.clone(), ui.as_weak());
    ui.on_choose(move |id: SharedString| {
        if let Some(ui) = weak.upgrade() {
            ui.set_page_grab(ui.get_page_grab().wrapping_add(1));
        }
        run.run(here(Command::Window(WindowAction::open(&id))));
    });
    ui.on_tick(cx.cmd1(move |line: i32| here(Command::Window(WindowAction::Tick(line.max(0) as usize)))));
    ui.on_write_at(cx.cmd1(move |line: i32| here(Command::Window(WindowAction::WriteAt(line.max(0) as usize)))));
    ui.on_open_named(cx.cmd1(move |id: SharedString| here(Command::Window(WindowAction::open(&id)))));
    // Links drawn in the words of a block carry the note's file name, percent-encoded.
    ui.on_open_linked(cx.cmd1(move |url: SharedString| {
        here(Command::Window(WindowAction::open(&render::note_id_of(&url))))
    }));
    ui.on_page_scrolled(|key, offset, view, content| match scroll::PageKey::from_code(key) {
        Some(key) => scroll::scrolled(key, offset, view, content),
        None => offset,
    });
    ui.on_edited(cx.cmd1(move |text: SharedString| here(Command::Edit(text.to_string()))));
    ui.on_activated(cx.cmd(move || here(Command::Activated)));
    let (run, weak) = (cx.clone(), ui.as_weak());
    ui.on_filter(move || {
        if let Some(ui) = weak.upgrade() {
            let (folder, query) = (ui.get_folder().to_string(), ui.get_query().to_string());
            run.run(here(Command::Filter { folder, query }));
        }
    });
    let (run, weak) = (cx.clone(), ui.as_weak());
    ui.on_metadata(move || {
        if let Some(ui) = weak.upgrade() {
            let (notebook, tags) = (ui.get_notebook().to_string(), ui.get_tags().to_string());
            run.run(here(Command::Metadata { notebook, tags }));
        }
    });
    let (run, weak) = (cx.clone(), ui.as_weak());
    ui.on_view_changed(move || {
        if let Some(ui) = weak.upgrade() {
            run.run(here(Command::ViewSynced { focus_mode: ui.get_focus_mode(), dialog: ui.get_dialog() }));
        }
    });
}
