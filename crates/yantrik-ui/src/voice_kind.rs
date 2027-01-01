//! The kind of a read, decided at the moment it is made (#2179), from what the shell knows: whether it knows an app by that name, and which
//! windows are open. What the bridge says an app is called is not enough, and what cannot be told is of the third kind. The rules are in
//! `yantrik_aloud::looked`.

use yantrik_aloud::looked::Seen;
use yantrik_aloud::Kind;

/// The app ids of the windows open now, from the compositor's own stream; `None` when the shell does not follow it (then nothing is known).
fn open_windows() -> Option<Vec<String>> {
    crate::live_windows::now().map(|(windows, _front)| windows.into_iter().map(|w| w.app_id).collect())
}

/// Who sent the notifications a describe of the desktop lists (the three newest that are showing), as the shell knows them and not as they call
/// themselves: `email` for the OS's cards of the person's mail, `shell` for a card the desktop's own process posted (`Sender::desktop`, judged by the
/// notifications service from the socket), `other` for every other. `None` when the mirror cannot be read here.
fn notice_senders() -> Option<Vec<String>> {
    crate::wire::notifications::with_mirror(|m| {
        m.showing()
            .into_iter()
            .take(3)
            .map(|n| {
                let id = if crate::notice_inbox::is_mail_card(n) { "email" } else if n.sender.as_ref().is_some_and(|s| s.desktop) { "shell" } else { "other" };
                id.to_string()
            })
            .collect()
    })
}

/// The kind of a read by an agent of its own, for an answer that goes to the person's phone (#2211). A describe goes by its app, every other
/// read by its name alone. A describe of the desktop itself never leaves: it holds the chat on the screen, whatever that chat has read.
pub(crate) fn of_an_agent(read: &str, app: Option<&str>) -> Kind {
    if read != "os_describe" {
        return yantrik_aloud::marks::kind_of(read);
    }
    match app.and_then(|app| crate::wire::dock::surface_for(app, &crate::apps::Catalogue::shared().get())) {
        Some(surface) if surface != "shell" => when_read(read, app, None),
        _ => Kind::WholeChat,
    }
}

/// The kind of `read` (a name the bridge writes), with the app it described, if it described one, and the kind of command it came from, if it was
/// a command's output (`plain`, or anything else).
pub(crate) fn when_read(read: &str, app: Option<&str>, command: Option<&str>) -> Kind {
    // An app is the one the shell's own catalogue says it is: the surface id it resolves to (`X-Yantrik-Surface` of the installed entry, or
    // the shell itself), never the name the bridge was given. A name the shell does not resolve is not known.
    let surface = app.and_then(|app| crate::wire::dock::surface_for(app, &crate::apps::Catalogue::shared().get()));
    let open = open_windows();
    let notices = notice_senders();
    let seen = Seen { known: surface.is_some(), open: open.as_deref(), notices: notices.as_deref(), command };
    yantrik_aloud::looked::kind_when_read(read, surface.as_deref().or(app), &seen)
}
