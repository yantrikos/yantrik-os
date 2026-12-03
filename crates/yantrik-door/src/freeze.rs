//! The frozen start: a door's directory, made from copies.
//!
//! ```text
//! doors/<id>/
//!   start/          read-only copies, as they were when the door was opened
//!   work/           writable copies; the apps' whole home
//!   run/            the apps' runtime directory, mode 0700
//!   seat/           the nested compositor's own runtime directory, mode 0700, never mounted
//!   manifest.json   real path, sha256 at copy time and size, for each file
//! ```
//!
//! # Why so strict about what is copied
//!
//! A door is only separate if the copy step cannot be talked into reading something it should
//! not. So a link is refused anywhere in the path (it could point anywhere), a directory is
//! refused, a file outside `$HOME` is refused (a door is for the person's own work, not the
//! system's), and the size and count are bounded (a door is a small room).
//!
//! What is guaranteed, and by what (#1444 M1): the file is opened **once**, by the kernel, below
//! an open descriptor of `$HOME` with no link in any component, no `..` and no way out
//! ([`crate::beneath`]: `openat2` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS |
//! RESOLVE_NO_MAGICLINKS`, or a walk of `openat(O_NOFOLLOW)` where the kernel has none). There is
//! no check on a path followed by an open of another resolution of it: a folder swapped for a link
//! at any moment makes the open fail, or opens the file it was. The recorded real path is read
//! from the open descriptor, not from the name given. Every other check is made on that
//! descriptor. Not guaranteed: that `$HOME` itself is not moved or mounted over while a door is
//! being made, and the checks of the names themselves (a plain name, no hidden file) are on the
//! text given.

use crate::beneath::{self, Base};
use crate::manifest::{Entry, Manifest};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The most files one door is made from.
pub const MAX_FILES: usize = 8;
/// The most bytes one file may have.
pub const MAX_FILE_BYTES: u64 = 16 << 20;
/// The most bytes all the files together may have.
pub const MAX_TOTAL_BYTES: u64 = 64 << 20;

/// Why a door was not made. Always a sentence the person can read.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refuse<T>(why: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal(why.into()))
}

/// A door that has been made: its directory and what it was made from.
#[derive(Clone, Debug)]
pub struct Door {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Door {
    pub fn start_dir(&self) -> PathBuf {
        self.dir.join("start")
    }
    pub fn work_dir(&self) -> PathBuf {
        self.dir.join("work")
    }
    pub fn run_dir(&self) -> PathBuf {
        self.dir.join("run")
    }
    pub fn seat_dir(&self) -> PathBuf {
        self.dir.join("seat")
    }

