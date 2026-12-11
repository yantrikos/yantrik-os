//! The bar's panels (Today, Quick Settings, the power menu, the clipboard, the cheat sheet) opening
//! and closing, and the shell's other overlays closing (the Lens, the launcher, the switcher, the
//! palette).
//!
//! **Opening.** They open from the bar, from keybinds and from the control surface, and the one
//! place all three arrive is the `changed` hook in app.slint that fires `shell-overlay-opened`.
//! Two things happen when it does: the shell comes in front of whatever app window is over it
//! (`raise_shell`, which also marks the shell as covering on purpose), and the clipboard loads its
//! entries.
//!
//! **Closing** (#1653). Every one of those overlays fires `shell-overlay-closed` (the Lens,
//! `lens-closed`) when it closes, whatever closed it. When none of them is still open,
//! `window_stack_live::cover_ended` ends the covering, and the apps the stack says were visible
//! are put back over the desktop, so a closed panel never leaves the desktop over apps the person
//! had open. A choice made in an overlay (an app picked in the switcher or the launcher) tells the
//! stack first, so the close does not put the old front window back over the chosen one. While an
//! approval card waits, closing does nothing: the card owns what is in front.

use slint::ComponentHandle;

use crate::app_context::AppContext;
use crate::App;

/// Whether the Lens, a bar panel, the launcher, the switcher or the palette is open now: the set
/// the mind panel treats as covering (`mind-panel-covered`), checked against it by a test.
fn any_overlay_open(ui: &App) -> bool {
    ui.get_lens_open()
        || ui.get_today_open()
        || ui.get_network_open()
        || ui.get_quick_settings_open()
        || ui.get_battery_popover_open()
        || ui.get_power_menu_open()
        || ui.get_clip_panel_open()
        || ui.get_cheat_sheet_open()
        || ui.get_app_grid_open()
        || ui.get_alt_tab_open()
        || ui.get_command_palette_open()
}

#[cfg(test)]
mod close_hook_tests {
    fn src_of_wire() -> String {
        let src = include_str!("shell_overlays.rs");
        let at = src.rfind("let ended = move ||").expect("the close handler");
        src[at..].chars().take(600).collect()
    }

    /// `any_overlay_open` names every property `mind-panel-covered` names: an overlay added to one
    /// and not the other would let the apps come back over it.
    #[test]
    fn any_overlay_open_names_every_property_the_mind_panel_treats_as_covering() {
        let app = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        let at = app.find("property <bool> mind-panel-covered:").expect("the covering set");
        let expr = &app[at..at + app[at..].find(';').unwrap()];
        let names: Vec<&str> = expr
            .split("root.")
            .skip(1)
            .map(|t| t.split(|c: char| !(c.is_alphanumeric() || c == '-')).next().unwrap())
            .filter(|n| n.ends_with("-open"))
            .collect();
        assert!(names.len() >= 11, "read the set: {names:?}");
        let wire = &src_of_wire();
        assert!(wire.contains("timer_census::upgrade"), "the close hook runs one turn after the close");
        let src = include_str!("shell_overlays.rs");
        let body = &src[src.find("fn any_overlay_open").unwrap()..];
        let body = &body[..body.find("#[cfg(test)]").unwrap()];
        for n in names {
            let getter = format!("get_{}()", n.replace('-', "_"));
            assert!(body.contains(&getter), "any_overlay_open does not name {n}");
        }
    }
}

pub fn wire(ui: &App, ctx: &AppContext) {
    let clip = ctx.clip_history.clone();
    // The Lens, a bar panel, the launcher, the switcher or the palette closed (#1653), however it
    // was closed: the shell stops covering the apps on purpose, so the apps that were visible are
    // visible again. Not while another of them is still open (one closes as the next opens), and
    // not while a card waits (`window_stack_live` leaves that to the card).
    {
        let weak = ui.as_weak();
        // One event-loop turn after the close (as `dock_live` does for the ×): a handler that
        // closes an overlay and shows a screen in the same turn has fed the screen to the stack by
        // then, so the apps are not put back over a screen that is about to be shown.
        let ended = move || {
            let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), |ui| {
                if !any_overlay_open(&ui) {
                    crate::window_stack_live::cover_ended();
                }
            });
        };
        let again = ended.clone();
        ui.on_shell_overlay_closed(move || ended());
        ui.on_lens_closed(move || again());
    }
    let weak = ui.as_weak();
    ui.on_shell_overlay_opened(move |kind| {
        // The panels are drawn by the shell's own window, which sits behind an app window that
        // is in front of it: from Notes the bar's power button "worked" and showed nothing,
        // like the launcher before it (#219). A Wayland client cannot raise itself, so it asks;
        // when the compositor will not, say so where a panel that never appeared can be traced.
        if let Err(why) = crate::windows::raise_shell() {
            tracing::warn!(%kind, %why, "A panel opened, but the shell could not be brought in front of the window over it");
        }
        if kind == "clipboard" {
            if let Some(ui) = weak.upgrade() {
                super::clipboard::refresh_on_open(&ui, &clip);
            }
        }
        if kind == "quick-settings" {
            if let Some(ui) = weak.upgrade() {
                super::audio::refresh_output_name(&ui);
            }
        }
        if kind == "today" {
            if let Some(ui) = weak.upgrade() {
                super::today::refresh_on_open(&ui);
            }
        }
        if kind == "cheat-sheet" {
            if let Some(ui) = weak.upgrade() {
                super::cheat_sheet::refresh_on_open(&ui);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    /// The panels open behind an app window unless something brings the shell forward, and the
    /// clipboard shows last time's search and entries unless something refreshes it. Both are
    /// this one handler's job, for all three ways of opening.
    #[test]
    fn opening_a_panel_brings_the_shell_forward_and_refreshes_the_clipboard() {
        let source = include_str!("shell_overlays.rs");
        // Split, so this test's own text is not what the search finds.
        let start = source.find(concat!("ui.on_shell_overlay_", "opened(")).expect("the opened handler");
        let end = start + source[start..].find("\n    });").expect("its end");
        let handler = &source[start..end];
        assert!(
            handler.contains(concat!("crate::windows::raise_", "shell()")),
            "a panel opening must bring the shell's window forward. Handler as written:\n{handler}"
        );
        assert!(
            handler.contains("refresh_on_open"),
            "the clipboard must refresh its entries when it opens. Handler as written:\n{handler}"
        );
    }

    /// The clipboard used to find out it had been opened by polling the flag every 200 ms.
    #[test]
    fn the_clipboard_no_longer_polls_for_being_opened() {
        let source = include_str!("clipboard.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("Timer"), "a timer watching `clip-panel-open` wakes the shell for nothing; the open hook does this");
    }
}
