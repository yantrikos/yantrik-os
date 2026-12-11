//! The window: its callbacks bound to commands, and the model drawn for the parts that changed.
//! The only code that writes the window's properties.
//!
//! The two callbacks that answer a key (`input`, `shortcut`) must say accept or reject at once, so
//! they decide from the key and a few facts about the window (`keys.rs`) and hand the rest to a
//! command. Find's bar, the assistant panel and the clipboard are the window's own and stay in
//! it; the model learns of what they ask for through the callbacks.

use slint::private_unstable_api::re_exports::{EventResult, KeyEvent};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use yantrik_app::app::Changed;
use yantrik_app::chrome;
use yantrik_app::cx::Cx;
use yantrik_app::for_mind::HIDDEN;

use crate::command::{Command, Do};
use crate::keys::{self, Pressed};
use crate::selection::{self, LastPress};
use crate::view_panes;
use crate::model::{
    Model, PART_DIALOG, PART_EXPLAIN, PART_FIND, PART_FOCUS, PART_FONT, PART_NOTICE, PART_RAISE,
    PART_COPY, PART_PANES, PART_SCREEN, PART_SEE_THROUGH, PART_TABS,
};
use crate::{SessionTab, Terminal, TerminalApp};

pub fn wire(cx: &Cx<Terminal>) {
    // The shells wake the app through the hub: it needs the core's door, which exists now.
    cx.read(|m| m.hub.clone()).connect(cx.post());
    let ui = cx.ui();
    let acting = cx.clone();
    ui.on_action(move |id| {
        if let Some(d) = Do::of(id.as_str()) {
            acting.run(Command::Do(d));
        }
    });
    ui.on_select_tab(cx.cmd1(Command::SelectTab));
    ui.on_close_tab(cx.cmd1(Command::CloseTab));
    ui.on_resized(cx.cmd2(Command::Resized));
    let measured = cx.clone();
    ui.on_canvas_measured(move |width, height, cell_width, cell_height| {
        measured.run(Command::Canvas { width, height, cell_width, cell_height })
    });
    ui.on_pane_clicked(cx.cmd1(Command::FocusAt));
    // Presses in a row on one cell are a double and a triple press: the window keeps the last.
    let last = std::rc::Rc::new(std::cell::Cell::new(None::<LastPress>));
    let pressed = cx.clone();
    ui.on_pane_pressed(move |pane, row, col| {
        let now = std::time::Instant::now();
        let clicks = selection::clicks(last.get(), now, pane, row, col);
        last.set(Some(LastPress { at: now, pane, row, col, clicks }));
        pressed.run(Command::SelectPress { pane, row, col, clicks });
    });
    let dragged = cx.clone();
    ui.on_pane_dragged(move |pane, row, col| dragged.run(Command::SelectDrag { pane, row, col }));
    ui.on_pane_released(cx.cmd1(Command::SelectRelease));
    ui.on_pane_scrolled(cx.cmd2(Command::ScrollPane));
    ui.on_divider_dropped(cx.cmd2(Command::Divider));
    ui.on_scroll(cx.cmd1(Command::Scroll));
    ui.on_see_through_set(cx.cmd1(|step: i32| Command::SetSeeThrough(Some(crate::see_through::percent_of(step)))));
    ui.on_search(cx.cmd1(|q: SharedString| Command::Search(q.to_string())));
    ui.on_paste_text(cx.cmd1(|t: SharedString| Command::Paste(t.to_string())));
    let keyed = cx.clone();
    ui.on_input(move |event| key(&keyed, &event, true));
    let keyed = cx.clone();
    ui.on_shortcut(move |event| key(&keyed, &event, false));
}

/// What a key is decided from. Only a suggestion the screen still agrees with is a key's: the same
/// check the draw makes, made again now, so a key that comes between a change of the line and the
/// next frame goes to the shell.
pub(crate) fn window_of(m: &Model, finding: bool) -> keys::Window {
    keys::Window {
        asking: m.asking(),
        finding,
        application: m.session().is_some_and(|s| s.application_cursor()),
        rows: m.rows,
        has_shell: m.session().is_some(),
        panes: m.pane_count(),
        ghost: m.tab().is_some_and(|t| crate::ghost::shown(m, t).is_some()),
    }
}

