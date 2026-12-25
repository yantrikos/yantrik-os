//! Filesystem operations with no replacement, bounded copy buffers and recoverable trash.
use std::{
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use yantrik_ipc_contracts::home_paths::held;
static SERIAL: AtomicU64 = AtomicU64::new(0);
pub type Result<T> = std::result::Result<T, String>;
pub fn name(value: &str) -> Result<&str> {
    if value.is_empty() || matches!(value, "." | "..") || value.contains(['/', '\0']) {
        Err("Use a name without /, NUL, . or ...".into())
    } else {
        Ok(value)
    }
}
fn error(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}
pub fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}
pub fn rename_no_replace(src: &Path, dst: &Path) -> Result<()> {
    // The one renameat2 call lives in the bench crate, where the archive uses it too.
    yantrik_bench::rename::rename_no_replace(src, dst).map_err(|e| {
        if e.raw_os_error() == Some(libc::EXDEV) {
            "Cross-filesystem moves are not supported. The source was left in place.".to_string()
        } else {
            error(dst, e)
        }
    })
}
/// A folder held open across the check of one of its entries and the act on it (#1078).
///
/// The folder is opened one part at a time from the home, no part of it a link
/// (`home_paths::held::open_beneath`), so the descriptor is the folder that is really there, and
/// [`Held::folder`] says where that is (`where_is`): the check is judged on that, never on the path
/// that was asked for. The entry is resolved *inside* the held folder and named by `(fd, name)` for
/// the act, never walked from the root again. Between the verdict and the act, `still_holds` looks
/// at the folder and the entry once more; a folder moved, or an entry replaced or gone in that
/// window, is refused before anything moves.
///
/// The entry itself may be a link: it is moved as the link, never what it points to.
#[derive(Debug)]
pub struct Held {
    dir: OwnedFd,
    /// Where the folder was, in terms of the home as given, when it was opened.
    folder: PathBuf,
    home: PathBuf,
    real_home: PathBuf,
    leaf: std::ffi::CString,
    dev: u64,
    ino: u64,
    /// The kind of entry it was (`st_mode & S_IFMT`): a file system may hand a freed inode number
    /// to the next entry made, so a link planted where a folder was can carry the folder's number.
    kind: u32,
}

