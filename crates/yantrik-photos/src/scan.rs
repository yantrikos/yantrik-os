//! Which picture files the person has.
//!
//! `~/Pictures` is walked (depth 6 at most; hidden folders are not entered; a link that leaves the
//! tree is not followed), `~/Downloads` is read at its top level only, and Studio's output folder
//! is walked like Pictures when the tree names one outside it. Only the formats
//! `yantrik_image_core` lists are kept. At 200,000 files the walk stops and says so.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use yantrik_image_core::is_image;

pub const MAX_DEPTH: usize = 6;
pub const MAX_FILES: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub struct Roots {
    /// Walked.
    pub pictures: Option<PathBuf>,
    /// Top level only.
    pub downloads: Option<PathBuf>,
    /// Walked: Studio's output folder, when it is somewhere else.
    pub extra: Vec<PathBuf>,
}

impl Roots {
    /// The person's: `~/Pictures` (or `XDG_PICTURES_DIR`), `~/Downloads`, and the output folder
    /// `~/.config/yantrik/studio.json` names, if it does.
    pub fn for_user() -> Roots {
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
        let pictures = match std::env::var_os("XDG_PICTURES_DIR") {
            Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
            _ => home.as_ref().map(|h| h.join("Pictures")),
        };
        let mut roots = Roots { pictures, downloads: home.as_ref().map(|h| h.join("Downloads")), extra: Vec::new() };
        if let Some(h) = &home {
            let config = match std::env::var_os("XDG_CONFIG_HOME") {
                Some(v) if !v.is_empty() => PathBuf::from(v),
                _ => h.join(".config"),
            };
            if let Some(folder) = studio_output_folder(&config.join("yantrik").join("studio.json"), h) {
                roots.extra.push(folder);
            }
        }
        roots
    }

    /// Every folder whose pictures count as "made in Studio".
    pub fn studio(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.extra.clone();
        if let Some(p) = &self.pictures {
            v.push(p.join("Studio"));
        }
        v
    }
}

/// The `output_folder` of Studio's configuration, `~` expanded; `None` when it names none, or
/// names one that is not an absolute path inside the person's home (that is logged, once): one
/// line of a config file must not make the library read somewhere else.
pub fn studio_output_folder(config: &Path, home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let folder = json.get("output_folder")?.as_str()?.trim();
    if folder.is_empty() {
        return None;
    }
    let path = match folder.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(folder),
    };
    let lexical = path.is_absolute() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir)) && path.starts_with(home);
    // Where it really is, when it is there: a link out of the home is not inside it.
    let real = match (path.canonicalize(), home.canonicalize()) {
        (Ok(p), Ok(h)) => p.starts_with(h),
        _ => true,
    };
    if lexical && real {
        return Some(path);
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| tracing::warn!(folder = %folder, "Studio's output folder is not a folder inside the home: it is not read by the library"));
    None
}

/// A picture file as the walk found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    /// Modified time in nanoseconds since the epoch.
    pub mtime_ns: i64,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<Found>,
    /// The walk stopped at [`MAX_FILES`].
    pub capped: bool,
}

/// What the walk has met: a directory is entered once, and a file is listed once, however many
/// names reach it.
#[derive(Default)]
struct Seen {
    dirs: std::collections::HashSet<(u64, u64)>,
    files: std::collections::HashSet<(u64, u64)>,
}

/// A link met on the way: followed only after the real names have all been walked, so a picture
/// that has a real name is listed under it and not under a link to it.
struct Later {
    path: PathBuf,
    root: PathBuf,
    depth: usize,
}

pub fn scan(roots: &Roots) -> Scan {
    scan_until(roots, || false)
}

