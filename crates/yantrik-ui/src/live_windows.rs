//! The compositor's account of what is on screen, read from its live window stream.
//!
//! `windows::shell_windows` merges the launch registry with what the compositor says is open. That
//! account used to be only a `wlrctl toplevel list` reading, kept for nine seconds
//! (`COMPOSITOR_TTL`) and read by a poll that turns every three. The registry knows processes, and
//! a multi-window app is one process, so a window an app opens or closes by itself — Notes'
//! second and third windows, from Ctrl+Shift+N or its header button — was only seen at the next
//! reading, up to twelve seconds later. The dock's count trailed one window behind: "2" over three
//! Notes windows, "3" after one of them closed, "2" over the last one (VM 520, the #918 run).
//!
//! `toplevel_watch` already follows the compositor's foreign-toplevel stream for Alt+Tab. While it
//! does, its list is the reading: no process is run, and it is as fresh as the compositor's last
//! event. When it does not (no protocol, or not on Wayland), the `wlrctl` reading stays the answer.

use crate::toplevel_watch::TopWindow;
use crate::windows::{self, WindowEntry};

/// The stream's account now, as the window list reads it: the windows, and the app window that
/// was in front most recently. `None` when the stream is not being followed.
pub(crate) fn now() -> Option<(Vec<WindowEntry>, Option<String>)> {
    let listed = crate::toplevel_watch::windows()?;
    Some(from_stream(&listed, &crate::toplevel_watch::recency()))
}

/// `listed` (the stream's windows, in the compositor's order) as the window list's entries, read
/// the way a `wlrctl` line is, so a window has the same id and title whichever source named it.
///
/// The front is the most recently focused window still on the list that is not the shell's own:
/// the `wlrctl` reading kept that window when the person clicked back to the desktop, and so does
/// this, because the taskbar's promise is "most recently focused".
pub(crate) fn from_stream(listed: &[TopWindow], recency: &[String]) -> (Vec<WindowEntry>, Option<String>) {
    let entries: Vec<WindowEntry> = listed
        .iter()
        .filter(|w| !windows::is_shell_surface(w.title.trim()))
        .map(|w| windows::window_entry(w.app_id.trim(), w.title.trim()))
        .collect();
    let front = recency
        .iter()
        .map(|t| t.trim())
        .find(|t| entries.iter().any(|e| e.title == *t))
        .map(str::to_string);
    (entries, front)
}

