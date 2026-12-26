//! The only code that writes the window: the model, drawn, for the parts that changed.

use slint::ComponentHandle as _;
use yantrik_app::app::Changed;
use yantrik_app::cx::Cx;
use yantrik_app::rows;

use crate::command::Command;
use crate::model::Model;
use crate::update::{PART_LIST, PART_PICTURE, PART_WORDS};
use crate::{Resident, ResidentApp, ResidentLabel, ResidentRow};

pub fn wire(cx: &Cx<Resident>, ui: &ResidentApp) {
    ui.on_key(cx.cmd2(|name: slint::SharedString, shift: bool| Command::Key { name: name.to_string(), shift }));
    ui.on_typed(cx.cmd1(|s: slint::SharedString| Command::Text(s.to_string())));
    ui.on_wheel(cx.cmd1(Command::Wheel));
    ui.on_pressed(cx.cmd2(Command::Press));
    ui.on_moved(cx.cmd2(Command::Moved));
    ui.on_released(cx.cmd2(Command::Released));
    ui.on_choose(cx.cmd1(|i: i32| Command::Choose(i.max(0) as usize)));
    ui.on_open_pressed(cx.cmd(|| Command::Open));
    ui.on_focus_changed(cx.cmd1(Command::Focus));
    let sized = cx.clone();
    ui.on_resized(move || {
        let size = sized.ui().window().size();
        sized.run(Command::Size(size.width as usize, size.height as usize));
    });
}

pub fn render(ui: &ResidentApp, m: &Model, changed: &Changed) {
    if changed.has(PART_PICTURE) {
        let (w, h) = m.picture_size();
        if m.pixels().len() == w * h * 4 && m.draws_a_river() {
            // The river is opaque: the one shared way (#2004) drops its alpha, and Slint stores the pixels instead of blending them.
            ui.set_picture(yantrik_ui_kit::picture::hand_over(m.pixels(), w as u32, h as u32));
            ui.set_has_picture(true);
        } else {
            ui.set_has_picture(false);
        }
    }
    if changed.has(PART_WORDS) {
        let words = m.words();
        ui.set_time(words.time.into());
        ui.set_sentence(words.sentence.into());
        ui.set_notice(m.notice().into());
        ui.set_can_open(m.can_open());
        ui.set_at_now(words.at_now);
        let (before, after) = m.entry();
        ui.set_typing(m.typing());
        ui.set_entry_before(before.into());
        ui.set_entry_after(after.into());
        ui.set_prompt(m.prompt().into());
        ui.set_hint(m.hint().into());
        ui.set_list_start(m.list_start() as i32);
        let names: Vec<ResidentLabel> = m
            .labels()
            .into_iter()
            .map(|l| ResidentLabel { x: l.x, y: l.y, name: l.name.into(), time: l.time.into(), warm: l.warm })
            .collect();
        rows::set(ui.get_labels(), names, |l| ui.set_labels(l));
    }
    if changed.has(PART_LIST) {
        let chosen = m.selected();
        let list: Vec<ResidentRow> = m
            .list()
            .into_iter()
            .enumerate()
            .map(|(i, (time, line))| ResidentRow { time: time.into(), line: line.into(), chosen: chosen == Some(i) })
            .collect();
        // The marked row stays on its knot when another is added above it.
        let was = ui.get_list_current();
        let marked = slint::Model::row_data(&ui.get_rows(), was.max(0) as usize);
        let now_at = marked.and_then(|old| list.iter().position(|r| r.time == old.time && r.line == old.line));
        rows::set(ui.get_rows(), list, |l| ui.set_rows(l));
        if let Some(i) = now_at {
            ui.set_list_current(i as i32);
            // Only when the mark's number moved, and the list has the keyboard: the day comes again every 30 s,
            // and a list the person scrolled with the wheel stays where they put it.
            if i as i32 != was && ui.get_list_focused() {
                ui.invoke_show_current();
            }
        }
    }
}