/// A key: the Terminal's own shortcut, a scroll, or bytes for the shell. `typed` is the terminal
/// canvas asking; the shortcut callback answers only for shortcuts.
fn key(cx: &Cx<Terminal>, event: &KeyEvent, typed: bool) -> EventResult {
    let finding = cx.ui().get_show_search();
    let window = cx.read(|m| window_of(m, finding));
    let pressed = if typed { keys::pressed(event, &window) } else { keys::shortcut(event, &window).unwrap_or(Pressed::Ignored) };
    match pressed {
        Pressed::Ignored => return EventResult::Reject,
        Pressed::Command(stroke) => cx.run(stroke),
        Pressed::Find(open) => cx.ui().set_show_search(open),
        Pressed::PasteClipboard => cx.ui().invoke_paste_clipboard(),
    }
    EventResult::Accept
}

pub fn render(ui: &TerminalApp, m: &Model, changed: &Changed) {
    if changed.has(PART_TABS) {
        tabs(ui, m);
    }
    if changed.has(PART_SCREEN) {
        ui.set_suggestions_on(m.suggestions);
        screen(ui, m);
    }
    if changed.has(PART_SCREEN) || changed.has(PART_PANES) {
        view_panes::draw(ui, m);
    }
    if changed.has(PART_COPY) && m.copy.0 > 0 {
        ui.invoke_copy_text(m.copy.1.as_str().into());
    }
    if changed.has(PART_FIND) {
        ui.set_match_count(m.matches.len() as i32);
        ui.set_match_index(if m.matches.is_empty() { 0 } else { m.match_index as i32 + 1 });
        // The query is set only where it differs, so the caret stays where it is.
        if ui.get_query().as_str() != m.query {
            ui.set_query(m.query.as_str().into());
        }
    }
    if changed.has(PART_EXPLAIN) {
        ui.set_explaining(m.explain.working);
        ui.set_explanation(m.explain.text.as_str().into());
    }
    if changed.has(PART_NOTICE) && ui.get_notice().as_str() != m.notice {
        ui.set_notice(m.notice.as_str().into());
    }
    if changed.has(PART_DIALOG) {
        let (heading, said, label) = m.dialog();
        ui.set_close_heading(heading.into());
        ui.set_close_said(said.into());
        ui.set_close_label(label.into());
        // The dialog is drawn only while a question is asking behind it.
        ui.set_confirm_close(m.asking());
    }
    if changed.has(PART_FONT) {
        ui.set_font_size(m.font_size);
    }
    if changed.has(PART_SEE_THROUGH) {
        ui.set_window_see_through(crate::see_through::ground_alpha(m.see_through));
        ui.set_see_through_step(crate::see_through::step_of(m.see_through));
        ui.set_see_through_note(crate::see_through::note(m.see_through, m.alpha_now).into());
        ui.set_see_through_readout(crate::see_through::readout(m.see_through).into());
    }
    // Only once asked: the first render draws every part, and that is no request.
    if changed.has(PART_FOCUS) && m.focus > 0 {
        ui.invoke_focus_terminal();
    }
    if changed.has(PART_RAISE) && m.raises > 0 {
        chrome::bring_back(ui.window());
    }
}

fn tabs(ui: &TerminalApp, m: &Model) {
    let rows: Vec<SessionTab> = m
        .groups
        .iter()
        .map(|g| SessionTab {
            title: view_panes::tab_title(m, g).into(),
            active: m.active_group().is_some_and(|a| a.id == g.id),
            alive: view_panes::tab_alive(m, g),
        })
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(rows)));
}

/// The active shell's screen, its cursor and the status line under it.
fn screen(ui: &TerminalApp, m: &Model) {
    let Some(tab) = m.tab() else {
        ui.set_screen_text("".into());
        ui.set_alive(false);
        ui.set_status(if m.spawning > 0 { "Starting shell\u{2026}" } else { "No sessions" }.into());
        ui.set_directory("".into());
        return;
    };
    if m.for_mind {
        ui.set_screen_text(HIDDEN.into());
        ui.set_alive(tab.session.alive());
        ui.set_status(HIDDEN.into());
        ui.set_directory(HIDDEN.into());
        return;
    }
    let snap = tab.session.snapshot();
    ui.set_directory(tab.facts.cwd.to_string_lossy().into_owned().into());
    ui.set_screen_text(snap.text.into());
    ui.set_alive(snap.alive);
    ui.set_scrollback(snap.scrollback as i32);
    // While a grey suggestion shows, the foot names its key: for the first few times only.
    let teach = crate::ghost::hinting(m) && crate::ghost::shown(m, tab).is_some();
    ui.set_status(
        if snap.alive {
            if teach {
                crate::ghost::HINT.to_string()
            } else if snap.scrollback == 0 {
                "Live shell".to_string()
            } else {
                format!("History \u{b7} {} lines back", snap.scrollback)
            }
        } else {
            snap.exit
                .map(|n| format!("Shell exited \u{b7} status {n}"))
                .unwrap_or_else(|| "Shell ended".into())
        }
        .into(),
    );
}
