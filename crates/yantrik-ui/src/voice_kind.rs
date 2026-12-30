//! The kind of a read, decided at the moment it is made (#2179), from what the shell knows: whether it knows an app by that name, and which
//! windows are open. What the bridge says an app is called is not enough, and what cannot be told is of the third kind. The rules are in
//! `yantrik_aloud::looked`.

use yantrik_aloud::Kind;

/// The app ids of the windows open now, from the compositor's own stream; `None` when the shell does not follow it (then nothing is known).
fn open_windows() -> Option<Vec<String>> {
    crate::live_windows::now().map(|(windows, _front)| windows.into_iter().map(|w| w.app_id).collect())
}

/// The kind of `read` (a name the bridge writes), with the app it described, if it described one.
pub(crate) fn when_read(read: &str, app: Option<&str>) -> Kind {
    // An app is the one the shell's own catalogue says it is: the surface id it resolves to (`X-Yantrik-Surface` of the installed entry, or
    // the shell itself), never the name the bridge was given. A name the shell does not resolve is not known.
    let surface = app.and_then(|app| crate::wire::dock::surface_for(app, &crate::apps::Catalogue::shared().get()));
    let open = open_windows();
    yantrik_aloud::looked::kind_when_read(read, surface.as_deref().or(app), surface.is_some(), open.as_deref())
}
