//! The shell's side of the ask: the picture's file, and the two calls.
//!
//! This program never calls a model. It writes the picture of the one window to a file only the
//! person can read, in their `XDG_RUNTIME_DIR`, and asks the shell (which owns the Mind turn) with
//! `ask_about_window`; it then polls `ask_about_window_read` for the answer as it grows. The shell
//! opens the file by descriptor without following links, audits the capture, and removes the file
//! after the turn. The shell answers only the installed `yantrik-y` (the kernel's word, by pid and
//! `/proc/<pid>/exe`), so these calls are the one door a picture goes in by.

use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::flow::Picture;
use crate::flow::Sees;

/// The name every picture file starts with, so the shell can tell its own from any other.
pub const PREFIX: &str = "yantrik-y-";

/// The most characters of the question, and of the title, that are sent.
pub const MOST_QUESTION: usize = 600;
pub const MOST_TITLE: usize = 300;

/// The person's runtime directory, only if it can be trusted to hold a secret: absolute, ours,
/// and writable by no one else.
pub fn runtime_dir() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or("XDG_RUNTIME_DIR is not set")?;
    check_dir(&dir, unsafe { libc::geteuid() })?;
    Ok(dir)
}

fn check_dir(dir: &Path, uid: u32) -> Result<(), String> {
    if !dir.is_absolute() {
        return Err("XDG_RUNTIME_DIR is not an absolute path".into());
    }
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|e| format!("XDG_RUNTIME_DIR cannot be read ({e})"))?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err("XDG_RUNTIME_DIR is not a private directory of ours".into());
    }
    Ok(())
}

/// A file (not a link) owned by `uid` and not writable by group or others, with every directory
/// above it, up to `/`, a real directory (not a link) of `uid` closed the same way. The same rule
/// as [`check_dir`], for a file the bundle ships (`uid` 0).
pub fn check_owned_file(file: &Path, uid: u32) -> Result<(), String> {
    check_owned_file_below(file, uid, Path::new("/"))
}

/// [`check_owned_file`], with the directories checked from the file's own up to `top` (included).
pub fn check_owned_file_below(file: &Path, uid: u32, top: &Path) -> Result<(), String> {
    if !file.is_absolute() {
        return Err("not an absolute path".into());
    }
    let meta = std::fs::symlink_metadata(file).map_err(|e| format!("cannot be read ({e})"))?;
    if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err("not a closed file of the owner".into());
    }
    check_dirs_above(file.parent().ok_or("no directory")?, uid, top)
}

/// Every entry of `dir` is a regular file (not a link, not a directory), owned by `uid` and not
/// writable by group or others.
pub fn check_entries(dir: &Path, uid: u32) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{} cannot be read ({e})", dir.display()))?;
        let meta = std::fs::symlink_metadata(e.path())
            .map_err(|e| format!("an entry cannot be read ({e})"))?;
        if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
            // Said by name of the font file, which is the OS's own.
            return Err(format!(
                "{} is not a closed file of the owner",
                e.path().display()
            ));
        }
    }
    Ok(())
}

/// `dir` and every directory above it up to `top` (included): each a real directory (not a link),
/// owned by `uid`, not writable by group or others.
pub fn check_dirs_above(dir: &Path, uid: u32, top: &Path) -> Result<(), String> {
    if !dir.is_absolute() {
        return Err("not an absolute path".into());
    }
    for d in dir.ancestors() {
        let dm =
            std::fs::symlink_metadata(d).map_err(|e| format!("directory {} ({e})", d.display()))?;
        if !dm.is_dir() || dm.uid() != uid || dm.mode() & 0o022 != 0 {
            return Err(format!("directory {} is not closed to others", d.display()));
        }
        if d == top {
            return Ok(());
        }
    }
    Ok(())
}