/// `stat` of one entry inside a held directory: the entry itself, a link told as one.
fn stat_at(dir_fd: RawFd, leaf: &std::ffi::CString) -> std::io::Result<libc::stat> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: a zeroed stat and a NUL-terminated name that outlives the call.
    if unsafe { libc::fstatat(dir_fd, leaf.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(st)
}

/// A path as the C library takes it.
fn c_name(name: &str) -> std::io::Result<std::ffi::CString> {
    std::ffi::CString::new(name.as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput.into())
}

impl Held {
    /// Open `dir`, a folder inside `home`, with no link on the way, and resolve `leaf` inside it.
    /// A link on the way to the folder is refused: a folder a Mind may reach through a link is not
    /// the one a verdict on its path was about.
    pub fn open(home: &Path, dir: &Path, leaf: &str) -> Result<Self> {
        name(leaf)?;
        let fd = held::open_beneath(home, dir)?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a zeroed stat and a descriptor that is open.
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(error(dir, std::io::Error::last_os_error()));
        }
        if st.st_mode & libc::S_IFMT != libc::S_IFDIR {
            return Err(error(dir, "is not a folder"));
        }
        let real_home = fs::canonicalize(home).map_err(|e| error(home, e))?;
        let leaf_c = c_name(leaf).map_err(|e| error(dir, e))?;
        let mut entry = Self { dir: fd, folder: PathBuf::new(), home: home.to_path_buf(), real_home, leaf: leaf_c, dev: 0, ino: 0, kind: 0 };
        entry.folder = entry.folder_now().ok_or_else(|| error(dir, "is not inside the home any more"))?;
        let found = stat_at(entry.dir.as_raw_fd(), &entry.leaf).map_err(|e| error(&dir.join(leaf), e))?;
        entry.dev = found.st_dev;
        entry.ino = found.st_ino;
        entry.kind = found.st_mode as u32 & libc::S_IFMT as u32;
        Ok(entry)
    }

    /// Where the open folder is now, as the kernel says, in terms of the home as given. `None`
    /// when it is gone or has been moved out of the home.
    fn folder_now(&self) -> Option<PathBuf> {
        let real = held::where_is(self.dir.as_raw_fd())?;
        Some(self.home.join(real.strip_prefix(&self.real_home).ok()?))
    }

    /// The folder that was opened, where it really was when it was opened: what a verdict is
    /// asked about, instead of the path the caller named.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The entry, in the folder that was really opened.
    pub fn leaf(&self) -> PathBuf {
        self.folder.join(c_path(&self.leaf))
    }

    /// Nothing about the entry has changed since it was resolved: the folder held open is where it
    /// was, and the same name in it still names the same file. Call it as the last word before the
    /// act.
    pub fn still_holds(&self) -> Result<()> {
        if self.folder_now().as_deref() != Some(self.folder.as_path()) {
            return Err(format!("{} moved while it was being checked; nothing was moved.", self.folder.display()));
        }
        let st = stat_at(self.dir.as_raw_fd(), &self.leaf).map_err(|e| error(&self.leaf(), e))?;
        if st.st_dev != self.dev || st.st_ino != self.ino || st.st_mode as u32 & libc::S_IFMT as u32 != self.kind {
            return Err(format!(
                "{} changed while it was being checked; nothing was moved.",
                self.leaf().display()
            ));
        }
        Ok(())
    }

    /// Rename the held entry to `new` in the same folder, or fail if a name is taken. The entry
    /// renamed is the entry resolved above, and the same directory fd names both sides.
    pub fn rename_in(&self, new: &str) -> Result<()> {
        let to = c_name(new).map_err(|e| error(&self.folder, e))?;
        self.move_to(None, &to)
    }

    /// Move the held entry into `(dir_to, to)` without replacing what is there, both sides named
    /// by a directory fd (`None`: the held folder). The entry is looked at once more inside,
    /// immediately before the rename: a caller cannot put the verdict and the act on either side of
    /// a window.
    fn move_to(&self, dir_to: Option<&Path>, to: &std::ffi::CString) -> Result<()> {
        self.still_holds()?;
        let target = dir_to.map(open_folder).transpose()?;
        let to_fd = target.as_ref().map_or(self.dir.as_raw_fd(), |fd| fd.as_raw_fd());
        let dst = dir_to.unwrap_or(&self.folder).join(c_path(to));
        // The one renameat2 call is the bench's; it also covers a file system with no atomic
        // no-replace rename, where what is left to race for is a name appearing at the destination.
        yantrik_bench::rename::rename_no_replace_at(self.dir.as_raw_fd(), &self.leaf, to_fd, to).map_err(|e| rename_err(&dst, e))
    }
}

/// A folder opened for a move into it, never through a link on its last part.
fn open_folder(dir: &Path) -> Result<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|_| error(dir, "is not a path the system can name"))?;
    // SAFETY: a NUL-terminated path; the descriptor is owned from here on and closed on drop.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(error(dir, std::io::Error::last_os_error()));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The name the system holds as a path, for the words of an answer.
fn c_path(name: &std::ffi::CString) -> std::path::PathBuf {
    std::path::PathBuf::from(String::from_utf8_lossy(name.to_bytes()).as_ref())
}

/// Why a rename did not happen, in the words the Files operations have always used.
fn rename_err(path: &Path, e: std::io::Error) -> String {
    if e.raw_os_error() == Some(libc::EXDEV) {
        "Cross-filesystem moves are not supported. The source was left in place.".to_string()
    } else {
        error(path, e)
    }
}

