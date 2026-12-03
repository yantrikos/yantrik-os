//! Settings → Privacy & Security: the programs Y Anywhere may read without asking, each with a
//! button that takes it back (`ask_window_always`).

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{App, AlwaysRow, AskWindowAlwaysState};

fn show(ui: &App) {
    let rows: Vec<AlwaysRow> = crate::ask_window_always::list()
        .into_iter()
        .map(|e| AlwaysRow { app: SharedString::from(e.app), exe: SharedString::from(e.exe) })
        .collect();
    ui.global::<AskWindowAlwaysState>().set_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn wire(ui: &App) {
    show(ui);
    let weak = ui.as_weak();
    ui.global::<AskWindowAlwaysState>().on_remove(move |exe| {
        if let Err(e) = crate::ask_window_always::remove(exe.as_str()) {
            tracing::warn!(reason = %e, "a program could not be taken off the Always list");
        }
        if let Some(ui) = weak.upgrade() {
            show(&ui);
        }
    });
}
