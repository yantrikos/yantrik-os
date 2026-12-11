//! Path rows: the entries of a folder that begin with the cursor's word.

use std::path::{Path, PathBuf};

use super::{Kind, Row, Specs, ROWS};

/// The most entries of a folder looked at: a folder of a million files costs the same as a big one.
const LOOK_AT_MOST: usize = 5_000;

/// Whether the word is one a path may complete: it looks like a path, or it is an argument of a
/// command that is not offering its own subcommands or flags there.
pub fn wants_a_path(words: &[&str], word: &str, specs: &Specs) -> bool {
    if words.is_empty() || word.starts_with('-') {
        return false;
    }
    let pathy = word.contains('/') || word.starts_with('~') || word.starts_with('.');
    pathy || !specs.knows_subcommands(words, word)
}

/// Rows for `word`, each the whole line with the word completed. Directories end in `/`.
pub fn rows(before: &str, word: &str, dir: &Path, home: Option<&Path>, folders_only: bool) -> Vec<Row> {
    let plain = word.replace("\\ ", " ");
    let (folder_part, name_part) = match plain.rfind('/') {
        Some(at) => (&plain[..=at], &plain[at + 1..]),
        None => ("", plain.as_str()),
    };
    let base: PathBuf = match folder_part {
        "" => dir.to_path_buf(),
        p if p.starts_with("~/") => match home {
            Some(h) => h.join(&p[2..]),
            None => return Vec::new(),
        },
        p if p.starts_with('/') => PathBuf::from(p),
        p => dir.join(p),
    };
    let dots = name_part.starts_with('.');
    let Ok(read) = std::fs::read_dir(&base) else { return Vec::new() };
    let mut found: Vec<(bool, String)> = read
        .filter_map(Result::ok)
        .take(LOOK_AT_MOST)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.path().is_dir();
            (name.starts_with(name_part) && (dots || !name.starts_with('.')) && (is_dir || !folders_only) && (is_dir || name != name_part))
                .then_some((is_dir, name))
        })
        .collect();
    found.sort_by(|(ad, an), (bd, bn)| bd.cmp(ad).then(an.to_lowercase().cmp(&bn.to_lowercase())));
    found
        .into_iter()
        .take(ROWS)
        .map(|(is_dir, name)| {
            let shown = format!("{name}{}", if is_dir { "/" } else { "" });
            let escaped = format!("{folder_part}{shown}").replace(' ', "\\ ");
            Row {
                label: shown,
                line: format!("{before}{escaped}"),
                kind: Kind::File,
                note: if is_dir { "folder".into() } else { "file".into() },
            }
        })
        .collect()
}