    /// An existing door, from its directory.
    pub fn load(dir: &Path) -> Result<Door, String> {
        let manifest = Manifest::read(dir)?;
        Ok(Door {
            id: manifest.id.clone(),
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    /// Where doors are kept: `~/.local/state/yantrik/doors`.
    pub fn root_for(home: &Path) -> PathBuf {
        home.join(".local/state/yantrik/doors")
    }

    /// Make a door on copies of `files`, under the real `$HOME`.
    pub fn open(files: &[PathBuf]) -> Result<Door, Refusal> {
        let Some(home) = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
        else {
            return refuse("there is no $HOME, so there is nowhere to keep a door.");
        };
        Door::open_in(&Door::root_for(&home), &home, files)
    }

    /// [`Door::open`] with the doors' folder and the home named, so a test has its own.
    pub fn open_in(root: &Path, home: &Path, files: &[PathBuf]) -> Result<Door, Refusal> {
        if files.is_empty() {
            return refuse("a door needs at least one file.");
        }
        if files.len() > MAX_FILES {
            return refuse(format!(
                "a door holds at most {MAX_FILES} files, and {} were named.",
                files.len()
            ));
        }
        let given_home = home;
        let home =
            fs::canonicalize(home).map_err(|e| Refusal(format!("{}: {e}", home.display())))?;
        let base = Base::open(&home).map_err(|e| Refusal(format!("{}: {e}", home.display())))?;
        // Every refusal is made before anything is written: a door that is refused leaves nothing.
        let mut sources = Vec::new();
        for path in files {
            sources.push(Source::check(path, &home, given_home, &base)?);
        }
        let mut names: Vec<&str> = sources.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
            return refuse(format!(
                "two of the files are both named {}; a door's home is one folder.",
                w[0]
            ));
        }
        let total: u64 = sources.iter().map(|s| s.size).sum();
        if total > MAX_TOTAL_BYTES {
            return refuse(format!(
                "the files are {total} bytes together, over the {MAX_TOTAL_BYTES} a door takes."
            ));
        }

        let (id, dir) = new_room(root)?;
        match fill(&dir, &id, sources) {
            Ok(manifest) => Ok(Door { id, dir, manifest }),
            Err(e) => {
                // A half-made door is not kept: its id is spent, but its folder is gone.
                let _ = fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }
}

/// A file that passed every check, held open.
struct Source {
    file: File,
    name: String,
    real_path: PathBuf,
    size: u64,
}

impl Source {
    fn check(path: &Path, home: &Path, given_home: &Path, base: &Base) -> Result<Source, Refusal> {
        let shown = path.display();
        if !path.is_absolute() {
            return refuse(format!("{shown} is not a full path."));
        }
        // The messages for the ordinary mistakes, read from the path as named. They decide
        // nothing: the open below is what keeps a link out, whatever these saw.
        match fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_symlink() => {
                return refuse(format!(
                    "{shown} is a link; a door takes a file, not a link to one."
                ))
            }
            Ok(m) if m.is_dir() => {
                return refuse(format!("{shown} is a folder; a door takes files."))
            }
            Ok(_) => {}
            Err(e) => return refuse(format!("{shown}: {e}")),
        }
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) if !n.chars().any(char::is_control) && !n.starts_with('.') => n.to_string(),
            _ => return refuse(format!("{shown} has no plain name a door can keep (no hidden files, no control characters).")),
        };
        // The path below the home, by the names as given: the person's home may itself be reached
        // through a link (`home` is the resolved one, `given_home` as named), a folder below it
        // may not.
        let rel = path
            .strip_prefix(home)
            .or_else(|_| path.strip_prefix(given_home))
            .map_err(|_| {
                Refusal(format!(
                    "{shown} is not under your home folder; a door takes only your own files."
                ))
            })?;
        let file = base.open_file(rel).map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP | libc::ENOTDIR) => Refusal(format!(
                "{shown} has a link in its path; a door takes a file by its own folders, not through a link."
            )),
            Some(libc::EXDEV) => Refusal(format!(
                "{shown} is not under your home folder; a door takes only your own files."
            )),
            _ => Refusal(format!("{shown}: {e}")),
        })?;
        // Where the descriptor really is, as the kernel says: what the manifest records.
        let real_path =
            beneath::real_path_of(&file).map_err(|e| Refusal(format!("{shown}: {e}")))?;
        if !real_path.starts_with(home) {
            return refuse(format!(
                "{shown} is not under your home folder; a door takes only your own files."
            ));
        }
        let meta = file
            .metadata()
            .map_err(|e| Refusal(format!("{shown}: {e}")))?;
        if !meta.is_file() {
            return refuse(format!("{shown} is not a plain file."));
        }
        if meta.len() > MAX_FILE_BYTES {
            return refuse(format!(
                "{shown} is {} bytes, over the {MAX_FILE_BYTES} a door takes.",
                meta.len()
            ));
        }
        Ok(Source {
            file,
            name,
            real_path,
            size: meta.len(),
        })
    }
}