/// Match the actual app first. Only use the label to choose among its
/// windows. A launcher placeholder or a retitled tab may never match it.
pub(crate) fn dock_target<'a>(
    listed: &'a [TopWindow],
    app: &str,
    label: &str,
    binary: Option<&str>,
) -> Option<&'a TopWindow> {
    let mut candidates = Vec::new();
    let mut best = 0;
    for w in listed {
        let title = w.title.trim();
        let declared = w.app_id.trim();
        if windows::is_shell_surface(title) {
            continue;
        }
        let rank = if windows::shell_app_id(declared, title).eq_ignore_ascii_case(app)
            || (!declared.is_empty() && declared.eq_ignore_ascii_case(app))
        {
            2
        } else if binary.is_some_and(|bin| windows::same_program(bin, declared)) {
            1
        } else {
            continue;
        };
        if rank > best {
            candidates.clear();
            best = rank;
        }
        if rank == best {
            candidates.push(w);
        }
    }
    if let [only] = candidates.as_slice() {
        return Some(*only);
    }
    candidates.into_iter().find(|w| w.title.trim() == label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock_model::{self, LaunchOrder, Pin, Win};
    use crate::running::RunningApp;
    use crate::windows::{OSD_WINDOW_TITLE, SHELL_WINDOW_TITLE};

    fn top(id: u64, app_id: &str, title: &str) -> TopWindow {
        TopWindow { id, title: title.into(), app_id: app_id.into() }
    }

    #[test]
    fn the_dock_reaches_an_outside_app_despite_a_guessed_label_or_retitle() {
        let listed = [top(1, "Other", "Chatgpt"), top(2, "ChatGPT", "ChatGPT")];
        assert_eq!(dock_target(&listed, "chatgpt", "Chatgpt", None), Some(&listed[1]));
        assert_eq!(dock_target(&listed, "chatgpt", "Yesterday", None), Some(&listed[1]));
        assert_eq!(dock_target(&listed, "gone", "Chatgpt", None), None);
    }

    #[test]
    fn the_launch_binary_can_identify_a_different_declared_id() {
        let listed = [top(7, "Editor-stable", "Document 1"), top(8, "other", "Work")];
        assert_eq!(dock_target(&listed, "work", "Work", Some("/opt/editor")), Some(&listed[0]));
        assert_eq!(dock_target(&listed, "work", "Work", Some("/opt/edit")), None);
    }

    #[test]
    fn a_group_does_not_guess_between_windows_or_target_a_shell_surface() {
        let listed = [top(1, "A", "one"), top(2, "A", "two"), top(3, "B", SHELL_WINDOW_TITLE)];
        assert_eq!(dock_target(&listed, "a", "two", None), Some(&listed[1]));
        assert_eq!(dock_target(&listed, "a", "gone", None), None);
        assert_eq!(dock_target(&listed, "b", SHELL_WINDOW_TITLE, None), None);
    }

    /// One Notes process, which is one registry entry whatever number of windows it has.
    fn notes_process() -> Vec<RunningApp> {
        vec![RunningApp { app_id: "notes".into(), pid: 7, binary: "yantrik-notes".into(), since_unix: 0 }]
    }

    /// The dock's count for `app`, from the stream's list as the shell merges and groups it.
    fn badge(listed: &[TopWindow], app: &str) -> usize {
        let (discovered, front) = from_stream(listed, &[]);
        let merged = windows::merge_windows(&notes_process(), discovered, front.as_deref());
        let wins: Vec<Win> = merged
            .into_iter()
            .map(|w| Win { title: w.title, app_id: w.app_id, subtitle: w.subtitle })
            .collect();
        let pins = [Pin { app_id: "notes".into(), label: "Notes".into() }];
        let entries = dock_model::entries(&pins, &wins, None, &mut LaunchOrder::default(), |id, _| id.to_string());
        entries.iter().find(|e| e.app_id == app).map_or(0, |e| e.windows.len())
    }

    /// Three windows of one process are three on the badge, and each one closed is one fewer at
    /// once: the count follows the compositor's list, not the registry's one entry per process.
    #[test]
    fn every_window_of_a_multi_window_app_is_counted_as_it_opens_and_closes() {
        let shell = top(1, "", SHELL_WINDOW_TITLE);
        let notes = |id| top(id, "", "Notes");
        let three = [shell.clone(), notes(2), notes(3), notes(4)];
        assert_eq!(badge(&three, "notes"), 3, "three Notes windows, three on the badge");
        assert_eq!(badge(&[shell.clone(), notes(2), notes(4)], "notes"), 2, "one closed");
        assert_eq!(badge(&[shell, notes(4)], "notes"), 1, "the last one");
    }

    /// The shell's own surfaces are never windows, and the stream's titles read as `wlrctl` lines
    /// read: a window that declares no id is named by its title, one that does keeps the id.
    #[test]
    fn the_stream_is_read_as_the_wlrctl_list_is() {
        let listed = [
            top(1, "", SHELL_WINDOW_TITLE),
            top(2, "", OSD_WINDOW_TITLE),
            top(3, "", " Notes "),
            top(4, "Blender", "(Unsaved) - Blender 4.3.2"),
        ];
        let (entries, _) = from_stream(&listed, &[]);
        let wlrctl: Vec<WindowEntry> =
            [": Notes", "Blender: (Unsaved) - Blender 4.3.2"].iter().map(|l| windows::toplevel_entry(l)).collect();
        assert_eq!(entries, wlrctl);
    }

    /// A shell that did not start the app (it restarted under a running labwc, or an agent opened
    /// it) knows the window only by the `yantrik-notes` it declares, and that lights Notes' pin.
    #[test]
    fn a_window_of_ours_the_shell_did_not_launch_lights_its_pin() {
        let (discovered, _) = from_stream(&[top(1, "", SHELL_WINDOW_TITLE), top(2, "yantrik-notes", "Notes: Handover")], &[]);
        let merged = windows::merge_windows(&[], discovered, None);
        let wins: Vec<Win> =
            merged.into_iter().map(|w| Win { title: w.title, app_id: w.app_id, subtitle: w.subtitle }).collect();
        let pins = [Pin { app_id: "notes".into(), label: "Notes".into() }];
        let entries = dock_model::entries(&pins, &wins, None, &mut LaunchOrder::default(), |id, _| id.to_string());
        assert_eq!(entries.len(), 1, "no second tile: {entries:?}");
        assert!(entries[0].pinned && entries[0].running(), "{entries:?}");
        assert_eq!(entries[0].app_id, "notes");
    }

    /// The front is the app window most recently in front, and not the shell's, nor a window that
    /// has gone since it had focus.
    #[test]
    fn the_front_is_the_most_recently_focused_app_window_still_open() {
        let listed = [top(1, "", SHELL_WINDOW_TITLE), top(2, "", "Notes"), top(3, "", "Weather")];
        let front = |recency: &[&str]| {
            let recency: Vec<String> = recency.iter().map(|t| t.to_string()).collect();
            from_stream(&listed, &recency).1
        };
        assert_eq!(front(&[SHELL_WINDOW_TITLE, "Weather", "Notes"]), Some("Weather".into()), "back on the desktop");
        assert_eq!(front(&["Terminal", "Notes"]), Some("Notes".into()), "a closed window is no one's front");
        assert_eq!(front(&[SHELL_WINDOW_TITLE]), None, "nothing else has had focus");
    }

    /// The window list asks the stream before the `wlrctl` reading, so every reader of it — the
    /// dock, the taskbar, `describe shell` — sees a window as soon as the compositor announces it.
    #[test]
    fn the_window_list_reads_the_stream_first() {
        let src = include_str!("windows.rs");
        let f = &src[src.find("fn compositor_snapshot").expect("the snapshot")..];
        let f = &f[..f.find("\n}\n").expect("its end")];
        let live = f.find("live_windows::now()").expect("the stream is asked");
        let cached = f.find("COMPOSITOR").expect("the wlrctl reading is the fallback");
        assert!(live < cached, "the stream first, the cached reading after:\n{f}");
    }
}
