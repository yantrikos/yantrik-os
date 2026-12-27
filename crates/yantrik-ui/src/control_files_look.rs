//! A first look at a folder or file without a window, a tab or a change of cursor.
//! The path is always held to the Mind's home rules. Even a preview reads private
//! text, so the action is standard and marks the caller's conversation.

use std::fs::{self, File, Metadata};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};
use yantrik_ipc_contracts::home_paths;

use crate::control_files_mind::open_verdict;

const SHOW: usize = 40;
const SCAN: usize = 2048;
const PREVIEW: usize = 120;
const TOGETHER: usize = 3000;
const SINGLE: usize = 12_000;
const WAIT: Duration = Duration::from_secs(3);
// apps/text-editor/src/text/limits.rs. Validate the entire document before returning even one line.
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_LINES: usize = 20_000;

pub(crate) fn run(args: &Value) -> Result<Value, String> {
    let asked = args["path"].as_str().unwrap_or_default().trim();
    if asked.is_empty() || asked.len() > 4096 {
        return Err("Give files_look a path in the home, such as ~/Documents.".into());
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let asked = asked.to_owned();
    // Resolve the caller before leaving the dispatch thread.
    crate::control_taint_scope::mark_read(Some("shell.files_look"))?;
    crate::control_files_cursor::deferred(move || bounded(&asked, home))
}

// A deadline checked between entries alone would not release the caller if a mount
// hung inside stat. Keep a hard ceiling on the number of workers that can be stuck.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

fn bounded(asked: &str, home: PathBuf) -> Result<Value, String> {
    ACTIVE
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then_some(n + 1))
        .map_err(|_| "Other folder reads are still waiting. Try again shortly.")?;
    let slot = Slot;
    let asked = asked.to_owned();
    let (tx, rx) = mpsc::sync_channel(1);
    let deadline = Instant::now() + WAIT;
    std::thread::Builder::new()
        .name("files-look".into())
        .spawn(move || {
            let _slot = slot;
            let _ = tx.send(look(&asked, &home, deadline));
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(WAIT)
        .map_err(|_| "The folder or file did not answer in time.")?
}

fn look(asked: &str, home: &Path, deadline: Instant) -> Result<Value, String> {
    let path = home_paths::expand(asked, home).ok_or("Use an absolute path or ~/… without ..")?;
    let status = home_paths::stat(asked, home);
    if home_paths::is_listable_folder(&status) {
        open_verdict(asked, home)?;
        return folder(&path, home, deadline);
    }
    home_paths::may_read_file(asked, home)?;
    let file = checked_open(&path, home, false)?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    let mut item = describe(&path, &meta);
    preview(&mut item, file, 40, SINGLE);
    item["path"] = json!(path);
    Ok(item)
}

// Resolve links, then check the object actually opened before reading any bytes or names.
// In particular a link swapped between the verdict and open cannot substitute a protected file.
fn checked_open(path: &Path, home: &Path, directory: bool) -> Result<File, String> {
    let real = path.canonicalize().map_err(|e| e.to_string())?;
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | if directory { libc::O_DIRECTORY } else { 0 };
    let file = File::options()
        .read(true)
        .custom_flags(flags)
        .open(&real)
        .map_err(|e| e.to_string())?;
    let held = fs::read_link(fd_path(&file)).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if held != real || (!directory && (!meta.is_file() || meta.nlink() != 1)) {
        return Err("The path changed or is linked.".into());
    }
    let name = held.to_str().ok_or("The path is not UTF-8.")?;
    // stat trims its input. Never accept a verdict for a different spelling of this object.
    if name.trim() != name {
        return Err("The resolved name ends in whitespace.".into());
    }
    if directory {
        open_verdict(name, home)?;
    } else {
        home_paths::may_read_file(name, home)?;
    }
    Ok(file)
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn describe(path: &Path, meta: &Metadata) -> Value {
    let kind = if meta.is_dir() {
        "directory"
    } else if meta.is_file() {
        "file"
    } else if meta.is_symlink() {
        "link"
    } else {
        "other"
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let date = modified
        .and_then(|s| chrono::DateTime::from_timestamp(s as i64, 0))
        .map(|d| d.to_rfc3339());
    json!({"name": path.file_name().unwrap_or_default().to_string_lossy(), "kind": kind,
           "size": meta.len(), "modified": modified, "date": date})
}

fn folder(path: &Path, home: &Path, deadline: Instant) -> Result<Value, String> {
    let dir = checked_open(path, home, true)?;
    let pinned = fd_path(&dir);
    let mut candidates = Vec::new();
    let mut hidden = 0;
    let mut partial = false;
    for (i, entry) in fs::read_dir(&pinned).map_err(|e| e.to_string())?.enumerate() {
        if i == SCAN || Instant::now() >= deadline {
            partial = true;
            break;
        }
        let Ok(entry) = entry else {
            partial = true;
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            hidden += 1;
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let child = path.join(&name);
        if home_paths::is_protected(&child) || home_paths::stat(&child.to_string_lossy(), home)["reason"] == "protected"
        {
            hidden += 1;
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            partial = true;
            continue;
        };
        candidates.push((meta.modified().ok(), name, meta));
    }
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let more = candidates.len().saturating_sub(SHOW);
    let mut left = TOGETHER;
    let mut entries = Vec::new();
    for (_, name, meta) in candidates.into_iter().take(SHOW) {
        let child = path.join(name);
        let mut item = describe(&child, &meta);
        if Instant::now() >= deadline {
            partial = true;
        } else if meta.is_file() && home_paths::may_read_file(&child.to_string_lossy(), home).is_ok() {
            if let Ok(file) = checked_open(&child, home, false) {
                if file
                    .metadata()
                    .is_ok_and(|m| m.dev() == meta.dev() && m.ino() == meta.ino())
                {
                    left -= preview(&mut item, file, 2, left.min(PREVIEW));
                }
            }
        }
        entries.push(item);
    }
    let held = fs::read_link(&pinned).map_err(|e| e.to_string())?;
    if path.canonicalize().as_ref().ok() != Some(&held) {
        return Err("The folder moved during the read.".into());
    }
    Ok(
        json!({"path": path, "kind": "directory", "entries": entries, "more": more, "hidden": hidden, "partial": partial}),
    )
}

// Inspect a bounded byte slice, never decompress an image. A long single line is
// bounded too. Count Unicode characters rather than slicing a multi-byte character.
fn preview(item: &mut Value, file: File, lines: usize, limit: usize) -> usize {
    let size = item["size"].as_u64().unwrap_or_default();
    let mut bytes = Vec::new();
    let bound = if size > MAX_BYTES { 128 * 1024 } else { MAX_BYTES + 1 };
    if file.take(bound).read_to_end(&mut bytes).is_err() {
        return 0;
    }
    if let Ok(dimensions) = imagesize::blob_size(&bytes) {
        item["kind"] = json!("image");
        item["width"] = json!(dimensions.width);
        item["height"] = json!(dimensions.height);
        return 0;
    }
    if size > MAX_BYTES || bytes.len() as u64 != size {
        return 0;
    }
    item["kind"] = json!("binary");
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return 0;
    };
    if text.bytes().filter(|&b| b == b'\n').count() > MAX_LINES
        || text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return 0;
    }
    item["kind"] = json!("text");
    let head: String = text
        .split_inclusive('\n')
        .take(lines)
        .flat_map(str::chars)
        .take(limit)
        .collect();
    let used = head.chars().count();
    item["truncated"] = json!(head.len() < text.len());
    if limit > 0 {
        item["text"] = json!(head);
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn put(path: &Path, data: impl AsRef<[u8]>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn read(home: &Path, path: &str) -> Value {
        look(path, home, Instant::now() + WAIT).unwrap()
    }

    #[test]
    fn the_editor_and_files_guards_apply_to_files_folders_and_aliases() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let outside = tempfile::tempdir().unwrap();
        put(&outside.path().join("other"), "not here");
        symlink(outside.path(), home.join("out")).unwrap();
        for name in [
            ".ssh/id_ed25519",
            ".local/share/yantrik/snippets/snippets.json",
            ".local/share/yantrik/email/draft.json",
            ".local/state/yantrik/email/drafts/composing.json",
            ".local/state/yantrik/notes/drafts/note-today.json",
            ".local/share/yantrik-mind/yantrik-memory.token",
            "Pictures/Screenshots/shot.png",
        ] {
            put(&home.join(name), "not here");
            assert!(
                look(&format!("~/{name}"), home, Instant::now() + WAIT).is_err(),
                "{name}"
            );
        }
        symlink(home.join(".ssh"), home.join("keys")).unwrap();
        symlink(home.join(".ssh/id_ed25519"), home.join("letter")).unwrap();
        for path in [
            "~/keys",
            "~/letter",
            "~/out",
            "~/out/other",
            "~/Pictures/Screenshots",
            "~/../no",
            "relative",
            "missing",
            "~/missing",
            "/etc/hostname",
            "/etc",
        ] {
            assert!(look(path, home, Instant::now() + WAIT).is_err(), "{path}");
        }
        let listing = read(home, "~").to_string();
        for word in ["not here", "letter", "keys", "shot.png"] {
            assert!(!listing.contains(word), "{listing}");
        }
    }

    #[test]
    fn protected_names_count_and_never_appear_in_a_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        for name in [
            "tokens.json",
            "server.pem",
            "id_ed25519",
            "client_secret_1.json",
            "tokens.json.bak",
            ".dot",
        ] {
            put(&h.join(name), "secret");
        }
        put(&h.join("notes.md"), "text\nline two\nnot shown");
        let answer = read(h, "~");
        assert_eq!(answer["hidden"], 5, "{answer}");
        assert_eq!(answer["entries"].as_array().unwrap().len(), 1);
        assert_eq!(answer["entries"][0]["text"], "text\nline two\n");
        for s in ["secret", "tokens", "pem", "not shown", ".dot"] {
            assert!(!answer.to_string().contains(s));
        }
    }

    #[test]
    fn newest_first_both_text_budgets_and_more() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 1..=43 {
            let path = tmp.path().join(format!("file{i}"));
            put(&path, "🐈".repeat(180));
            File::open(&path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(i))
                .unwrap();
        }
        let answer = read(tmp.path(), "~");
        let rows = answer["entries"].as_array().unwrap();
        assert_eq!(rows.len(), SHOW);
        assert_eq!(answer["more"], 3);
        assert_eq!(answer["partial"], false);
        assert_eq!(rows[0]["name"], "file43");
        assert_eq!(rows[0]["size"], 720);
        assert_eq!(rows[0]["modified"], 43);
        assert!(rows[0]["date"].as_str().unwrap().contains("1970-01-01"));
        assert_eq!(rows[39]["name"], "file4");
        let counts: Vec<_> = rows
            .iter()
            .map(|r| r["text"].as_str().unwrap_or("").chars().count())
            .collect();
        assert!(counts.iter().all(|&n| n <= PREVIEW));
        assert_eq!(counts.iter().sum::<usize>(), TOGETHER);
    }

    #[test]
    fn single_file_stops_at_forty_lines_or_a_long_line() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        put(&h.join("file"), "abc\n".repeat(41));
        put(&h.join("file "), "not the same path");
        symlink(h.join("file "), h.join("ambiguous")).unwrap();
        assert!(look("~/ambiguous", h, Instant::now() + WAIT).is_err());
        symlink(h.join("file"), h.join("alias")).unwrap();
        let one = read(h, "~/alias");
        assert_eq!(one["text"], "abc\n".repeat(40));
        assert_eq!(one["truncated"], true);
        put(&h.join("file"), "ä".repeat(SINGLE + 1));
        assert_eq!(read(h, "~/file")["text"], "ä".repeat(SINGLE));
    }

    #[test]
    fn neither_weird_bytes_nor_a_plausible_prefix_leak_as_text() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        put(&h.join("odd"), b"ordinary\nline\ncontrol\x01");
        put(&h.join("binary"), b"ordinary\nline\n\xff");
        put(&h.join("many"), "ordinary\n".repeat(MAX_LINES + 1));
        put(&h.join("large"), "a".repeat(MAX_BYTES as usize + 1));
        put(&h.join("photo.ppm"), "P3\n2 1\n255\n24 82 145 255 180 40\n");
        for name in ["odd", "binary", "many", "large", "photo.ppm"] {
            let item = read(h, &format!("~/{name}"));
            assert!(item.get("text").is_none(), "{name}");
        }
        let photo = read(h, "~/photo.ppm");
        assert_eq!(photo["kind"], "image");
        assert_eq!(photo["width"], 2);
        assert_eq!(photo["height"], 1);
        assert!(!read(h, "~").to_string().contains("ordinary"));
    }

    #[test]
    fn unreadable_entries_still_have_names_and_no_words() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        put(&h.join("one"), "unreadable");
        fs::hard_link(h.join("one"), h.join("two")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(h.join("three")).unwrap();
        let listing = bounded("~", h.to_owned()).unwrap();
        assert_eq!(listing["entries"].as_array().unwrap().len(), 3);
        assert!(!listing.to_string().contains("unreadable"));
        for name in ["one", "two", "three"] {
            assert!(look(&format!("~/{name}"), h, Instant::now() + WAIT).is_err());
        }
        assert_eq!(look("~", h, Instant::now()).unwrap()["partial"], true);
    }

    #[test]
    fn the_action_is_standard_marks_the_conversation_and_defers_the_read() {
        let surface = include_str!("control_files.rs");
        let at = surface.find("\"files_look\"").unwrap();
        let action = &surface[at..surface[at..].find("crate::control_files_look::run").unwrap() + at];
        assert!(action.contains(".risk(\"standard\")"));
        assert!(action.contains("Param::text(\"path\")"));
        let src = include_str!("control_files_look.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        assert!(src.find("mark_read(").unwrap() < src.find("::deferred(").unwrap());
        assert!(!src.contains("open_window") && !src.contains("get_file_browser_path"));
    }
}
