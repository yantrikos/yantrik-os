//! Window switcher â€” focus a window by title via wlrctl, or put away the one in front â€” and the
//! taskbar entry's own menu.

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::app_context::AppContext;
use crate::wire::{dock, pins};
use crate::{App, YMenuAction};

/// Focus the window with this title, restoring it first if it was minimized.
///
/// # The bug this carries the fix for
///
/// This used to run `wlrctl toplevel focus <title>`, and wlrctl's matchspec says a match with no
/// key "is assumed to be an app_id". Our Slint windows set a title and no wayland app_id at all,
/// so every click on a taskbar entry asked the compositor to focus an app_id that did not exist,
/// matched nothing, and returned success. Clicking the taskbar did nothing, quietly, for every
/// window â€” the result was discarded with `let _` so nothing was even logged.
///
/// The key is now given explicitly. `wlrctl` is also waited on rather than spawned and forgotten,
/// so a failure can be reported instead of vanishing.
pub fn wire(ui: &App, ctx: &AppContext) {
    crate::toplevel_watch::start();
    let shell = ui.as_weak();
    ui.on_switch_window(move |title| switch_to(&shell, &title));

    // The taskbar entry: the window in front is put away, as on every other desktop's taskbar,
    // and clicking it again brings it back. "In front" means when the button went down, which
    // only the compositor's order of events can say (`toplevel_watch`). Anything else is the
    // same switch as above.
    let shell = ui.as_weak();
    ui.on_taskbar_window_clicked(move |title, app_id| {
        // A screen of the shell (Files, Settings â€¦): in front, the click puts it away; otherwise it
        // shows it (#1591). Not a toplevel, so the compositor knows nothing of it.
        if let Some(ui) = shell.upgrade() {
            if let Some(screen) = screen_of_entry(&ui, &title, Some(&app_id)) {
                // From the one stack (#1653): in front â†’ put away; anything else â†’ bring to the top.
                use yantrik_shell_core::window_stack::Click as Rule;
                // Minimised only when the compositor agrees the shell is what the person sees: a
                // window drawn over the screen is not something to "put away" (#1653).
                let followed = crate::toplevel_watch::followed();
                let rule = crate::window_stack_live::click_screen(screen)
                    .map(|c| {
                        crate::window_stack_live::click_agreed(
                            c,
                            followed,
                            // The shell was in front BEFORE the click: the dock is in the shell's
                            // window, so the click itself makes the shell the activated window.
                            crate::toplevel_watch::shell_was_in_front(),
                        )
                    })
                    .map(|c| match c {
                        Rule::Minimise => super::open_screens::Click::Minimise,
                        Rule::BringToTop => super::open_screens::Click::Show,
                    });
                match rule.or_else(|| super::open_screens::click(&super::open_screens::current(), screen)) {
                    Some(super::open_screens::Click::Minimise) => {
                        // Put away: the shell goes to the desktop and the screen stays open.
                        ui.set_current_screen(1);
                        ui.invoke_navigate(1);
                        super::dock_live::refresh(&ui, true);
                    }
                    Some(super::open_screens::Click::Show) => {
                        super::open_screens::show(screen);
                    }
                    None => {}
                }
                return;
            }
        }
        let Some(listed) = crate::toplevel_watch::windows() else {
            // No live protocol. Use a fresh compositor reading, not a launch placeholder.
            if !crate::windows::present_dock_entry(&app_id, &title) {
                tracing::warn!(app = %app_id, "no compositor window for dock entry");
            }
            return;
        };
        let apps = crate::running::running();
        let binary = apps.iter().find(|a| a.app_id == app_id.as_str()).map(|a| a.binary.as_str());
        let Some(w) = crate::live_windows::dock_target(&listed, &app_id, &title, binary) else {
            tracing::warn!(app = %app_id, "dock entry no longer identifies a live window");
            return;
        };
        let front = crate::toplevel_watch::was_in_front(w.id);
        let put_away = crate::window_stack_live::click_app(w.id).map_or(front, |rule| {
            crate::window_stack_live::click_agreed(rule, true, front)
                == yantrik_shell_core::window_stack::Click::Minimise
        });
        if put_away {
            if !crate::toplevel_watch::minimize(w.id) {
                tracing::warn!(window = w.id, "could not put away the selected window");
            }
        } else {
            crate::window_stack_live::app_brought_forward(w.id);
            if !crate::toplevel_watch::activate(w.id) {
                tracing::warn!(window = w.id, "could not activate the selected window");
            }
        }
    });

    // The entry's right-click menu (#232). The rows are built here rather than in the .slint
    // because one of them â€” the pin â€” depends on state only Rust can read, and because every id
    // is a `shell` control action's name, which is what keeps the menu from being a second path.
    {
        let weak = ui.as_weak();
        let catalogue = ctx.installed_apps.clone();
        ui.on_window_menu(move |title, app_id, x, y| {
            let Some(ui) = weak.upgrade() else { return };
            let id = app_id.as_str();
            // A screen's entry is the shell, not a window: none of the window verbs would reach it.
            if id.starts_with(crate::control::SCREEN_ENTRY_PREFIX) {
                return;
            }
            let installed = catalogue.get();
            let pinned = if !id.is_empty() && pins::is_pinnable(id) {
                let is = pins::is_pinned(id);
                // Offered only where a pin could mean something: one already there, so it can
                // be taken off, or an app that can actually launch â€” a pin for something that
                // cannot open is a START tile that does nothing, which `publish` filters out
                // and `pin_app` refuses for the same reason.
                if is || dock::is_launchable(&pins::pin_id(id), &installed) {
                    Some(is)
                } else {
                    None
                }
            } else {
                None
            };
            ui.set_taskbar_menu_actions(ModelRc::new(VecModel::from(menu_rows(pinned))));
            ui.set_taskbar_menu_title(title.clone());
            ui.set_taskbar_menu_app_id(app_id.clone());
            ui.set_taskbar_menu_x(x);
            ui.set_taskbar_menu_y(y);
            ui.set_taskbar_menu_open(true);
        });
    }

    {
        let weak = ui.as_weak();
        let catalogue = ctx.installed_apps.clone();
        ui.on_window_menu_action(move |id, title, app_id| {
            let Some(ui) = weak.upgrade() else { return };
            // The same resolution the control surface's own window verbs run. The title the
            // taskbar showed came from a snapshot up to nine seconds old, so it is resolved
            // against what is open now exactly like anything a caller types â€” and `close` keeps
            // `window_to_close`'s refusals: no coin toss on an ambiguous name, never the shell.
            let result = match id.as_str() {
                // A screen of the shell closed from the dock's menu leaves the open list (#1591);
                // it is no toplevel, so there is nothing for the compositor to close.
                "close_window" if app_id.starts_with(crate::control::SCREEN_ENTRY_PREFIX) => {
                    let name = app_id.trim_start_matches(crate::control::SCREEN_ENTRY_PREFIX);
                    match crate::control::screen_id_of(name) {
                        Some(screen) => {
                            super::open_screens::close(screen);
                            if ui.get_current_screen() == screen {
                                // Leave the closed screen's frame: the screen first, then the
                                // handler, as the Ã— does.
                                ui.set_current_screen(1);
                                ui.invoke_navigate(1);
                            }
                            super::dock_live::refresh(&ui, true);
                            Ok(())
                        }
                        None => Err(format!("`{name}` is not a screen of the shell")),
                    }
                }
                "close_window" => crate::windows::window_to_close(&title, &crate::windows::addressable_titles())
                    .and_then(|t| crate::windows::close(&t)),
                "minimise_window" => crate::windows::window_named(&title, &crate::windows::addressable_titles())
                    .and_then(|t| crate::windows::minimise(&t)),
                "maximise_window" => crate::windows::window_named(&title, &crate::windows::addressable_titles())
                    .and_then(|t| crate::windows::maximise(&t)),
                "pin_app" => {
                    // The toggle, which is what the row's label promised when the menu was
                    // built, and the same function the `pin_app` action ends in.
                    pins::toggle(&app_id);
                    pins::publish(&ui, &catalogue.get());
                    Ok(())
                }
                other => Err(format!("the taskbar menu has no action `{other}`")),
            };
            if let Err(why) = result {
                // The window the menu was opened over is simply gone, usually: the poll had it,
                // the compositor no longer does.
                tracing::warn!(
                    action = %id, window = %title, reason = %why,
                    "the taskbar menu's action did not run"
                );
            }
        });
    }
}