/// As [`scan`], asking `cancel` once per directory: when it is true the walk stops and gives
/// what it has.
pub fn scan_until(roots: &Roots, cancel: impl Fn() -> bool) -> Scan {
    let mut out = Scan::default();
    let mut seen = Seen::default();
    let mut walk = Walk { out: &mut out, seen: &mut seen, cancel: &cancel, later: Vec::new() };
    for (root, depth) in roots
        .pictures
        .iter()
        .map(|p| (p, MAX_DEPTH))
        .chain(roots.extra.iter().map(|e| (e, MAX_DEPTH)))
        .chain(roots.downloads.iter().map(|d| (d, 0)))
    {
        walk.root(root, depth);
    }
    out
}

struct Walk<'a> {
    out: &'a mut Scan,
    seen: &'a mut Seen,
    cancel: &'a dyn Fn() -> bool,
    later: Vec<Later>,
}

impl Walk<'_> {
    fn stop(&self) -> bool {
        self.out.capped || (self.cancel)()
    }

    fn root(&mut self, root: &Path, depth: usize) {
        let Ok(canon) = root.canonicalize() else { return };
        self.dir(root, &canon, depth);
        // The links, in the order met; a link met while following one is added to the end.
        let mut at = 0;
        while at < self.later.len() && !self.stop() {
            let Later { path, root, depth } = std::mem::replace(&mut self.later[at], Later { path: PathBuf::new(), root: PathBuf::new(), depth: 0 });
            at += 1;
            self.entry(&path, &root, depth);
        }
        self.later.clear();
    }

    fn dir(&mut self, dir: &Path, root: &Path, depth: usize) {
        if self.stop() {
            return;
        }
        let Ok(meta) = std::fs::metadata(dir) else { return };
        if !self.seen.dirs.insert(dev_ino(&meta)) {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if self.stop() {
                return;
            }
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                // A link is followed only when what it points at is still inside the tree.
                match path.canonicalize() {
                    Ok(target) if target.starts_with(root) => self.later.push(Later { path, root: root.to_path_buf(), depth }),
                    _ => {}
                }
            } else {
                self.entry(&path, root, depth);
            }
        }
    }

    /// One name: `depth` is how much further a directory may be entered from the folder this is in.
    fn entry(&mut self, path: &Path, root: &Path, depth: usize) {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else { return };
        let Ok(meta) = std::fs::metadata(path) else { return };
        if meta.is_dir() {
            if depth > 0 && !name.starts_with('.') {
                self.dir(path, root, depth - 1);
            }
        } else if meta.is_file() && is_image(&name) {
            if !self.seen.files.insert(dev_ino(&meta)) {
                return;
            }
            if self.out.files.len() >= MAX_FILES {
                self.out.capped = true;
                return;
            }
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64);
            self.out.files.push(Found { path: path.to_path_buf(), mtime_ns, size: meta.len() });
        }
    }
}

