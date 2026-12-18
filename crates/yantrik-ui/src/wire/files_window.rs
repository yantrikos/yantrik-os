//! The Files workbench still belongs to this session. Its window is a regular
//! client, so labwc can place and minimise it independently of the trusted root.
//! Only the spawned child receives a socket. No pathname, public action or bus
//! message can connect another process to the person's file commands.

use crate::App;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::io::{BufReader, BufWriter, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use yantrik_ipc_contracts::files_window::{Action, Input, View};

const BINARY: &str = "yantrik-files";
/// Kept for show_screen and describe shell only.
pub(crate) const SCREEN_ALIAS: i32 = 8;

struct Session {
    window: Option<Window>,
    listing: u64,
}

struct Window {
    pid: u32,
    send: mpsc::SyncSender<View>,
    sent: Option<u64>,
    reveal: Option<Reveal>,
    described: bool,
    waiting: bool,
    dirty: bool,
}

thread_local! {
    static SESSION: RefCell<Session> = const { RefCell::new(Session { window: None, listing: 1 }) };
}

pub(crate) fn is_open() -> bool {
    SESSION.with_borrow(|s| s.window.is_some())
}

/// Keep the yos screen alias until the person navigates the shell again.
/// The lock screen always takes precedence.
pub(crate) fn described_screen(ui: &App) -> i32 {
    let screen = ui.get_current_screen();
    let files = SESSION.with_borrow(|s| s.window.as_ref().is_some_and(|w| w.described));
    if files && !crate::control::locked_screen(screen) {
        SCREEN_ALIAS
    } else {
        screen
    }
}

pub(super) fn describe_files(active: bool) {
    SESSION.with_borrow_mut(|s| {
        if let Some(w) = s.window.as_mut() {
            w.described = active;
        }
    });
}

pub(crate) fn answer(ui: &App) -> Result<serde_json::Value, String> {
    let raised = open(ui)?;
    let mut answer = serde_json::json!({"showing": "files", "raised": raised});
    if !raised {
        answer["note"] = "Files was requested. Its window is not yet confirmed in front.".into();
    }
    Ok(answer)
}

fn focus() -> bool {
    if let Some(listed) = crate::toplevel_watch::windows() {
        return crate::live_windows::dock_target(&listed, "files", "Files", Some(BINARY))
            .is_some_and(|w| crate::toplevel_watch::activate(w.id));
    }
    crate::windows::present_dock_entry("files", "Files")
}

/// All entry points share this instance. A plain activation must never reload
/// the folder or replace the model beneath a selection.
pub(crate) fn open(ui: &App) -> Result<bool, String> {
    crate::shell_view::refuse_for_mind("files")?;
    if crate::control::locked_screen(ui.get_current_screen()) {
        return Err("Unlock the desktop to open Files.".into());
    }
    if is_open() {
        describe_files(true);
        return Ok(focus());
    }
    let window = spawn(ui).map_err(|why| {
        crate::running::mark_launch_failed("files", BINARY, &why, 0);
        why
    })?;
    SESSION.with_borrow_mut(|s| s.window = Some(window));
    if !ui.get_file_browser_loading() {
        ui.invoke_file_refresh();
    }
    changed(ui);
    // A successful spawn isn't confirmation from the compositor.
    Ok(false)
}

pub(crate) fn show(ui: &App) {
    if let Err(why) = open(ui) {
        tracing::warn!(%why, "Could not open Files");
    }
}

struct Reveal {
    notice: String,
    path: String,
    // Filled only when sending the first settled listing after the request.
    result: Option<bool>,
}

pub(super) fn reveal(ui: &App, notice: &str, folder: &std::path::Path) -> Result<(), String> {
    open(ui)?;
    let path = crate::filebrowser::collapse_home(folder);
    SESSION.with_borrow_mut(|s| {
        if let Some(w) = s.window.as_mut() {
            w.reveal = Some(Reveal {
                notice: notice.into(),
                path: path.clone(),
                result: None,
            });
        }
    });
    ui.invoke_file_navigate_to_path(path.into());
    Ok(())
}

fn spawn(ui: &App) -> Result<Window, String> {
    // No PATH search for a process that will receive the person's file listings.
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(BINARY);
    let mut command = super::dock::launch_command("files", &path, &[], None, None)?;
    let (stream, child_end) = UnixStream::pair().map_err(|e| e.to_string())?;
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let mut child = command
        .env_remove("WAYLAND_SOCKET")
        .env_remove("SLINT_FULLSCREEN")
        .stdin(OwnedFd::from(child_end))
        .spawn()
        .map_err(|e| format!("Could not start Files: {e}"))?;
    let pid = child.id();
    crate::running::clear_launch_failure("files");
    crate::running::mark_launched("files", pid, BINARY);
    let (send, frames) = mpsc::sync_channel::<View>(1);
    std::thread::spawn(move || {
        let mut writer = BufWriter::new(stream);
        for view in frames {
            if serde_json::to_writer(&mut writer, &view).is_err()
                || writer.write_all(b"\n").is_err()
                || writer.flush().is_err()
            {
                break;
            }
        }
        let _ = writer.get_ref().shutdown(Shutdown::Both);
    });
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for message in
            serde_json::Deserializer::from_reader(BufReader::new(reader)).into_iter::<Input>()
        {
            let Ok(input) = message else { break };
            if weak
                .upgrade_in_event_loop(move |ui| receive(&ui, pid, input))
                .is_err()
            {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        let status = child.wait();
        crate::running::mark_exited("files", pid);
        if !matches!(status, Ok(code) if code.success()) {
            tracing::warn!(?status, "Files window exited unexpectedly");
        }
        let _ = slint::invoke_from_event_loop(move || {
            SESSION.with_borrow_mut(|s| {
                if s.window.as_ref().is_some_and(|w| w.pid == pid) {
                    s.window = None;
                }
            });
        });
    });
    Ok(Window {
        pid,
        send,
        sent: None,
        reveal: None,
        described: true,
        waiting: false,
        dirty: false,
    })
}

fn receive(ui: &App, pid: u32, input: Input) {
    let Some(listing) = SESSION.with_borrow(|s| {
        s.window
            .as_ref()
            .filter(|w| w.pid == pid)
            .map(|_| s.listing)
    }) else {
        return;
    };
    if matches!(input.action, Action::Displayed) {
        let acknowledged = SESSION.with_borrow_mut(|s| {
            let w = s.window.as_mut()?;
            if !w.waiting || w.sent != Some(input.listing) {
                return None;
            }
            w.waiting = false;
            let shown = w.reveal.as_ref()?.result?;
            Some((w.reveal.take()?.notice, shown))
        });
        if let Some((id, shown)) = acknowledged {
            super::for_you::folder_displayed(ui, &id, shown);
        }
        flush(ui);
        return;
    }
    if crate::control::locked_screen(ui.get_current_screen()) {
        return;
    }
    if accepts(
        &input.action,
        input.listing == listing,
        ui.get_file_browser_loading(),
    ) {
        describe_files(true);
        super::files_view::apply(ui, input.action);
    }
}

fn accepts(action: &Action, current: bool, loading: bool) -> bool {
    // Old row numbers and names must never apply to a new directory. Allow
    // consecutive edits to the filter while a previous result is in flight.
    matches!(
        action,
        Action::FilterChanged(_)
            | Action::Grid(_)
            | Action::Details(_)
            | Action::CancelOperation
            | Action::DismissNotice
            | Action::NavigateToPath(_)
    ) || (current && !loading)
}

pub(super) fn listing_changed() {
    SESSION.with_borrow_mut(|s| s.listing = s.listing.wrapping_add(1));
}

/// Schedule after the controller releases its RefCell. Coalesce worker progress
/// while the window is drawing. No polling, disk IO or socket writes on Slint.
pub(crate) fn changed(ui: &App) {
    let schedule = SESSION.with_borrow_mut(|s| {
        let Some(w) = s.window.as_mut() else {
            return false;
        };
        let schedule = !w.dirty && !w.waiting;
        w.dirty = true;
        schedule
    });
    if schedule {
        let _ = ui.as_weak().upgrade_in_event_loop(|ui| flush(&ui));
    }
}

fn flush(ui: &App) {
    SESSION.with_borrow_mut(|s| {
        let Some(w) = s.window.as_mut() else { return };
        if w.waiting || !w.dirty {
            return;
        }
        let rows = w.sent != Some(s.listing);
        let view = super::files_view::snapshot(ui, s.listing, rows, super::files::selection());
        if let Some(request) = w.reveal.as_mut() {
            if !view.browser_loading {
                request.result = Some(view.browser_path == request.path && !view.trash_mode);
            }
        }
        if w.send.try_send(view).is_ok() {
            w.sent = Some(s.listing);
            w.waiting = true;
            w.dirty = false;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_click_cannot_act_on_the_next_folder() {
        for action in [
            Action::Delete("same".into()),
            Action::Rename("old".into(), "new".into()),
            Action::MultiSelectClicked(1, false, false),
            Action::Paste,
            Action::EmptyTrash,
        ] {
            assert!(!accepts(&action, false, false));
            assert!(!accepts(&action, true, true));
            assert!(accepts(&action, true, false));
        }
        assert!(accepts(&Action::FilterChanged("more".into()), false, false));
    }
}
