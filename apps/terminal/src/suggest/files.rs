//! Path rows: the entries of a folder that begin with the cursor's word.
//!
//! Only ever on a worker thread (`listing.rs`), and only for a folder `mounts.rs` found to be local.
//! The kind of an entry is `DirEntry::file_type` (the directory's own record): a link is shown as a
//! link, with no trailing `/`, and is never followed here; at most [`LOOK_AT_MOST`] entries are read.

use std::path::{Path, PathBuf};

use super::{Kind, PathQuery, Row, Specs, ROWS};

/// The most entries of a folder looked at.
const LOOK_AT_MOST: usize = 500;

/// Whether the word is one a path may complete: it looks like a path, or it is an argument of a
/// command that is not offering its own subcommands or flags there.
pub fn wants_a_path(words: &[&str], word: &str, specs: &Specs) -> bool {
    if words.is_empty() || word.starts_with('-') {
        return false;
    }
    let pathy = word.contains('/') || word.starts_with('~') || word.starts_with('.');
    pathy || !specs.knows_subcommands(words, word)
}

/// The folder the word's folder part names, as an absolute path, written out without looking at the
/// disk: `~/` is the home, a relative part is under `dir`. `None` for `~/` with no home.
pub fn base_of(query: &PathQuery, dir: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let folder = query.folder_part();
    match folder {
        "" => Some(dir.to_path_buf()),
        p if p.starts_with("~/") => home.map(|h| h.join(&p[2..])),
        p if p.starts_with('/') => Some(PathBuf::from(p)),
        p => Some(dir.join(p)),
    }
}

/// A name as bash's own completion writes it: a backslash before every character the shell would
/// read as more than a name (space, `;` `|` `&` `$` backticks, quotes, `<` `>` `(` `)` `*` `?` `[` `]`
/// `#` `~` `!` `{` `}` and the backslash itself), so taking a row can only name that file.
pub fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if " ;|&$`'\"<>()*?[]#~!{}\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Rows for the query's word in the folder `real`, each the whole line with the word completed.
/// Folders first, and a folder ends in `/`.
pub fn rows(query: &PathQuery, real: &Path) -> Vec<Row> {
    let name_part = query.name_part();
    let dots = name_part.starts_with('.');
    let Ok(read) = std::fs::read_dir(real) else { return Vec::new() };
    // (is a folder, is a link, name)
    let mut found: Vec<(bool, bool, String)> = read
        .filter_map(Result::ok)
        .take(LOOK_AT_MOST)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with(name_part) || !(dots || !name.starts_with('.')) || name.chars().any(char::is_control) {
                return None;
            }
            let t = e.file_type().ok()?;
            let (is_dir, is_link) = (t.is_dir(), t.is_symlink());
            // A link may lead to a folder, and finding out would be a stat of wherever it leads.
            ((is_dir || name != name_part) && (is_dir || !query.folders_only)).then_some((is_dir, is_link, name))
        })
        .collect();
    found.sort_by(|(ad, _, an), (bd, _, bn)| bd.cmp(ad).then(an.to_lowercase().cmp(&bn.to_lowercase())));
    found.truncate(ROWS);
    found
        .into_iter()
        .map(|(is_dir, is_link, name)| {
            let shown = format!("{name}{}", if is_dir { "/" } else { "" });
            let escaped = format!("{}{}", query.folder_part().replace(' ', "\\ "), escape(&shown));
            let note = if is_dir { "folder" } else if is_link { "link" } else { "file" };
            Row { label: shown, line: format!("{}{escaped}", query.before), kind: Kind::File, note: note.into() }
        })
        .collect()
}
