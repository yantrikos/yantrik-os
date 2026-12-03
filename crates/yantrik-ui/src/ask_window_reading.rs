//! What Y Anywhere's turn is given of the window (#1498): a [`Reading`], from the first source
//! that has one.
//!
//! 1. **The window's own state.** A Yantrik app answers `app.describe` over its control socket
//!    (the client `app_glance` uses): a headline and the state, as the app reports them. The act
//!    list is left out. The app id the compositor reports is mapped to the surface the shell knows
//!    with `control_approvals::surface_for`, the one function every client uses to resolve a name.
//! 2. **The title.** Anything else, and any describe that fails, times out or says nothing.
//!
//! Live eyesight (#1256: `a11y.now` from #1257, the text reader from #1258) is a later source for
//! windows without a surface. It slots into [`read_window`], between the two above.

use std::time::Duration;

/// The longest a describe is waited for.
pub(crate) const DESCRIBE_WITHIN: Duration = Duration::from_secs(2);
/// The most of a window's state the turn is given.
pub(crate) const MOST_STATE: usize = 8 * 1024;
const MOST_HEADLINE: usize = 400;

/// What the turn is given of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The app's own report of its state: `headline` and the state's text, both data.
    Surface { headline: String, state: String },
    /// The title only.
    TitleOnly,
}

impl Reading {
    /// What the reply to `yantrik-y` says was read.
    pub(crate) fn sees(&self) -> &'static str {
        match self {
            Reading::Surface { .. } => "state",
            Reading::TitleOnly => "title",
        }
    }
}

/// The reading for a window of `app`: the sources in order, `describe` being how a surface is
/// asked (by the surface's name). Never fails: no source is the title.
pub(crate) fn read_window(
    app: &str,
    describe: &dyn Fn(&str) -> Result<serde_json::Value, String>,
) -> Reading {
    // Seam: live eyesight (#1256) is tried here, after the surface, when it exists.
    from_surface(app, describe).unwrap_or(Reading::TitleOnly)
}

fn from_surface(
    app: &str,
    describe: &dyn Fn(&str) -> Result<serde_json::Value, String>,
) -> Option<Reading> {
    let surface = surface_name(app)?;
    let reply = describe(&surface).ok()?;
    shape(&reply)
}

/// The surface a window's app answers on: the shell's own resolution against what is installed,
/// then against the entries compiled into this build (our apps' names whatever is installed).
pub(crate) fn surface_name(app: &str) -> Option<String> {
    crate::control_approvals::surface_for(app).or_else(|| {
        let key = app.trim().to_lowercase();
        crate::wire::dock::surface_for(&key, &crate::surfaces::shipped())
    })
}

/// A describe's headline and state as a reading, or `None` when it holds neither.
pub(crate) fn shape(reply: &serde_json::Value) -> Option<Reading> {
    let headline =
        crate::control_ask_window::plain(reply["summary"].as_str().unwrap_or(""), MOST_HEADLINE);
    let state = match &reply["state"] {
        serde_json::Value::Null => String::new(),
        serde_json::Value::Object(o) if o.is_empty() => String::new(),
        serde_json::Value::Array(a) if a.is_empty() => String::new(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    if headline.is_empty() && state.is_empty() {
        return None;
    }
    Some(Reading::Surface {
        headline,
        state: cap(&state, MOST_STATE),
    })
}

/// `text` cut to at most `most` bytes at a line boundary (a character boundary when one line is
/// longer), with a last line saying so.
pub(crate) fn cap(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    let head = head.rfind('\n').map(|i| &head[..i]).unwrap_or(head);
    format!("{head}\n(cut here: the rest of the state is not shown)")
}

/// Text that cannot close or open the mark it sits in.
pub(crate) fn defang(text: &str) -> String {
    text.replace('<', "\u{2039}").replace('>', "\u{203a}")
}

/// The live describe: the surface's own socket, one call, [`DESCRIBE_WITHIN`].
pub(crate) fn describe_live(surface: &str) -> Result<serde_json::Value, String> {
    let dir = yantrik_ipc_transport::server::socket_dir();
    let address = crate::control_approvals::surface_address(&dir, surface)
        .ok_or("the app is not answering")?;
    yantrik_ipc_transport::SyncRpcClient::new(&address)
        .with_timeout(DESCRIBE_WITHIN)
        .call("app.describe", serde_json::json!({}))
        .map_err(|e| e.message)
}

#[cfg(test)]
#[path = "ask_window_reading_tests.rs"]
mod tests;