/// Make the door's folder with a random id that no door has had. Mode 0700 from the start.
fn new_room(root: &Path) -> Result<(String, PathBuf), Refusal> {
    let private = |p: &Path| {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(p)
            .map_err(|e| Refusal(format!("{}: {e}", p.display())))
    };
    private(root)?;
    // The folder is a person's, and 0700: a door's contents are private to them.
    fs::set_permissions(root, fs::Permissions::from_mode(0o700))
        .map_err(|e| Refusal(format!("{}: {e}", root.display())))?;
    let spent = root.join("spent-ids");
    for _ in 0..8 {
        let id = random_id().map_err(Refusal)?;
        let dir = root.join(&id);
        // `mkdir` fails on an existing folder, so a live door's id is never taken; the log
        // covers an id whose door was deleted.
        if fs::read_to_string(&spent).is_ok_and(|log| log.lines().any(|l| l == id)) {
            continue;
        }
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {
                let mut log = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .mode(0o600)
                    .open(&spent)
                    .map_err(|e| Refusal(format!("{}: {e}", spent.display())))?;
                writeln!(log, "{id}").map_err(|e| Refusal(format!("{}: {e}", spent.display())))?;
                return Ok((id, dir));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return refuse(format!("{}: {e}", dir.display())),
        }
    }
    refuse("no unused door id could be made.")
}

/// 128 random bits from the kernel, as hex.
fn random_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    // SAFETY: getrandom writes at most `len` bytes into the buffer it is given.
    let got = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
    if got != bytes.len() as isize {
        return Err(format!("no random id: {}", std::io::Error::last_os_error()));
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn fill(dir: &Path, id: &str, sources: Vec<Source>) -> Result<Manifest, Refusal> {
    let sub = |name: &str, mode: u32| -> Result<PathBuf, Refusal> {
        let p = dir.join(name);
        fs::DirBuilder::new()
            .mode(mode)
            .create(&p)
            .map_err(|e| Refusal(format!("{}: {e}", p.display())))?;
        Ok(p)
    };
    let (start, work) = (sub("start", 0o700)?, sub("work", 0o700)?);
    sub("run", 0o700)?;
    sub("seat", 0o700)?;
    // The apps' own settings and state live in the door's run/, not in work/, so work/ holds the
    // person's files and nothing the apps made about themselves.
    for xdg in ["xdg", "xdg/config", "xdg/data", "xdg/state", "xdg/cache"] {
        let p = dir.join("run").join(xdg);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&p)
            .map_err(|e| Refusal(format!("{}: {e}", p.display())))?;
    }
    let mut files = Vec::new();
    for mut s in sources {
        let (sha256, size) = copy_in(&mut s.file, &start.join(&s.name), s.size)?;
        fs::copy(start.join(&s.name), work.join(&s.name))
            .map_err(|e| Refusal(format!("{}: {e}", s.name)))?;
        fs::set_permissions(work.join(&s.name), fs::Permissions::from_mode(0o600))
            .map_err(|e| Refusal(e.to_string()))?;
        files.push(Entry {
            name: s.name,
            real_path: s.real_path,
            sha256,
            size,
        });
    }
    // The start is read-only to everyone, its folder too, once it is full.
    fs::set_permissions(&start, fs::Permissions::from_mode(0o500))
        .map_err(|e| Refusal(e.to_string()))?;
    let manifest = Manifest {
        version: Manifest::VERSION,
        id: id.to_string(),
        files,
    };
    manifest.write(dir).map_err(Refusal)?;
    Ok(manifest)
}

/// Copy from the open file into `to` (new, mode 0400), hashing what was copied. A file that grew
/// past its size while being read is refused, not truncated.
fn copy_in(from: &mut File, to: &Path, expected: u64) -> Result<(String, u64), Refusal> {
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(to)
        .map_err(|e| Refusal(format!("{}: {e}", to.display())))?;
    let (mut hash, mut total, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 << 10]);
    loop {
        let n = from
            .read(&mut buf)
            .map_err(|e| Refusal(format!("{}: {e}", to.display())))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > expected {
            return refuse(format!("{} grew while it was being copied.", to.display()));
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| Refusal(format!("{}: {e}", to.display())))?;
    }
    out.sync_all().map_err(|e| Refusal(e.to_string()))?;
    Ok((
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        total,
    ))
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