/// Premultiplied ARGB8888 (B, G, R, A in memory) as straight RGBA, row by row.
pub fn to_rgba(p: &Picture) -> Option<Vec<u8>> {
    let (w, h, stride) = (p.width as usize, p.height as usize, p.stride as usize);
    if w == 0 || h == 0 || stride < w.checked_mul(4)? || p.bytes.len() < stride.checked_mul(h)? {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for row in p.bytes.chunks_exact(stride).take(h) {
        for px in row[..w * 4].chunks_exact(4) {
            let (b, g, r, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
            let un = |c: u32| {
                if a == 0 {
                    0
                } else {
                    ((c * 255 + a / 2) / a).min(255) as u8
                }
            };
            out.extend_from_slice(&[un(r), un(g), un(b), a as u8]);
        }
    }
    Some(out)
}

/// The picture as a PNG file in `dir`: created new (never over anything, never through a link),
/// mode 0600. Returns its path and the sha256 (hex) of the bytes written, which the ask carries so
/// the shell can tell this file from one swapped in by name.
pub fn write_picture(dir: &Path, p: &Picture) -> Result<(PathBuf, String), String> {
    let rgba = to_rgba(p).ok_or("the picture is not the size it says")?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let path = dir.join(format!("{PREFIX}{}-{nanos}.png", std::process::id()));
    // Encoded in memory first, so the hash is of exactly the bytes the file holds.
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, p.width, p.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(&rgba))
            .map_err(|e| format!("the picture could not be encoded ({e})"))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
        .map_err(|e| format!("the picture's file could not be made ({e})"))?;
    if let Err(e) = file.write_all(&png_bytes).and_then(|_| file.flush()) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("the picture could not be written ({e})"));
    }
    Ok((path, digest(&png_bytes)))
}

/// The sha256 of `bytes`, as lowercase hex.
pub fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Remove a picture file this program made. Only one of ours, in the runtime directory.
pub fn remove_picture(path: &Path) {
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(PREFIX))
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Remove every picture file of ours an earlier run left (a crash between the write and the
/// shell's removal). Called at start, before anything is captured.
pub fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with(PREFIX)
            && name.ends_with(".png")
            && e.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// What the shell says of a turn so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub text: String,
    pub done: bool,
    /// A line from the shell that is not the answer: what the mind could and could not see, or
    /// why there is no answer.
    pub note: String,
    /// What the shell read of the window, once the turn has read it (the scope line comes with
    /// the turn's first progress): `None` while it is still reading, and for an older shell.
    pub sees: Option<Sees>,
}

pub fn reading_of(reply: &serde_json::Value) -> Reading {
    let r = reply.get("result").unwrap_or(reply);
    Reading {
        text: r["text"].as_str().unwrap_or("").to_string(),
        done: r["done"].as_bool().unwrap_or(false),
        note: r["note"].as_str().unwrap_or("").to_string(),
        sees: (r["scope"].is_string() || r["sees"].is_string()).then(|| Sees::from_reply(r)),
    }
}

fn clip(s: &str, most: usize) -> String {
    s.chars().take(most).collect()
}

/// The arguments of `ask_about_window`.
pub fn ask_args(
    question: &str,
    app: &str,
    title: &str,
    picture: Option<(&Path, &str)>,
    gesture: crate::flow::Gesture,
    pid: i32,
) -> serde_json::Value {
    serde_json::json!({
        "gesture": gesture.as_arg(),
        "pid": pid,
        "question": clip(question, MOST_QUESTION),
        "app": clip(app, 200),
        "title": clip(title, MOST_TITLE),
        "picture": picture.map(|(p, _)| p.to_string_lossy().to_string()).unwrap_or_default(),
        "picture_sha256": picture.map(|(_, h)| h.to_string()).unwrap_or_default(),
    })
}

fn act(action: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let client = yantrik_ipc_transport::SyncRpcClient::for_service("app-shell")
        .with_timeout(std::time::Duration::from_secs(8));
    client
        .call(
            "app.act",
            serde_json::json!({ "action": action, "args": args }),
        )
        .map_err(|e| e.message)
}

/// Ask. Answers the turn's id and what the shell read of the window (`state` or `title`).
pub fn ask(
    question: &str,
    app: &str,
    title: &str,
    picture: Option<(&Path, &str)>,
    gesture: crate::flow::Gesture,
    pid: i32,
) -> Result<(String, Sees), String> {
    let reply = act(
        "ask_about_window",
        ask_args(question, app, title, picture, gesture, pid),
    )?;
    let r = reply.get("result").unwrap_or(&reply);
    let turn = r["turn"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "the shell gave no turn".to_string())?;
    Ok((turn, Sees::from_reply(r)))
}