/// The menu's rows. `pinned` is `None` when no pin row belongs on this menu at all; otherwise it
/// says which way the row reads.
///
/// Every id is the name of a `shell` control action â€” `close_window`, `minimise_window`,
/// `maximise_window`, `pin_app` â€” so what a pointer can choose and what a mind can ask for are
/// the same verbs, graded the same way and ending in the same functions.
/// Bring the window called `title` forward, or the shell for one of its own screens' entries.
fn switch_to(shell: &slint::Weak<App>, title: &str) {
    // The log says the app, never the title: a title can be a mail's subject or a page's name.
    let app = app_of(shell, title);
    tracing::info!(app = %app, "Switching to window");

    // The entry for one of the shell's own screens (Files, Settings â€¦) is the shell itself:
    // there is no toplevel by that title to focus, so bring the shell forward instead.
    // One path for showing a screen: `open_screens::show`, which switches to it and raises the shell.
    if let Some(screen) = shell.upgrade().and_then(|ui| screen_of_entry(&ui, title, None)) {
        if !super::open_screens::show(screen) {
            tracing::warn!(app = %app, "could not show the screen for its dock entry");
        }
        return;
    }

    // wlrctl exits non-zero when nothing matched, which is the interesting case: the taskbar
    // is showing a window the compositor does not have under that name.
    if !crate::windows::present(title) {
        tracing::warn!(
            app = %app,
            "no window matched that title; the taskbar and the compositor disagree"
        );
    }
}

