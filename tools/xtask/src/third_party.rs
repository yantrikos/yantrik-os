//! Rule `third-party` of `check-architecture` (#1664). The size rule leaves `third_party/` out
//! (upstream code we carry), so this holds it instead, with no baseline:
//!
//! - every directory directly under `third_party/` has a `YANTRIK-PATCH.md` that names the
//!   upstream crate (`Upstream crate:`, the directory's name), its exact version (`Version:`), why
//!   it is vendored (`Why vendored:`), and the diff against upstream (a ```diff block) or an
//!   `Upstream issue:` link;
//! - a root `Cargo.toml` `[patch.crates-io]` path under `third_party/` names a crate whose
//!   version is the one `YANTRIK-PATCH.md` states.

use std::collections::BTreeSet;
use std::path::Path;

const NOTE: &str = "YANTRIK-PATCH.md";

pub fn check(root: &Path) -> Result<Vec<String>, String> {
    let files = crate::workspace::tracked(root, &["third_party/*"])?;
    let read = |rel: String| std::fs::read_to_string(root.join(rel)).ok();
    let mut out = Vec::new();
    for d in dirs_of(&files) {
        out.extend(note_problems(&d, read(format!("third_party/{d}/{NOTE}")).as_deref()));
    }
    let cargo = read("Cargo.toml".into()).unwrap_or_default();
    for (name, path) in patched_paths(&cargo) {
        let Some(dir) = path.strip_prefix("third_party/").map(|p| p.trim_end_matches('/')) else { continue };
        out.extend(version_problems(
            &name,
            dir,
            read(format!("third_party/{dir}/Cargo.toml")).as_deref(),
            read(format!("third_party/{dir}/{NOTE}")).as_deref(),
        ));
    }
    Ok(out)
}

fn dirs_of(files: &[String]) -> BTreeSet<String> {
    files
        .iter()
        .filter_map(|f| f.strip_prefix("third_party/"))
        .filter_map(|rest| rest.split_once('/').map(|(d, _)| d.to_string()))
        .collect()
}

fn note_problems(dir: &str, note: Option<&str>) -> Vec<String> {
    let at = format!("third_party/{dir}");
    let Some(note) = note else {
        return vec![format!("third-party {at}: no {NOTE} (name the upstream crate, its version, why it is vendored, and the diff)")];
    };
    let mut out = Vec::new();
    match value(note, "Upstream crate:") {
        Some(name) if name == dir => {}
        Some(name) => out.push(format!("third-party {at}: {NOTE} names `{name}` as the upstream crate, the directory is `{dir}`")),
        None => out.push(format!("third-party {at}: {NOTE} has no `Upstream crate:` line")),
    }
    if value(note, "Version:").is_none() {
        out.push(format!("third-party {at}: {NOTE} has no `Version:` line"));
    }
    if value(note, "Why vendored:").is_none() {
        out.push(format!("third-party {at}: {NOTE} has no `Why vendored:` line"));
    }
    if !(note.contains("```diff") || value(note, "Upstream issue:").is_some_and(|v| v.starts_with("http"))) {
        out.push(format!("third-party {at}: {NOTE} has neither a diff block against upstream nor an `Upstream issue:` link"));
    }
    out
}

fn version_problems(name: &str, dir: &str, crate_toml: Option<&str>, note: Option<&str>) -> Vec<String> {
    let at = format!("third_party/{dir}");
    let (Some(crate_toml), Some(note)) = (crate_toml, note) else {
        return vec![format!("third-party {at}: `[patch.crates-io] {name}` points here, but its Cargo.toml or {NOTE} is missing")];
    };
    match (package_version(crate_toml), value(note, "Version:")) {
        (Some(h), Some(s)) if h == s => Vec::new(),
        (h, s) => vec![format!(
            "third-party {at}: Cargo.toml says version {}, {NOTE} says {}",
            h.as_deref().unwrap_or("nothing"),
            s.as_deref().unwrap_or("nothing")
        )],
    }
}

fn value(note: &str, key: &str) -> Option<String> {
    note.lines()
        .find_map(|l| l.trim().strip_prefix(key))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn package_version(cargo: &str) -> Option<String> {
    let mut in_package = false;
    for line in cargo.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
        } else if in_package {
            if let Some(v) = t.strip_prefix("version") {
                return v.trim().strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn patched_paths(cargo: &str) -> Vec<(String, String)> {
    let mut in_patch = false;
    let mut out = Vec::new();
    for line in cargo.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_patch = t == "[patch.crates-io]";
        } else if in_patch && !t.starts_with('#') {
            if let Some((name, rest)) = t.split_once('=') {
                if let Some(p) = rest.split("path").nth(1).and_then(|r| r.split('"').nth(1)) {
                    out.push((name.trim().to_string(), p.to_string()));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE_OK: &str = "Upstream crate: foo\nVersion: 1.2.3\nWhy vendored: a bug\n```diff\n-a\n+b\n```\n";

    #[test]
    fn a_directory_without_a_note_fails() {
        assert_eq!(note_problems("foo", None).len(), 1);
        assert!(note_problems("foo", Some(NOTE_OK)).is_empty());
    }

    #[test]
    fn a_note_missing_what_it_must_say_fails() {
        assert_eq!(note_problems("foo", Some("Version: 1\nWhy vendored: x\n```diff\n```")).len(), 1);
        assert_eq!(note_problems("bar", Some(NOTE_OK)).len(), 1, "names another crate");
        assert_eq!(note_problems("foo", Some("Upstream crate: foo\nVersion: 1\nWhy vendored: x")).len(), 1, "no diff");
        assert!(note_problems("foo", Some("Upstream crate: foo\nVersion: 1\nWhy vendored: x\nUpstream issue: https://example.org/1")).is_empty());
    }

    #[test]
    fn a_patched_crate_whose_version_differs_from_its_note_fails() {
        let toml = "[package]\nname = \"foo\"\nversion = \"1.2.3\"\n[dependencies]\nversion = \"9\"\n";
        assert!(version_problems("foo", "foo", Some(toml), Some(NOTE_OK)).is_empty());
        let moved = "[package]\nname = \"foo\"\nversion = \"1.3.0\"\n";
        assert_eq!(version_problems("foo", "foo", Some(moved), Some(NOTE_OK)).len(), 1);
        assert_eq!(version_problems("foo", "foo", None, Some(NOTE_OK)).len(), 1);
    }

    #[test]
    fn directories_and_patch_paths_are_read_from_the_tree_and_the_root_manifest() {
        let files = ["third_party/a/x.rs", "third_party/a/y/z.rs", "third_party/b/Cargo.toml", "third_party/README"].map(String::from);
        assert_eq!(dirs_of(&files).into_iter().collect::<Vec<_>>(), ["a", "b"]);
        let cargo = "[patch.crates-io]\n# c = { path = \"third_party/c\" }\nfoo = { path = \"third_party/foo\" }\n[profile.dev]\nbar = { path = \"x\" }\n";
        assert_eq!(patched_paths(cargo), [("foo".to_string(), "third_party/foo".to_string())]);
    }
}
