//! The person's own folders, for the direct lane's "show my downloads" (#1989): which top folders of home Files may be opened at,
//! and the one path a name comes to. Reads the disk; decides nothing else.

use std::path::PathBuf;

/// The folders at the top of the home: real folders (not links), not hidden. Whole or `None`.
pub fn top_folders() -> Option<Vec<String>> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(home).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.starts_with('.') && entry.file_type().ok()?.is_dir() {
            names.push(name);
        }
    }
    Some(names)
}

/// The path of the folder `name` at the top of the home, checked again now: a plain name, not hidden, a real folder and not a link.
pub fn path_of(name: &str) -> Result<String, String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return Err("that is not one of your folders".to_string());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("there is no home folder")?;
    let path = home.join(name);
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
        return Err(format!("{name} is not a folder here any more"));
    }
    Ok(path.to_string_lossy().to_string())
}
