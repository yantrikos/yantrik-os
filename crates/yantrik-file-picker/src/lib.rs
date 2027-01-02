//! Choosing a file: the desktop's own file picker, over the FileChooser portal.
//!
//! The machine has one file picker, the one the browser's Save and Upload open:
//! `org.freedesktop.portal.FileChooser`, which xdg-desktop-portal-gtk supplies (#33, #379, held
//! by `release-check`). This asks it, from a worker thread, and waits for the person's answer on
//! the request's `Response` signal. When there is no portal to ask — a session without D-Bus, or
//! a machine from before #379 — the caller is told so, in words, and falls back to typing a path.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use zbus::{OwnedVariant, Variant};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";

#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Chosen(PathBuf),
    Cancelled,
    /// No picker could be asked, and why.
    Unavailable(String),
}

/// What the person is asked for.
#[derive(Debug, Clone, Default)]
pub struct Question {
    /// The picker's title: "Save the sheet as CSV".
    pub title: String,
    /// The kind of file first offered: its words, its name patterns, and its media types.
    pub kind: String,
    pub patterns: Vec<String>,
    pub media: Vec<String>,
    /// The name offered when there is no `current` file to suggest.
    pub name: String,
}

/// Ask the person for a file to open. From a worker thread, never from a task zbus or another
/// runtime is running.
pub fn open_file(question: &Question) -> Choice {
    zbus::block_on(ask_async("OpenFile", question, None)).unwrap_or_else(Choice::Unavailable)
}

/// Ask the person where to save, suggesting `current` (its folder and its name). From a worker
/// thread, as [`open_file`].
pub fn save_file(question: &Question, current: Option<&Path>) -> Choice {
    zbus::block_on(ask_async("SaveFile", question, current)).unwrap_or_else(Choice::Unavailable)
}

async fn ask_async(method: &str, question: &Question, current: Option<&Path>) -> Result<Choice, String> {
    let unavailable = |e: zbus::Error| format!("the file picker could not be asked ({e})");
    let conn = zbus::Connection::session().await.map_err(unavailable)?;
    let token = format!("yantrik_{}_{}", std::process::id(), next_token());
    let sender = conn
        .unique_name()
        .ok_or("the file picker could not be asked (no name on the session bus)")?
        .trim_start_matches(':')
        .replace('.', "_");
    // Subscribe to the answer before asking, at the path the portal will answer on, so a quick
    // answer cannot arrive before anyone is listening.
    let request = zbus::Proxy::new(
        &conn,
        DESTINATION,
        format!("{OBJECT}/request/{sender}/{token}"),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(unavailable)?;
    let mut responses = request.receive_signal("Response").await.map_err(unavailable)?;

    let chooser = zbus::Proxy::new(&conn, DESTINATION, OBJECT, "org.freedesktop.portal.FileChooser")
        .await
        .map_err(unavailable)?;
    let mut options: HashMap<&str, Variant> = HashMap::new();
    options.insert("handle_token", Variant::from(token.as_str()));
    options.insert("modal", Variant::from(true));
    let named = question.patterns.iter().map(|p| (0u32, p.clone()));
    let typed = question.media.iter().map(|m| (1u32, m.clone()));
    let filters = vec![
        (question.kind.clone(), named.chain(typed).collect::<Vec<_>>()),
        ("All files".to_string(), vec![(0u32, "*".to_string())]),
    ];
    options.insert("filters", Variant::from(filters));
    if let Some(path) = current {
        if let Some(name) = path.file_name() {
            options.insert("current_name", Variant::from(name.to_string_lossy().into_owned()));
        }
        if let Some(dir) = path.parent() {
            let mut bytes = dir.as_os_str().as_encoded_bytes().to_vec();
            bytes.push(0);
            options.insert("current_folder", Variant::from(bytes));
        }
    } else if method == "SaveFile" {
        options.insert("current_name", Variant::from(question.name.as_str()));
    }
    let _handle: zbus::OwnedObjectPath =
        chooser.call(method, &("", question.title.as_str(), options)).await.map_err(unavailable)?;

    let answer = responses.next().await.ok_or("the file picker closed without answering")?;
    let (code, results): (u32, HashMap<String, OwnedVariant>) =
        answer.body().deserialize().map_err(|e| format!("the file picker's answer could not be read ({e})"))?;
    match code {
        0 => {
            let uris: Vec<String> = results
                .get("uris")
                .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default();
            match uris.first().and_then(|u| path_of_uri(u)) {
                Some(p) => Ok(Choice::Chosen(p)),
                None => Err("the file picker answered with no local file".into()),
            }
        }
        1 => Ok(Choice::Cancelled),
        _ => Err("the file picker ended without a choice".into()),
    }
}

fn next_token() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// `file:///home/p/My%20Sheet.csv` → `/home/p/My Sheet.csv`. Anything not a local file is `None`.
pub fn path_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://localhost/x` and `file:///x` are both local.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(out).ok().map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_uri_is_a_path_with_its_escapes_undone() {
        assert_eq!(path_of_uri("file:///home/p/My%20Sheet.csv"), Some(PathBuf::from("/home/p/My Sheet.csv")));
        assert_eq!(path_of_uri("file://localhost/tmp/a.csv"), Some(PathBuf::from("/tmp/a.csv")));
        assert_eq!(path_of_uri("file:///tmp/%E2%82%AC.csv"), Some(PathBuf::from("/tmp/€.csv")));
        assert_eq!(path_of_uri("https://example.com/a.csv"), None);
        assert_eq!(path_of_uri("file://server/share/a.csv"), None);
        assert_eq!(path_of_uri("file:///bad%2"), None);
    }
}