fn dev_ino(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    fn names(s: &Scan, base: &Path) -> Vec<String> {
        let mut v: Vec<String> = s.files.iter().map(|f| f.path.strip_prefix(base).unwrap().display().to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn pictures_deep_downloads_flat_and_the_rest_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        touch(&b.join("Pictures/a.jpg"));
        touch(&b.join("Pictures/trip/b.PNG"));
        touch(&b.join("Pictures/trip/notes.txt"));
        touch(&b.join("Pictures/.hidden/c.png"));
        touch(&b.join("Pictures/d1/d2/d3/d4/d5/d6/ok.png"));
        touch(&b.join("Pictures/d1/d2/d3/d4/d5/d6/d7/too-deep.png"));
        touch(&b.join("Downloads/top.webp"));
        touch(&b.join("Downloads/sub/inner.png"));
        let s = scan(&Roots { pictures: Some(b.join("Pictures")), downloads: Some(b.join("Downloads")), extra: vec![] });
        assert_eq!(
            names(&s, b),
            ["Downloads/top.webp", "Pictures/a.jpg", "Pictures/d1/d2/d3/d4/d5/d6/ok.png", "Pictures/trip/b.PNG"]
        );
        assert!(!s.capped);
    }

    #[test]
    fn a_link_out_of_the_tree_is_skipped_and_one_inside_is_not() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        touch(&b.join("Pictures/real/in.png"));
        touch(&b.join("elsewhere/out.png"));
        std::os::unix::fs::symlink(b.join("elsewhere"), b.join("Pictures/link-dir")).unwrap();
        std::os::unix::fs::symlink(b.join("elsewhere/out.png"), b.join("Pictures/link.png")).unwrap();
        std::os::unix::fs::symlink(b.join("Pictures/real"), b.join("Pictures/alias")).unwrap();
        let s = scan(&Roots { pictures: Some(b.join("Pictures")), ..Roots::default() });
        let n = names(&s, b);
        assert!(!n.iter().any(|p| p.contains("out.png")), "{n:?}");
        assert!(n.contains(&"Pictures/real/in.png".to_string()));
        assert_eq!(n.iter().filter(|p| p.ends_with("in.png")).count(), 1, "a file reached by two names shows once: {n:?}");
        assert!(n.contains(&"Pictures/real/in.png".to_string()), "under its own name, not the link's");
    }

    #[test]
    fn a_link_to_an_ancestor_is_not_entered_again() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        touch(&b.join("Pictures/a/one.png"));
        for i in 0..4 {
            std::os::unix::fs::symlink(b.join("Pictures"), b.join(format!("Pictures/a/again{i}"))).unwrap();
            std::os::unix::fs::symlink(".", b.join(format!("Pictures/here{i}"))).unwrap();
        }
        let s = scan(&Roots { pictures: Some(b.join("Pictures")), ..Roots::default() });
        assert_eq!(names(&s, b), ["Pictures/a/one.png"]);
    }

    #[test]
    fn a_hard_link_shows_once() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        touch(&b.join("Pictures/a.png"));
        fs::hard_link(b.join("Pictures/a.png"), b.join("Pictures/b.png")).unwrap();
        let s = scan(&Roots { pictures: Some(b.join("Pictures")), ..Roots::default() });
        assert_eq!(s.files.len(), 1);
    }

    #[test]
    fn a_cancel_raised_mid_scan_stops_the_walk() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        for d in 0..20 {
            touch(&b.join(format!("Pictures/d{d:02}/x.png")));
        }
        let asked = std::cell::Cell::new(0);
        let s = scan_until(&Roots { pictures: Some(b.join("Pictures")), ..Roots::default() }, || {
            asked.set(asked.get() + 1);
            asked.get() > 5
        });
        assert!(s.files.len() < 20, "{}", s.files.len());
        assert!(asked.get() < 40, "it stopped asking: {}", asked.get());
    }

    #[test]
    fn a_missing_root_is_nothing_and_an_extra_root_is_walked() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        touch(&b.join("studio-out/2026/a.png"));
        let s = scan(&Roots { pictures: Some(b.join("none")), downloads: None, extra: vec![b.join("studio-out")] });
        assert_eq!(names(&s, b), ["studio-out/2026/a.png"]);
    }

    #[test]
    fn studio_names_its_folder_in_its_config() {
        let t = tempfile::tempdir().unwrap();
        let cfg = t.path().join("studio.json");
        fs::write(&cfg, r#"{"output_folder":"~/Art/out"}"#).unwrap();
        assert_eq!(studio_output_folder(&cfg, Path::new("/h")), Some(PathBuf::from("/h/Art/out")));
        // Outside the home, relative, or climbing out of it: ignored.
        for outside in ["/srv/p", "/", "out", "~/../etc", "/h/../etc"] {
            fs::write(&cfg, format!(r#"{{"output_folder":"{outside}"}}"#)).unwrap();
            assert_eq!(studio_output_folder(&cfg, Path::new("/h")), None, "{outside}");
        }
        fs::write(&cfg, r#"{"backend":{}}"#).unwrap();
        assert_eq!(studio_output_folder(&cfg, Path::new("/h")), None);
        assert_eq!(studio_output_folder(&t.path().join("no.json"), Path::new("/h")), None);
    }
}
