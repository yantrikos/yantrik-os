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
    // Read again each time the Privacy page opens (it is built then), not once at start.
    let weak = ui.as_weak();
    ui.global::<AskWindowAlwaysState>().on_refresh(move || {
        if let Some(ui) = weak.upgrade() {
            show(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.global::<AskWindowAlwaysState>().on_remove(move |exe, app| {
        if let Err(e) = crate::ask_window_always::remove(exe.as_str(), app.as_str()) {
            tracing::warn!(reason = %e, "a program could not be taken off the Always list");
        }
        if let Some(ui) = weak.upgrade() {
            show(&ui);
        }
    });
}

#[cfg(test)]
mod tests {
    /// L4 of the review of #1513: the list is read when the Privacy page opens, not once at start.
    #[test]
    fn the_list_is_refreshed_when_the_page_opens() {
        let slint = include_str!("../../yantrik-ui-slint/ui/components/ask_window_always.slint");
        assert!(slint.contains("init => { AskWindowAlwaysState.refresh(); }"));
        assert!(slint.contains("callback refresh();"));
        let rust = include_str!("ask_window_always_ui.rs");
        assert!(rust.contains(".on_refresh("));
    }
}
