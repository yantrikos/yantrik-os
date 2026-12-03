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

use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// The longest a describe is waited for, connecting, asking and reading all together.
pub(crate) const DESCRIBE_WITHIN: Duration = Duration::from_secs(2);
/// The most of a window's state the turn is given.
pub(crate) const MOST_STATE: usize = 8 * 1024;
/// The most of an app's reply that is read at all, before anything parses it.
pub(crate) const MOST_REPLY: usize = 64 * 1024;
const MOST_HEADLINE: usize = 400;

/// What the turn is given of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The app's own report of its state: `headline` and the state's text, both data, and the
    /// surface that gave them.
    Surface {
        surface: String,
        headline: String,
        state: String,
    },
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

/// The reading for a window of `app` whose Wayland client is `pid` (as the compositor says):
/// the sources in order, `describe` being how a surface is asked (by the surface's name and the
/// pid it must answer from). Never fails: no source is the title.
pub(crate) fn read_window(
    app: &str,
    pid: i32,
    describe: &dyn Fn(&str, i32) -> Result<serde_json::Value, String>,
) -> Reading {
    // Seam: live eyesight (#1256) is tried here, after the surface, when it exists.
    from_surface(app, pid, describe).unwrap_or(Reading::TitleOnly)
}

fn from_surface(
    app: &str,
    pid: i32,
    describe: &dyn Fn(&str, i32) -> Result<serde_json::Value, String>,
) -> Option<Reading> {
    let surface = surface_name(app)?;
    // The surface the app id *resolves to* is judged, never the id as written: the compositor's
    // private list is an exact match, and the shell's lookup is not.
    if closed_to_reading(&surface, app) || pid <= 0 {
        return None;
    }
    let reply = describe(&surface, pid).ok()?;
    shape(&surface, &reply)
}

/// Whether the state of `surface` (what `app`, the id as written, resolved to) is never read: the
/// shell's own, an app that takes a secret, or any on the compositor's private list. One list
/// (`framework_apps::private_programs`); when it cannot be read, everything is closed.
pub(crate) fn closed_to_reading(surface: &str, app: &str) -> bool {
    use yantrik_ipc_contracts::framework_apps::{by_id, private_programs};
    let private = private_programs();
    let surface = surface.trim().to_lowercase();
    let app = app.trim().to_lowercase();
    if private.is_empty() || surface == "shell" || surface == "yantrik" {
        return true;
    }
    let listed = |name: &str| private.iter().any(|p| p.eq_ignore_ascii_case(name));
    if let Some(framework) = by_id(&surface) {
        if framework.takes_secret || listed(framework.program) {
            return true;
        }
    }
    listed(&surface) || listed(&app) || listed(&format!("yantrik-{surface}"))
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
pub(crate) fn shape(surface: &str, reply: &serde_json::Value) -> Option<Reading> {
    // Cut before anything is formatted: a reply is at most `MOST_REPLY`, and these are cut again.
    let headline: String = reply["summary"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(MOST_HEADLINE * 4)
        .collect();
    let headline = crate::control_ask_window::plain(&headline, MOST_HEADLINE);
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
        surface: surface.to_string(),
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

/// Ok only when the process on the other end of the socket is the window's own client.
pub(crate) fn is_the_windows_own(
    peer: Option<yantrik_ipc_transport::PeerCred>,
    window_pid: i32,
) -> Result<(), String> {
    match peer {
        Some(p) if window_pid > 0 && p.pid == window_pid => Ok(()),
        Some(_) => Err("the window is not the app it says it is".into()),
        None => Err("the app on the surface could not be identified".into()),
    }
}

/// `work`, waited for at most `within` in all. Past that the answer is an error and the thread is
/// left to finish on its own.
pub(crate) fn within<T: Send + 'static>(
    within: Duration,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(within)
        .map_err(|_| "the app did not answer in time".to_string())?
}

/// One line, at most `most` bytes, by `deadline` in all (not per read). A peer that trickles bytes,
/// stays silent or never ends its line is an error.
pub(crate) fn read_line_by(
    stream: &std::os::unix::net::UnixStream,
    most: usize,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("the app did not answer in time".into());
        }
        stream
            .set_read_timeout(Some(left))
            .map_err(|e| e.to_string())?;
        let n = stream
            .take((most + 1 - line.len()) as u64)
            .read(&mut chunk)
            .map_err(|e| format!("read failed ({e})"))?;
        if n == 0 {
            return Err("the app closed without answering".into());
        }
        line.extend_from_slice(&chunk[..n]);
        if let Some(end) = line.iter().position(|b| *b == b'\n') {
            line.truncate(end);
            return Ok(line);
        }
        if line.len() > most {
            return Err("the app's reply is too large".into());
        }
    }
}

/// The live describe: the surface's own socket, one call, [`DESCRIBE_WITHIN`] in all (connecting
/// included, on a thread of its own), the reply read through [`MOST_REPLY`], and only when the
/// process on the socket is the window's own client (`pid`).
pub(crate) fn describe_live(surface: &str, pid: i32) -> Result<serde_json::Value, String> {
    let surface = surface.to_string();
    within(DESCRIBE_WITHIN, move || {
        let deadline = Instant::now() + DESCRIBE_WITHIN;
        let dir = yantrik_ipc_transport::server::socket_dir();
        let address = crate::control_approvals::surface_address(&dir, &surface)
            .ok_or("the app is not answering")?;
        let mut stream = std::os::unix::net::UnixStream::connect(&address)
            .map_err(|e| format!("connect failed ({e})"))?;
        is_the_windows_own(yantrik_ipc_transport::owner::peer_of(&stream), pid)?;
        let request =
            yantrik_ipc_transport::RpcRequest::new("app.describe", serde_json::json!({}), 1);
        stream
            .set_write_timeout(Some(DESCRIBE_WITHIN))
            .map_err(|e| e.to_string())?;
        let line = serde_json::to_string(&request).map_err(|e| e.to_string())? + "\n";
        stream
            .write_all(line.as_bytes())
            .map_err(|e| format!("write failed ({e})"))?;
        let reply = read_line_by(&stream, MOST_REPLY, deadline)?;
        let reply: yantrik_ipc_transport::RpcResponse =
            serde_json::from_slice(&reply).map_err(|e| format!("bad reply ({e})"))?;
        match reply.error {
            Some(e) => Err(e.message),
            None => Ok(reply.result.unwrap_or(serde_json::Value::Null)),
        }
    })
}

#[cfg(test)]
#[path = "ask_window_reading_tests.rs"]
mod tests;