/// The arguments of `ask_about_window_open_link`: the address as the answer wrote it. The shell
/// reads it as the Lens does and refuses what the Lens refuses.
pub fn link_args(url: &str) -> serde_json::Value {
    serde_json::json!({ "url": url })
}

/// Ask the shell to open a link the person pressed in the answer. Blocking: not for the UI thread.
pub fn open_link(url: &str) -> Result<(), String> {
    act("ask_about_window_open_link", link_args(url)).map(|_| ())
}

/// The arguments of `ask_about_window_cancel`.
pub fn cancel_args(turn: &str) -> serde_json::Value {
    serde_json::json!({ "turn": turn })
}

/// Tell the shell the bubble is gone (closed, or asked again) or gave up waiting: it stops the turn
/// and takes back its card, so nothing is sent for nobody. Best effort: an error is not shown, since
/// there is no bubble to show it in.
pub fn cancel(turn: &str) {
    let _ = act("ask_about_window_cancel", cancel_args(turn));
}

/// The answer so far.
pub fn read(turn: &str) -> Result<Reading, String> {
    act("ask_about_window_read", serde_json::json!({ "turn": turn })).map(|r| reading_of(&r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Gesture;

    fn pic(w: u32, h: u32, px: [u8; 4]) -> Picture {
        Picture {
            width: w,
            height: h,
            stride: w * 4,
            bytes: px
                .iter()
                .copied()
                .cycle()
                .take((w * h * 4) as usize)
                .collect(),
        }
    }

    #[test]
    fn a_link_is_handed_to_the_shell_as_written() {
        assert_eq!(
            link_args("https://example.com/a?b=1"),
            serde_json::json!({ "url": "https://example.com/a?b=1" })
        );
    }

    #[test]
    fn pixels_are_unpremultiplied_into_rgba() {
        // B=32 G=64 R=128 A=128 (premultiplied) is R=255 G=128 B=64 at half opacity.
        let rgba = to_rgba(&pic(1, 1, [32, 64, 128, 128])).unwrap();
        assert_eq!(rgba, vec![255, 128, 64, 128]);
        assert_eq!(to_rgba(&pic(1, 1, [9, 9, 9, 0])).unwrap(), vec![0, 0, 0, 0]);
    }

    #[test]
    fn a_picture_that_is_not_its_size_is_refused() {
        let mut p = pic(2, 2, [1, 2, 3, 255]);
        p.bytes.truncate(10);
        assert!(to_rgba(&p).is_none());
        let mut q = pic(2, 2, [1, 2, 3, 255]);
        q.stride = 4;
        assert!(to_rgba(&q).is_none());
        assert!(to_rgba(&pic(0, 2, [0; 4])).is_none());
    }

    #[test]
    fn the_file_is_new_private_and_a_png() {
        let dir = std::env::temp_dir().join(format!("yantrik-y-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, sha) = write_picture(&dir, &pic(3, 2, [10, 20, 30, 255])).unwrap();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_file());
        assert_eq!(meta.mode() & 0o777, 0o600);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        assert_eq!(sha, digest(&bytes), "the hash is of the file's bytes");
        assert_eq!(sha.len(), 64);
        remove_picture(&path);
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_never_made_over_a_link() {
        let dir = std::env::temp_dir().join(format!("yantrik-y-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("victim");
        std::fs::write(&target, b"keep").unwrap();
        // The name this process's next picture would take is not guessable to the nanosecond, but
        // create_new refuses an existing name of any kind, a link included.
        let nanos_path = dir.join(format!("{PREFIX}{}-0.png", std::process::id()));
        std::os::unix::fs::symlink(&target, &nanos_path).unwrap();
        let again = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&nanos_path);
        assert!(again.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_our_own_files_are_removed_or_swept() {
        let dir = std::env::temp_dir().join(format!("yantrik-y-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ours = dir.join("yantrik-y-1-2.png");
        let theirs = dir.join("notes.png");
        std::fs::write(&ours, b"x").unwrap();
        std::fs::write(&theirs, b"x").unwrap();
        remove_picture(&theirs);
        assert!(theirs.exists(), "not ours");
        sweep(&dir);
        assert!(!ours.exists());
        assert!(theirs.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_runtime_directory_must_be_ours_and_closed() {
        let dir = std::env::temp_dir().join(format!("yantrik-y-rt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = unsafe { libc::geteuid() };
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        assert!(check_dir(&dir, me).is_ok());
        assert!(check_dir(&dir, me + 1).is_err(), "someone else's");
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o777))
            .unwrap();
        assert!(check_dir(&dir, me).is_err(), "writable by others");
        assert!(check_dir(Path::new("relative"), me).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_ask_is_clipped_and_carries_the_path() {
        let args = ask_args(
            &"q".repeat(900),
            "app",
            &"t".repeat(900),
            Some((Path::new("/run/user/1/yantrik-y-1.png"), "ab12")),
            Gesture::SuperY,
            4242,
        );
        assert_eq!(args["gesture"], "Super+Y");
        assert_eq!(
            args["pid"], 4242,
            "the window's client pid goes to the shell"
        );
        assert_eq!(args["question"].as_str().unwrap().len(), MOST_QUESTION);
        assert_eq!(args["title"].as_str().unwrap().len(), MOST_TITLE);
        assert_eq!(args["picture"], "/run/user/1/yantrik-y-1.png");
        assert_eq!(args["picture_sha256"], "ab12");
        assert_eq!(
            ask_args("q", "a", "t", None, Gesture::SuperY, 0)["picture"],
            ""
        );
        assert_eq!(
            ask_args("q", "a", "t", None, Gesture::SuperY, 0)["picture_sha256"],
            ""
        );
    }

    #[test]
    fn a_reading_comes_from_the_result_or_the_reply() {
        let r = reading_of(
            &serde_json::json!({ "result": { "text": "hi", "done": true, "note": "n" } }),
        );
        assert_eq!(
            r,
            Reading {
                text: "hi".into(),
                done: true,
                note: "n".into(),
                sees: None
            }
        );
        assert!(!reading_of(&serde_json::json!({ "text": "x" })).done);
    }

    /// With the top at `/`, the check walks above the file's own directory: the system's
    /// `/usr/share` is closed and root's, and a file in the temporary directory (sticky, writable
    /// by everyone) is refused for the directory it is in, however closed the file is.
    #[test]
    fn the_walk_to_the_top_goes_above_the_files_parent() {
        use std::os::unix::fs::PermissionsExt;
        // The walk agrees with the facts about the system's own directories, whatever the image.
        let closed = |d: &Path| {
            std::fs::symlink_metadata(d)
                .map(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0)
                .unwrap_or(false)
        };
        let share = Path::new("/usr/share");
        let expect = share.ancestors().all(closed);
        assert_eq!(check_dirs_above(share, 0, Path::new("/")).is_ok(), expect);
        let dir = std::env::temp_dir().join(format!("yantrik-y-walk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = dir.join("fonts.conf");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let me = unsafe { libc::geteuid() };
        // Closed up to its own directory...
        assert!(check_owned_file_below(&file, me, &dir).is_ok());
        // ...and refused at `/`, because the temporary directory above it is not closed.
        let tmp_is_closed = std::fs::symlink_metadata(std::env::temp_dir())
            .map(|m| m.mode() & 0o022 == 0 && m.uid() == me)
            .unwrap_or(false);
        if !tmp_is_closed {
            assert!(check_owned_file(&file, me).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_above_the_file_or_as_the_file_is_refused() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let me = unsafe { libc::geteuid() };
        let base = std::env::temp_dir().join(format!("yantrik-y-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        for d in [&base, &real] {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let file = real.join("fonts.conf");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(check_owned_file_below(&file, me, &base).is_ok());
        // A link as a directory above the file.
        let dirlink = base.join("dirlink");
        symlink(&real, &dirlink).unwrap();
        assert!(check_owned_file_below(&dirlink.join("fonts.conf"), me, &base).is_err());
        // A link as the file, to a file that is fine.
        let filelink = real.join("link.conf");
        symlink(&file, &filelink).unwrap();
        assert!(check_owned_file_below(&filelink, me, &base).is_err());
        // A link as the file's own directory, however deep.
        let deep = base.join("deeplink");
        symlink(&base, &deep).unwrap();
        assert!(check_owned_file_below(&deep.join("real").join("fonts.conf"), me, &base).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
