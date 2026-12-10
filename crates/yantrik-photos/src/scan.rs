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

/// The `output_folder` of Studio's configuration, `~` expanded; `None` when it names none.
pub fn studio_output_folder(config: &Path, home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let folder = json.get("output_folder")?.as_str()?.trim();
    if folder.is_empty() {
        return None;
    }
    Some(match folder.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(folder),
    })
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

pub fn scan(roots: &Roots) -> Scan {
    let mut out = Scan::default();
    let mut seen = std::collections::HashSet::new();
    if let Some(p) = &roots.pictures {
        walk_root(p, MAX_DEPTH, &mut out, &mut seen);
    }
    for e in &roots.extra {
        walk_root(e, MAX_DEPTH, &mut out, &mut seen);
    }
    if let Some(d) = &roots.downloads {
        walk_root(d, 0, &mut out, &mut seen);
    }
    out
}

fn walk_root(root: &Path, depth: usize, out: &mut Scan, seen: &mut std::collections::HashSet<PathBuf>) {
    let Ok(canon) = root.canonicalize() else { return };
    walk(root, &canon, depth, out, seen);
}

fn walk(dir: &Path, root: &Path, depth: usize, out: &mut Scan, seen: &mut std::collections::HashSet<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.capped {
            return;
        }
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        let is_link = ft.is_symlink();
        // A link is followed only when what it points at is still inside the tree.
        if is_link {
            match path.canonicalize() {
                Ok(target) if target.starts_with(root) => {}
                _ => continue,
            }
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.is_dir() {
            if depth > 0 && !name.starts_with('.') {
                walk(&path, root, depth - 1, out, seen);
            }
        } else if meta.is_file() && is_image(&name) {
            if !seen.insert(path.clone()) {
                continue;
            }
            if out.files.len() >= MAX_FILES {
                out.capped = true;
                return;
            }
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64);
            out.files.push(Found { path, mtime_ns, size: meta.len() });
        }
    }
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
        assert!(n.contains(&"Pictures/alias/in.png".to_string()), "a link inside the tree is a picture there too");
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
        fs::write(&cfg, r#"{"output_folder":"/srv/p"}"#).unwrap();
        assert_eq!(studio_output_folder(&cfg, Path::new("/h")), Some(PathBuf::from("/srv/p")));
        fs::write(&cfg, r#"{"backend":{}}"#).unwrap();
        assert_eq!(studio_output_folder(&cfg, Path::new("/h")), None);
        assert_eq!(studio_output_folder(&t.path().join("no.json"), Path::new("/h")), None);
    }
}