pub fn create_file(dir: &Path, value: &str) -> Result<()> {
    let path = dir.join(name(value)?);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map(|_| ())
        .map_err(|e| error(&path, e))
}
pub fn create_folder(dir: &Path, value: &str) -> Result<()> {
    let path = dir.join(name(value)?);
    fs::create_dir(&path).map_err(|e| error(&path, e))
}
fn unique() -> String {
    format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )
}
fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err("Canceled. Completed items are kept; the current copy was removed.".into())
    } else {
        Ok(())
    }
}
fn remove_owned(path: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}
/// Copy to an owned staging name, then atomically publish without replacing anything.
/// Symbolic links are copied as links, never traversed. Directory cycles cannot recurse.
pub fn transfer(
    src: &Path,
    destination: &Path,
    cut: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    cancelled(cancel)?;
    let leaf = src.file_name().ok_or("Cannot transfer a filesystem root")?;
    let parent = fs::canonicalize(destination).map_err(|e| error(destination, e))?;
    let dst = parent.join(leaf);
    let meta = fs::symlink_metadata(src).map_err(|e| error(src, e))?;
    let source_parent =
        fs::canonicalize(src.parent().ok_or("Source has no parent")?).map_err(|e| error(src, e))?;
    if source_parent.join(leaf) == dst {
        return Err("Source and destination are the same item.".into());
    }
    if exists(&dst) {
        return Err(format!(
            "{} already exists. Rename it or choose another folder; nothing was replaced.",
            dst.display()
        ));
    }
    if meta.is_dir() {
        let original = fs::canonicalize(src).map_err(|e| error(src, e))?;
        if parent.starts_with(&original) {
            return Err("A folder cannot be placed inside itself.".into());
        }
    }
    if cut {
        return rename_no_replace(src, &dst);
    }
    let stage = parent.join(format!(".yantrik-copy-{}", unique()));
    let result = copy_node(src, &stage, cancel, progress, 0).and_then(|_| {
        cancelled(cancel)?;
        rename_no_replace(&stage, &dst)
    });
    if result.is_err() && exists(&stage) {
        if let Err(e) = remove_owned(&stage) {
            return Err(format!(
                "{}; temporary copy could not be removed: {}",
                result.unwrap_err(),
                error(&stage, e)
            ));
        }
    }
    result
}
fn copy_node(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
    depth: usize,
) -> Result<()> {
    cancelled(cancel)?;
    if depth > 128 {
        return Err("Folder nesting exceeds 128 levels.".into());
    }
    let meta = fs::symlink_metadata(src).map_err(|e| error(src, e))?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src).map_err(|e| error(src, e))?;
        return std::os::unix::fs::symlink(target, dst).map_err(|e| error(dst, e));
    }
    if meta.is_dir() {
        fs::create_dir(dst).map_err(|e| error(dst, e))?;
        for entry in fs::read_dir(src).map_err(|e| error(src, e))? {
            let entry = entry.map_err(|e| error(src, e))?;
            copy_node(
                &entry.path(),
                &dst.join(entry.file_name()),
                cancel,
                progress,
                depth + 1,
            )?;
        }
        fs::set_permissions(dst, meta.permissions()).map_err(|e| error(dst, e))?;
    } else if meta.is_file() {
        // O_NOFOLLOW prevents a link substituted after inspection from being followed.
        use std::os::unix::fs::OpenOptionsExt;
        let mut input = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(src)
            .map_err(|e| error(src, e))?;
        if !input.metadata().map_err(|e| error(src, e))?.is_file() {
            return Err("Source changed while copying.".into());
        }
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)
            .map_err(|e| error(dst, e))?;
        let mut buffer = [0u8; 65536];
        loop {
            cancelled(cancel)?;
            let n = input.read(&mut buffer).map_err(|e| error(src, e))?;
            if n == 0 {
                break;
            }
            output.write_all(&buffer[..n]).map_err(|e| error(dst, e))?;
            progress(n as u64);
        }
        output.sync_all().map_err(|e| error(dst, e))?;
        fs::set_permissions(dst, meta.permissions()).map_err(|e| error(dst, e))?;
    } else {
        return Err(format!(
            "{} is a device, socket or pipe; it cannot be copied.",
            src.display()
        ));
    }
    Ok(())
}
#[derive(Clone)]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub original: PathBuf,
    pub stored: PathBuf,
}
pub fn trash_root() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("yantrik/trash-v2")
}
pub fn trash(src: &Path, root: &Path) -> Result<String> {
    let parent = fs::canonicalize(src.parent().ok_or("Cannot trash a filesystem root")?)
        .map_err(|e| error(src, e))?;
    let source = parent.join(src.file_name().ok_or("Cannot trash a filesystem root")?);
    trash_guard(&source, root)?;
    let id = trash_leave(root, &source)?;
    if let Err(e) = rename_no_replace(&source, &root.join("files").join(&id)) {
        let _ = fs::remove_file(root.join("info").join(&id));
        return Err(e);
    }
    Ok(id)
}
/// Move an entry held open in its folder to the Trash: the same storage and the same metadata as
/// [`trash`], and the same entry throughout — the folder is not walked again, and the entry is
/// looked at once more inside its folder immediately before it moves (#1078).
pub fn trash_held(entry: &Held, root: &Path) -> Result<String> {
    let source = entry.leaf();
    trash_guard(&source, root)?;
    let id = trash_leave(root, &source)?;
    let stored = c_name(&id).map_err(|e| error(root, e))?;
    if let Err(e) = entry.move_to(Some(&root.join("files")), &stored) {
        let _ = fs::remove_file(root.join("info").join(&id));
        return Err(e);
    }
    Ok(id)
}
/// Neither side of a move to the Trash may be the Trash's own storage.
fn trash_guard(source: &Path, root: &Path) -> Result<()> {
    if source.starts_with(root) || root.starts_with(source) {
        return Err("The Trash storage folder cannot be moved to Trash.".into());
    }
    Ok(())
}
/// The Trash's folders and this move's metadata, ready for the file to arrive under `id`. The
/// metadata says where the entry was, so that Undo puts it back.
fn trash_leave(root: &Path, source: &Path) -> Result<String> {
    use std::os::unix::ffi::OsStrExt;
    fs::create_dir_all(root.join("files")).map_err(|e| error(root, e))?;
    fs::create_dir_all(root.join("info")).map_err(|e| error(root, e))?;
    let id = unique();
    let info = root.join("info").join(&id);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&info)
        .map_err(|e| error(&info, e))?;
    let data = serde_json::to_vec(&source.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&data)
        .and_then(|_| f.sync_all())
        .map_err(|e| error(&info, e))?;
    Ok(id)
}
pub fn trash_items(root: &Path) -> Result<Vec<TrashItem>> {
    use std::os::unix::ffi::OsStringExt;
    let folder = root.join("files");
    if !folder.exists() {
        return Ok(vec![]);
    }
    let mut result = vec![];
    for e in fs::read_dir(&folder).map_err(|e| error(&folder, e))? {
        let e = e.map_err(|e| error(&folder, e))?;
        let id = e
            .file_name()
            .into_string()
            .map_err(|_| "Invalid Trash identifier")?;
        let data =
            fs::read(root.join("info").join(&id)).map_err(|e| error(&e_path(root, &id), e))?;
        let bytes: Vec<u8> = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        let original = PathBuf::from(std::ffi::OsString::from_vec(bytes));
        if !original.is_absolute() {
            return Err("Trash metadata has an invalid original path.".into());
        }
        result.push(TrashItem {
            id,
            name: original
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            original,
            stored: e.path(),
        });
    }
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(result)
}
fn e_path(root: &Path, id: &str) -> PathBuf {
    root.join("info").join(id)
}
pub fn restore(item: &TrashItem, root: &Path) -> Result<()> {
    name(&item.id)?;
    rename_no_replace(&root.join("files").join(&item.id), &item.original)?;
    fs::remove_file(e_path(root, &item.id))
        .map_err(|e| format!("Restored, but could not remove Trash metadata: {e}"))
}
pub fn empty_trash(root: &Path, cancel: &AtomicBool) -> Result<()> {
    for item in trash_items(root)? {
        cancelled(cancel)?;
        remove_owned(&item.stored).map_err(|e| error(&item.stored, e))?;
        fs::remove_file(e_path(root, &item.id)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A folder under /tmp, removed when the test ends.
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(what: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("yantrik1078-{what}-{}", unique()));
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    /// An entry in its folder, or the reason it could not be checked.
    fn hold(home: &Path, dir: &Path, leaf: &str) -> Held {
        match Held::open(home, dir, leaf) {
            Ok(entry) => entry,
            Err(e) => panic!("could not check {}/{}: {e}", dir.display(), leaf),
        }
    }

    /// What a folder holds, or nothing where there is no folder.
    fn count(dir: &Path) -> usize {
        fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
    }

    /// How many descriptors this process holds that point at or into `under`.
    fn open_under(under: &Path) -> usize {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|e| fs::read_link(e.ok()?.path()).ok())
            .filter(|target| target.starts_with(under))
            .count()
    }

    /// An entry replaced by a link to outside the home partway through is refused, and stays
    /// where it was: what moves is the entry the verdict was about, never what a link planted in
    /// the window points at (#1078).
    #[test]
    fn a_leaf_swapped_for_a_link_partway_through_is_refused() {
        for swap in ["trash", "rename"] {
            let home = temp("home");
            let out = temp("out");
            let docs = home.0.join("docs");
            fs::create_dir(&docs).unwrap();
            let victim = out.0.join("keep");
            fs::write(&victim, b"not yours").unwrap();
            fs::create_dir(docs.join("notes")).unwrap();

            // The entry is resolved in its folder; only then is it swapped for a link out.
            let entry = hold(&home.0, &docs, "notes");
            fs::remove_dir(docs.join("notes")).unwrap();
            symlink(&victim, docs.join("notes")).unwrap();

            let root = home.0.join("trash");
            let e = match swap {
                "trash" => trash_held(&entry, &root).unwrap_err(),
                _ => entry.rename_in("other").unwrap_err(),
            };
            assert!(e.contains("changed"), "{swap} moved a leaf swapped under it: {e}");
            assert_eq!(fs::read(&victim).unwrap(), b"not yours", "{swap} reached outside the home");
            assert!(
                fs::symlink_metadata(docs.join("notes")).unwrap().file_type().is_symlink(),
                "{swap} moved the link out of the folder"
            );
            assert_eq!(count(&root.join("files")), 0, "{swap} left something in the Trash");
        }
    }

    /// The reproduced case (#1078, round 2): `~/a` is a link to `.config` when the folder is opened.
    /// `O_NOFOLLOW` covers only the last part of a path, so `~/a/sub` was opened as `.config/sub`
    /// and, with the real `~/a` put back, judged as an ordinary folder. A link on the way is a
    /// refusal, and nothing in `.config` moves.
    #[test]
    fn a_folder_reached_through_a_link_is_never_the_folder_opened() {
        let home = temp("home");
        fs::create_dir_all(home.0.join(".config/sub")).unwrap();
        fs::write(home.0.join(".config/sub/x"), b"protected").unwrap();
        symlink(".config", home.0.join("a")).unwrap();

        let e = Held::open(&home.0, &home.0.join("a/sub"), "x").unwrap_err();
        assert!(e.contains("link"), "a folder below a link was opened: {e}");
        // The link put back as a real folder afterwards changes nothing about what was opened.
        fs::remove_file(home.0.join("a")).unwrap();
        fs::create_dir_all(home.0.join("a/sub")).unwrap();
        fs::write(home.0.join("a/sub/x"), b"ordinary").unwrap();
        assert_eq!(fs::read(home.0.join(".config/sub/x")).unwrap(), b"protected");
    }

    /// The check is about the folder that was opened, never the path it was asked for: with the
    /// folder moved away and a link planted on its path, the act is refused, and neither the
    /// folder's entry nor what the link leads to is touched.
    #[test]
    fn the_folder_judged_is_the_one_opened_not_the_path() {
        for act in ["trash", "rename"] {
            let home = temp("home");
            fs::create_dir_all(home.0.join(".config/sub")).unwrap();
            fs::write(home.0.join(".config/sub/x"), b"protected").unwrap();
            fs::create_dir_all(home.0.join("a/sub")).unwrap();
            fs::write(home.0.join("a/sub/x"), b"ordinary").unwrap();

            let entry = hold(&home.0, &home.0.join("a/sub"), "x");
            assert_eq!(entry.folder(), fs::canonicalize(home.0.join("a/sub")).unwrap());
            // The open folder is moved away; a link takes its place on the path.
            fs::rename(home.0.join("a"), home.0.join("moved")).unwrap();
            symlink(".config", home.0.join("a")).unwrap();

            let e = match act {
                "trash" => trash_held(&entry, &home.0.join("trash")).unwrap_err(),
                _ => entry.rename_in("y").unwrap_err(),
            };
            assert!(e.contains("changed") || e.contains("moved"), "{act} acted on a folder that was not the one judged: {e}");
            assert_eq!(fs::read(home.0.join(".config/sub/x")).unwrap(), b"protected", "{act} reached through the link");
            assert_eq!(fs::read(home.0.join("moved/sub/x")).unwrap(), b"ordinary", "{act} moved the entry it had been refused");
        }
    }

    /// An entry that is missing leaves nothing open behind it: 50 misses, 50 not left open.
    #[test]
    fn a_missing_entry_leaves_no_descriptor_open() {
        let home = temp("home");
        let docs = home.0.join("docs");
        fs::create_dir(&docs).unwrap();
        let before = open_under(&home.0);
        for _ in 0..50 {
            assert!(Held::open(&home.0, &docs, "absent").is_err());
        }
        assert_eq!(open_under(&home.0), before, "a missing entry left a folder open");
        // A held entry holds its folder only until it is dropped.
        fs::write(docs.join("here"), b"x").unwrap();
        drop(hold(&home.0, &docs, "here"));
        assert_eq!(open_under(&home.0), before);
    }

    /// A link in an ordinary folder is renamed and trashed as the link: what it points to stays
    /// exactly where it is.
    #[test]
    fn a_link_in_an_ordinary_folder_is_renamed_and_trashed_as_itself() {
        let home = temp("home");
        let docs = home.0.join("docs");
        fs::create_dir(&docs).unwrap();
        let target = home.0.join("target");
        fs::write(&target, b"the target").unwrap();
        symlink(&target, docs.join("shortcut")).unwrap();

        hold(&home.0, &docs, "shortcut").rename_in("renamed").unwrap();
        assert!(fs::symlink_metadata(docs.join("renamed")).unwrap().file_type().is_symlink());
        assert!(!exists(&docs.join("shortcut")));
        assert_eq!(fs::read(&target).unwrap(), b"the target");

        let root = home.0.join("trash");
        let id = trash_held(&hold(&home.0, &docs, "renamed"), &root).unwrap();
        assert!(fs::symlink_metadata(root.join("files").join(&id)).unwrap().file_type().is_symlink());
        assert!(!exists(&docs.join("renamed")));
        assert_eq!(fs::read(&target).unwrap(), b"the target", "the trash reached what the link points to");
    }

    /// The ordinary case still works: a name not taken moves, one already taken is refused
    /// without replacing anything, and the Trash keeps its layout, Undo's record included.
    #[test]
    fn an_ordinary_entry_still_renames_and_reaches_the_trash() {
        let home = temp("home");
        let docs = home.0.join("docs");
        fs::create_dir(&docs).unwrap();
        fs::write(docs.join("notes"), b"mine").unwrap();

        hold(&home.0, &docs, "notes").rename_in("kept").unwrap();
        assert_eq!(fs::read(docs.join("kept")).unwrap(), b"mine");

        fs::write(docs.join("other"), b"different").unwrap();
        assert!(hold(&home.0, &docs, "kept").rename_in("other").is_err());
        assert_eq!(fs::read(docs.join("other")).unwrap(), b"different");

        let root = home.0.join("trash");
        let id = trash_held(&hold(&home.0, &docs, "kept"), &root).unwrap();
        assert_eq!(fs::read(root.join("files").join(&id)).unwrap(), b"mine");
        assert!(!docs.join("kept").exists());
        let items = match trash_items(&root) {
            Ok(items) => items,
            Err(e) => panic!("the Trash lost its record: {e}"),
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].original, docs.join("kept"));
    }
}