/// The app of the taskbar entry titled `title`, for the log (`unknown` when the shell or the entry is gone).
fn app_of(shell: &slint::Weak<App>, title: &str) -> String {
    use slint::Model;
    shell
        .upgrade()
        .and_then(|ui| ui.get_window_list().iter().find(|w| w.title == title).map(|w| w.app_id.to_string()))
        .unwrap_or_else(|| "unknown".to_string())
}

/// The screen id of the taskbar entry titled `title`, when it is one of the shell's own screens.
fn screen_of_entry(ui: &App, title: &str, app: Option<&str>) -> Option<i32> {
    use slint::Model;
    let entry = ui
        .get_window_list()
        .iter()
        .find(|w| {
            w.title == title && w.app_id.starts_with(crate::control::SCREEN_ENTRY_PREFIX)
                && app.is_none_or(|id| crate::dock_model::dock_id(&w.app_id) == id)
        })?;
    crate::control::screen_id_of(entry.app_id.trim_start_matches(crate::control::SCREEN_ENTRY_PREFIX))
}

fn menu_rows(pinned: Option<bool>) -> Vec<YMenuAction> {
    let row = |id: &str, label: &str| YMenuAction {
        id: id.into(),
        label: label.into(),
        ..Default::default()
    };
    let mut rows = vec![
        // The one verb here that can cost work, wearing the colour the kit gives it. Closing is
        // still a request â€” an app with unsaved work may answer with its own dialog and stay â€”
        // but it is the row that reads as dangerous, so it looks like it.
        YMenuAction { is_danger: true, ..row("close_window", "Close window") },
        // "Minimise", not "Minimise / Restore": restoring is clicking the entry itself, which
        // is what it has always been, and the list carries no state to toggle a label against.
        row("minimise_window", "Minimise"),
        // "Maximise", not "Maximise / Restore": wlrctl 0.2.2 has no unmaximize and `toplevel
        // list` reports no state, so a label that promised a toggle would be guessing.
        row("maximise_window", "Maximise"),
    ];
    if let Some(pinned) = pinned {
        // The divider exists to separate the pin from the window verbs, so it is only drawn
        // when a pin is â€” a separator with nothing under it is a line at the bottom of a menu.
        if let Some(last) = rows.last_mut() {
            last.separator_after = true;
        }
        rows.push(row("pin_app", if pinned { "Unpin from START" } else { "Pin to START" }));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu is a view of the control surface, not a second path beside it (#232): every
    /// row's id is an action `yos act shell` can run. An id nothing on the surface answers would
    /// be a verb only a pointer could use â€” the divergence the menu must not add.
    #[test]
    fn every_row_is_a_shell_action_name() {
        let known = ["close_window", "minimise_window", "maximise_window", "pin_app"];
        for pinned in [None, Some(false), Some(true)] {
            for row in menu_rows(pinned) {
                assert!(
                    known.contains(&row.id.as_str()),
                    "the taskbar menu offers `{}`, which is no `shell` action",
                    row.id
                );
            }
        }
    }

    /// What the rows say: close wears the danger colour, the pin reads the way it will act, and
    /// the divider is only there when a pin is below it.
    #[test]
    fn the_rows_say_what_they_do() {
        let rows = menu_rows(Some(false));
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Close window", "Minimise", "Maximise", "Pin to START"]);
        assert!(rows[0].is_danger, "Close is the row that can cost work; it wears the colour");
        assert!(
            rows[2].separator_after && !rows[3].separator_after,
            "the divider separates the pin from the window verbs, and only them"
        );

        assert_eq!(menu_rows(Some(true)).last().unwrap().label, "Unpin from START");

        // An app that can carry no pin gets the three window verbs and no dangling divider.
        let rows = menu_rows(None);
        assert_eq!(rows.len(), 3);
        assert!(!rows.iter().any(|r| r.separator_after));
    }
}
